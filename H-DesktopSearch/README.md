<p align="center"><img src="assets/logos/logo.png" alt="H-DesktopSearch logo: an orange folder with a magnifying glass" width="160"></p>

<h1 align="center">H-DesktopSearch</h1>

<p align="center"><strong>Find any file on your computer as fast as you can type.</strong></p>

<p align="center">
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-0078D4" alt="Platforms: Windows | macOS | Linux">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-4c1" alt="License: GPL-3.0"></a>
</p>

<p align="center">
  <a href="#build-and-run">Get started</a> &middot;
  <a href="#features">Features</a> &middot;
  <a href="docs/user-guide.md">User guide</a> &middot;
  <a href="#development">Development</a>
</p>

H-DesktopSearch is a free, open-source desktop file search app for Windows, Linux and macOS,
written in Rust. It indexes every file and folder on your drives, keeps the index cached, and
filters millions of entries on every keystroke.

<p align="center"><img src="docs/media/h-desktop-search-hero.png" alt="H-DesktopSearch main window showing search results"></p>

## Features

- **All drives, one search box.** Results sort by name, path, size or date.
- **Ribbon UI.** A tab strip with an accent **File** menu tab and padded **Home**, **Operations**,
  **View** and **Options** tabs groups the commands like a modern file manager, with filters,
  content search and saved searches on the Home tab. Long button labels wrap onto two lines instead
  of being clipped, and the application icon sits at the left of the strip.
- **Native file icons and a ruled grid.** Result rows show Explorer's own icon for each file type
  (folders, PDFs, Office documents, archives, executables, …) on a grid with visible column rules;
  the columns share the window width so nothing is clipped at the right edge.
- **Content search.** A second box searches inside the files of the current results and lists every
  matching line in a right-hand pane, with the matched text highlighted. Reads UTF-8 and UTF-16,
  skips binaries and cloud placeholders, and stays bounded and cancellable.
- **Quick return from the tray.** With Quick search on, H-DesktopSearch keeps running in the
  notification area; double-tap **Ctrl** anywhere in Windows to bring the main window forward.
- **Fast NTFS indexing (Windows).** Turn on **Fast NTFS indexing** and a small elevated helper
  reads each drive's master file table directly, indexing a drive in seconds. The main window never
  needs administrator rights; without the helper, H-DesktopSearch uses a parallel folder scan.
- **Instant startup.** Indexes are cached on disk and refreshed in the background. With **Fast NTFS indexing** on, refreshes are incremental through the NTFS USN change journal: only files created, renamed, moved, deleted or changed since the last checkpoint are patched, without rereading the whole drive.
- **Everything-style queries.** Combine filters, wildcards and operators:

  | Query | Finds |
  | --- | --- |
  | `ext:pdf invoice` | PDFs with "invoice" in the name |
  | `size:>100mb` | files larger than 100 MB |
  | `dm:today` | files modified today |
  | `folder:src` | folders whose name contains `src` |
  | `report !draft` | "report" but not "draft" |
  | `jpg\|png` | either term |
  | `regex:^\d{4}-` | names matching a regular expression |

- **Preview and edit.** Text files open in an inline editor (Ctrl+S saves, keeping the encoding and
  line endings); images and folder listings preview too. PDFs render with page navigation, Word
  documents render converted pages, spreadsheets/presentations preview their text, videos show a
  decoded frame or Explorer thumbnail, and audio files show tags, cover art or a waveform; other
  formats keep a typed card with the first bytes behind a collapsed hex dump.
- **The results are always in view.** The preview/content pane is resizable but clamped, so a
  dragged or remembered width can never hide the result list.
- **Shell actions.** Open, show in folder, Properties, copy path or name, open in an external editor.
- **Multi-selection and maintenance.** Ctrl/Shift-click, select all/none/invert, delete with one
  confirmation, bulk rename with a checked preview, CSV export and a printable result list.
- **A result table you can shape.** Every header sorts (click to sort, click again to reverse),
  drag headers to rearrange columns, and reset columns from **View**; show Name, Folder Path, Size,
  Attributes, File Extension, Owner, Last Modified, Last Accessed, Creation Date, Type, Tags,
  MD5 Checksum and Permissions, switch between **Standard**, **Detailed** and **Thumbnail**
  display types, use the **Refine** pane and category tabs, and keep the filters, columns and
  column order between sessions.
- **Settings that mirror the reference.** An Options sidebar with Files folder rules (automatic
  drives and user folders, skipped system folders), Browsers options, Indexing & Performance,
  Advanced options, Appearance and Search/hotkey pages.
- **Quick search bar (Windows).** Press **Alt+Space** anywhere for a launcher-style search box that
  ranks programs and close matches first. H-DesktopSearch keeps running in the notification area
  when its window is closed.
- **Ten themes.** Dark, Light, PRemoteM, Secret Key, Greystone, Asphalt, Wine, Forest, Soil and
  High Contrast, with live swatches in Settings and a quick picker in the ribbon's tab strip.
- **Keyboard map.** Press **?** or **Ctrl+/** anywhere to see every shortcut, including the
  quick-search bar keys.
- **Folder exclusions.** Exclude any folder (and everything under it) from the index — from
  Settings, or by right-clicking a folder result and choosing **Skip folder in index**.
- **Additional folders.** Index folder roots outside the fixed drives (removable or network
  volumes, or folders on a drive you excluded) from Settings; edits apply immediately.

## Platforms

| | Windows | Linux | macOS |
| --- | :---: | :---: | :---: |
| Folder scan indexing | &#x2713; | &#x2713; (from `/`) | &#x2713; (from `/`) |
| Fast NTFS indexing | &#x2713; | | |
| Quick search bar | &#x2713; | | |
| Properties dialog | &#x2713; | | |
| Start as administrator | &#x2713; | | |
| Search, preview, editing | &#x2713; | &#x2713; | &#x2713; |
| Content search | &#x2713; | &#x2713; | &#x2713; |
| Delete, bulk rename, export, print | &#x2713; | &#x2713; | &#x2713; |

## Performance

Measured on a machine with 7 drives and 13 million files, without admin rights:

| Task | Time / size |
| --- | --- |
| Folder scan of a 4.2 M-entry SSD | 18.7 s |
| Load that drive from cache | 0.35 s |
| Typical search | 7&ndash;90 ms |
| All 13 M entries, unfiltered | 35 ms |
| Memory use | ~1.6 GB |

## Build and run

You need a recent stable [Rust toolchain](https://rustup.rs/). The pinned toolchain in
`rust-toolchain.toml` is installed automatically.

**Windows**

```powershell
cargo build --release
.\target\release\H-DesktopSearch.exe
```

Click **Fast NTFS indexing** in the status bar to switch to MFT indexing (one UAC prompt for the
helper).

**Linux** needs the Wayland and xkbcommon development files (Debian/Ubuntu:
`sudo apt install pkg-config libwayland-dev libxkbcommon-dev`). **macOS** needs nothing extra.

```sh
cargo build --release
./target/release/H-DesktopSearch
```

## Published builds

Ready-to-run portable executables are kept in `publish/` using the
`h-desktop-search-vYY.MM.DD.N.exe` naming format. Each published build is accompanied by
`BUILD.txt` (source commit, toolchain and build time) and `SHA256SUMS.txt`.

The release task does the full flow in one command:

```powershell
.\scripts\release.ps1
```

It runs the quality gates, commits the source, builds the release binary, updates `publish/`,
commits the release artifacts and pushes. Use `-Version`, `-Message`, `-SkipTests`,
`-IncludeUntracked` or `-NoPush` to override parts of the flow.

## Documentation

- [User guide](docs/user-guide.md): the window, search syntax, editing, shortcuts and settings
- [Architecture](docs/architecture.md): index layout, MFT reader and search engine
- [Changelog](CHANGELOG.md)

## Development

Changes are committed and pushed straight to `main`, one commit per fix; no pull request or review
is needed.

Run the same checks as CI before pushing:

```powershell
cargo fmt -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo deny check
```

To benchmark against a real drive:

```powershell
$env:H_DESKTOP_SEARCH_BENCH_ROOT = "D:\"; cargo test --release bench_real_drive -- --ignored --nocapture
```

CI ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)) formats, builds, lints and tests on
Windows (debug and release), Linux and macOS, and checks dependencies with `cargo deny` (policy in
[`deny.toml`](deny.toml)) and `cargo audit`. It also runs weekly so new advisories show up between
pushes. Third-party actions are pinned to commit SHAs; Dependabot keeps them and the crates in
`Cargo.lock` current.

## Repository layout

```text
src/            application, index, search, MFT helper, preview and UI
assets/logos/   application icon and logo
docs/           user guide, architecture and media
scripts/        release helper
publish/        committed portable builds with checksums and build metadata
```

## License

H-DesktopSearch is free software, licensed under the
[GNU General Public License v3.0 or later](LICENSE). It comes with no warranty; see
[LICENSE](LICENSE) for details.
