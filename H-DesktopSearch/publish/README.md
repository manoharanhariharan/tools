# Published builds

Committed, ready-to-run portable executables live here. Each build uses the
`h-desktop-search-vYY.MM.DD.N.exe` naming format and is accompanied by
`BUILD.txt` (source commit, toolchain and build time) and `SHA256SUMS.txt`.

## Adding a build

```powershell
.\scripts\release.ps1
```

The release task runs the quality gates, builds `target/release/H-DesktopSearch.exe`,
publishes it here and commits the artifact with its checksums.
