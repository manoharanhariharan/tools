# Release task for H-DesktopSearch.
#
# Runs the quality gates, commits source changes, builds the release binary,
# publishes it under publish/ with BUILD.txt + SHA256SUMS.txt, commits the
# release artifacts and pushes.
#
# Usage:
#   .\scripts\release.ps1
#   .\scripts\release.ps1 -Version v2026.12.13.2 -Message "fix(h-desktop-search): ..."
#   .\scripts\release.ps1 -Prerelease   # marks the GitHub Release as a pre-release
#   .\scripts\release.ps1 -SkipTests -NoPush
[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$Message = "",
    [switch]$SkipTests,
    [switch]$IncludeUntracked,
    [switch]$Prerelease,
    [switch]$NoPush
)

$ErrorActionPreference = "Stop"

function Get-NextVersion {
    param(
        [string]$PublishDir,
        [string]$Stamp
    )
    $next = 1
    if (Test-Path $PublishDir) {
        $pattern = "^h-desktop-search-v$([regex]::Escape($Stamp))\.(\d+)\.exe$"
        foreach ($file in Get-ChildItem $PublishDir -Filter "h-desktop-search-v$Stamp.*.exe") {
            $match = [regex]::Match($file.Name, $pattern)
            if ($match.Success) {
                $candidate = [int]$match.Groups[1].Value + 1
                if ($candidate -gt $next) { $next = $candidate }
            }
        }
    }
    return "v$Stamp.$next"
}

$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    $repoRoot = (& git rev-parse --show-toplevel).Trim()
    if ([string]::IsNullOrWhiteSpace($repoRoot)) {
        throw "Not inside a git repository."
    }
    $publish = Join-Path $root "publish"

    # Windows keeps the release binary locked while the app is running.
    Get-Process H-DesktopSearch -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 300

    if (-not $SkipTests) {
        Write-Host "==> cargo fmt --check"
        cargo fmt -- --check
        if ($LASTEXITCODE -ne 0) { throw "Formatting check failed." }

        Write-Host "==> cargo test"
        cargo test --locked
        if ($LASTEXITCODE -ne 0) { throw "Tests failed." }

        Write-Host "==> cargo clippy --all-targets"
        cargo clippy --locked --all-targets -- -D warnings
        if ($LASTEXITCODE -ne 0) { throw "Clippy failed." }
    }

    # Commit the source before building, so BUILD.txt names a real, clean commit.
    $untracked = @(
        & git -C $repoRoot ls-files --others --exclude-standard -- H-DesktopSearch |
            Where-Object { $_ -notmatch '^H-DesktopSearch/publish/' }
    )
    if ($untracked.Count -gt 0 -and -not $IncludeUntracked) {
        throw "Untracked H-DesktopSearch files would be skipped or accidentally committed: $($untracked -join ', '). Stage them with 'git add' first, remove them, or pass -IncludeUntracked."
    }

    Write-Host "==> commit source changes (publish artifacts excluded)"
    if ($IncludeUntracked) {
        & git -C $repoRoot add H-DesktopSearch
    } else {
        & git -C $repoRoot add -u H-DesktopSearch
    }
    if ($LASTEXITCODE -ne 0) { throw "git add failed." }
    & git -C $repoRoot reset --quiet -- H-DesktopSearch/publish
    if ($LASTEXITCODE -ne 0) { throw "git reset for publish failed." }
    & git -C $repoRoot diff --cached --quiet
    if ($LASTEXITCODE -ne 0) {
        $sourceMessage = if ([string]::IsNullOrWhiteSpace($Message)) {
            "chore(h-desktop-search): prepare release"
        } else {
            $Message
        }
        & git -C $repoRoot commit -m $sourceMessage
        if ($LASTEXITCODE -ne 0) { throw "Source commit failed." }
    } else {
        Write-Host "No source changes to commit."
    }

    Write-Host "==> cargo build --release"
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw "Release build failed." }

    $exe = Join-Path $root "target\release\H-DesktopSearch.exe"
    if (-not (Test-Path $exe)) { throw "Release binary not found at $exe." }

    $stamp = (Get-Date -Format "yyyy.MM.dd")
    if ([string]::IsNullOrWhiteSpace($Version)) {
        $Version = Get-NextVersion $publish $stamp
    } elseif (-not $Version.StartsWith("v")) {
        $Version = "v$Version"
    }
    # Tool-prefixed tag, so each tool in this monorepo owns its own tag namespace.
    $tag = "h-desktop-search-$Version"

    New-Item -ItemType Directory -Force -Path $publish | Out-Null
    $artifact = "h-desktop-search-$Version.exe"
    $artifactPath = Join-Path $publish $artifact
    Copy-Item $exe $artifactPath -Force

    $hash = (Get-FileHash $artifactPath -Algorithm SHA256).Hash.ToLower()
    $size = (Get-Item $artifactPath).Length

    # Keep checksums for every published portable executable.
    Get-ChildItem $publish -Filter "h-desktop-search-v*.exe" |
        Sort-Object Name |
        ForEach-Object {
            "$((Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower())  $($_.Name)"
        } |
        Set-Content -Encoding ascii (Join-Path $publish "SHA256SUMS.txt")

    $packageVersion = (& cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages[0].version
    $built = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ss.fffZ")
    $commit = (& git -C $repoRoot rev-parse --short HEAD).Trim()
    $rustc = (& rustc --version).Trim()
    $cargo = (& cargo --version).Trim()
    $buildVersion = $Version.TrimStart("v")
    @"
H-DesktopSearch release build
tag: $tag
version: $packageVersion
buildVersion: $buildVersion
commit: $commit
dirty: false
built: $built
rustc: $rustc
cargo: $cargo
signed: no

artifacts:
$hash $size $artifact
"@ | Set-Content -Encoding ascii (Join-Path $publish "BUILD.txt")

    Write-Host "==> commit and push release artifacts"
    & git -C $repoRoot add H-DesktopSearch/publish
    if ($LASTEXITCODE -ne 0) { throw "git add for publish failed." }
    & git -C $repoRoot commit -m "release(h-desktop-search): publish $Version"
    if ($LASTEXITCODE -ne 0) { throw "Release commit failed." }

    Write-Host "==> tag $tag"
    & git -C $repoRoot tag -a $tag -m "H-DesktopSearch release $Version"
    if ($LASTEXITCODE -ne 0) { throw "git tag failed." }

    if (-not $NoPush) {
        & git -C $repoRoot push
        if ($LASTEXITCODE -ne 0) { throw "git push failed." }
        & git -C $repoRoot push origin $tag
        if ($LASTEXITCODE -ne 0) { throw "git push tag failed." }

        if (Get-Command gh -ErrorAction SilentlyContinue) {
            $prerelease = if ($Prerelease) { "--prerelease" } else { "" }
            $title = "H-DesktopSearch $Version"
            $notes = "See [CHANGELOG.md](https://github.com/manoharanhariharan/tools/blob/main/H-DesktopSearch/CHANGELOG.md) for details."
            & gh release create $tag $artifactPath "$publish\SHA256SUMS.txt" "$publish\BUILD.txt" `
                --title $title $prerelease --notes $notes
            if ($LASTEXITCODE -ne 0) { Write-Warning "gh release create failed (non-fatal)." }
        } else {
            Write-Warning "gh not found; skipped GitHub Release creation. Install gh or create the release manually."
        }
    }

    Write-Host ""
    Write-Host "Published $artifact"
    Write-Host "SHA256   $hash"
    Write-Host "Tag      $tag"
} finally {
    Pop-Location
}
