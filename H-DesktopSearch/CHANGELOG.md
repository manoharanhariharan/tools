# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- While H-DesktopSearch runs in the notification area/background (Quick search on), a clean
  **double-tap of Ctrl** anywhere in Windows brings the main window forward. The low-level
  keyboard hook ignores held-key repeats, `Ctrl` combinations such as `Ctrl+C`, and other keys
  typed between taps, only posts a non-blocking show request to the background window, and is
  removed with the tray icon.
- Skipped folders can be given an edited path before saving: right-clicking a folder result and
  choosing **Skip folder in index** now opens an editable folder-path dialog with a **Save**
  button (pre-filled with that folder), and the Files settings page has an **Edit path** button
  for the selected folder rule. Saving validates the folder, refuses duplicate rows when editing,
  applies the change, and re-indexes; invalid paths stay in the dialog with an error message so
  they can be corrected before saving.
- Incremental NTFS indexing through the volume USN change journal (`src/usn.rs`). A full MFT
  build records the journal ID, next USN and each entry's file reference number in the cache
  (format v4); a stale cached index on startup or the idle app every minute then reads only the
  journal records written since that checkpoint and patches creates, renames (including moved
  folders), deletes and metadata changes in memory without rereading the drive. A missing,
  recreated or wrapped journal, an oversized delta, or a patched index that fails its checks
  falls back to a full MFT rebuild. The elevated helper protocol now also serves delta requests
  (`U` request; `J`/`N` replies), while folder-scan indexes and extra folders keep their existing
  refresh behavior.
- Multi-page PDF preview: **Previous/Next** page controls render any page through the pure-Rust
  rasterizer instead of showing only the first page. Word `.docx` documents are converted with
  `docxide-pdf` and also render page by page (text extraction stays as fallback).
- Audio previews render a waveform (or embedded cover art) and videos show a decoded first frame
  via ffmpeg when installed, with shell thumbnails as fallback.
- New result columns: **Owner**, **Last Accessed**, **Creation Date**, **Tags**, **MD5 Checksum**
  and **Permissions**, alongside the grouped **Visible columns** menu (Common, Date and Time,
  Others). Owner, permissions and checksum load lazily on a background worker; checksums are
  bounded at 256 MB per file.
- Redesigned Settings dialog with an Options sidebar and pages: **Files** (folder table with
  default drives/user folders, system skip rules, Add/Remove/Modify/Reset), **Browsers** (Chrome,
  Edge and Firefox favorites/history options), **Indexing & Performance** (schedule, daily time,
  index location, clear/reindex, cloud content size), **Advanced** (file types table, starts with
  Windows, keyboard shortcut, search history, search as you type, English language, categories to
  display), **Appearance** and **Search & hotkey**.
- Category tab strip under the search boxes with colored icons and result counts, a collapsible
  left **Refine** pane (Date, Creation Date, Keywords, Filename, add/remove refinements) and a
  **View** display-type picker: **Standard**, **Detailed** and **Thumbnail** (virtualised card grid).
- Real previews for known document and media types in the right pane: PDFs render their pages
  as a document image (`pdf-render`, pure Rust) with the page count underneath; Word
  (`.docx`/`.odt`), spreadsheets (`.xlsx`) and presentations (`.pptx`) preview their extracted
  text; videos and other shell-known formats show Explorer's thumbnail; audio files show their
  tags (title, artist, album), duration/rate/bitrate and embedded cover art; images still decode
  directly, with other image formats (SVG, TIFF, HEIC) using the shell thumbnail. Files with no
  handler or readable content fall back to a typed card.
- Windows shell thumbnail extraction (`src/thumbnails.rs`, `IShellItemImageFactory::GetImage`),
  PDF page rendering (`pdf-render`), document text extraction (`src/documents.rs`), and audio
  tag/cover reading (`src/media.rs`).
- Every result header is clickable and sortable, including Extension, Attributes and Type (sorted
  after filtering); drag a header onto another to rearrange the columns, and **View → Visible
  columns → Reset columns** restores the default columns and order. The arranged order is
  remembered between sessions.
- **Save search** moved from the ribbon to a star button beside the search text, where the search
  it saves is being typed.
- Native Windows file icons in the results table: each row asks Explorer for the icon of its file
  type (`SHGetFileInfoW` with `SHGFI_USEFILEATTRIBUTES`), rasterises it to RGBA and caches one
  texture per extension and size (16 px, or 32 px on a dense screen). A PDF now looks like a PDF
  and an executable like an executable; the vector mapping in `icons.rs` is only the fallback.
- A typed preview card for formats the preview cannot render: PDF, Word, spreadsheet, presentation,
  archive, program, video and audio files are named as such, with the first bytes kept behind a
  collapsed **Show the first bytes as a hex dump** disclosure instead of filling the pane with hex.
- `HDS_SCREENSHOT=<path>` developer aid: writes the rendered egui frame to a PNG every 20 frames,
  which also works when the desktop is locked and an external screen capture cannot.
- Ribbon UI with **Home**, **Operations**, **View** and **Options** tabs (groups of large buttons
  drawn with vector icons, and a small File menu).
- Content search: a **Search for file content** box reads the files of the current results on a
  bounded, cancellable worker pool (UTF-8/UTF-16, binary and cloud-placeholder skipping, size and
  per-file match limits) and shows matching files and lines with highlighted text in a new
  right-pane **Content** tab.
- Filters under the search boxes: Files/Folders chips and file-type chips, plus ribbon date and
  size filters that write `dm:`/`size:` terms into the query.
- Multi-selection (`Ctrl+click`, `Shift+click`, `Ctrl+A`, select none/invert) and Operations-tab
  **Delete** (one confirmation, background deletion, re-index) and **Bulk rename** (name-only
  find/replace with a checked, previewed plan).
- **Export** as CSV and **Print list** as a printable HTML page, built from a snapshot on a worker
  thread (up to 200,000 rows).
- View options: visible columns (Name, Folder Path, Size, Last Modified, File Extension,
  Attributes, Type), automatic size units or exact bytes, date-and-time/date-only/relative dates,
  and window font size; all persisted.
- Saved searches on the Home tab, and **Add search path** / **Add directory** for indexing another
  folder.
- **Options → Start as administrator** (Windows, relaunches elevated) and **File → New instance**
  (a second copy that leaves the hotkey and tray icon to the first).

### Fixed

- Settings sidebar entries and folder paths are left-aligned with padding; skipped folders are
  colour-coded red in the Files table and folder right-click now offers a red **Skip folder in
  index** action. The Options window sizes itself to the screen so its main pages need no
  vertical scroll.
- Selected result rows use a high-contrast text colour, result columns shrink/clip inside the
  results pane instead of drawing under the preview pane, and scrollbar handles use the
  contrasting text colour with a wider bar.
- Audio files get inline **Play audio / Stop audio** controls (Windows MCI) and videos get
  **Play video** (default media player) in the preview pane.
- The results pane can no longer be squeezed away by the preview/content pane: the right pane's
  width is clamped to what the window can spare (at least 300 px, or 440 px on wider windows, stay
  for the result list), including when shrinking the window or restoring a width remembered from a
  larger window.
- The header no longer stretches over the whole window. Its first row is allocated at a fixed
  height, so the search boxes, the results table and the preview pane always keep their room; the
  theme, keyboard-map and Settings buttons are laid out from the right edge and can no longer be
  pushed past the window edge, and the keyboard-map button shortens to `?` on narrow windows.
- The two-line brand block that spilled out under the app mark is gone; the window title carries
  the name.

### Changed

- The Options window no longer has an outer page scrollbar: the window is sized to the available
  screen area, pages fit directly in the window, and the unused sidebar footer labels
  (Connected sources, Emails & Organizer, Cloud Connections, AI, Online Help) are removed.
- Settings now has global **Confirm** and **Cancel** buttons at the bottom. Confirm saves all
  edits, applies deferred changes (theme, hotkey/quick search, startup registration, folder rules,
  file types) and closes the window; Cancel, Esc or the window close button restores the settings
  captured when Options opened and discards uncommitted edits.
- Ribbon icons are multi-coloured (golden folders and stars, white pages with coloured document
  marks, green refresh, orange sizes, red delete, …) instead of one accent-coloured outline set,
  matching the reference's colourful toolbar look.
- The top-level menu is now a proper tab strip: **File** is an accent-filled tab opening the file
  menu, **Home/Operations/View/Options** are padded tab elements with a filled, outlined active tab
  that opens onto the ribbon surface, and the strip has clear spacing and tab hover states. The
  application icon replaces the letter badge.
- Ribbon buttons use larger 24 px icons and 11 pt labels on 84×62 buttons, and group captions are
  centred under their groups, matching the reference ribbon's proportions.
- The results table is a ruled grid: header and body share one divider colour (`theme::grid`), so
  each column reads as a continuous line, and column widths are recomputed from the pane width
  (Name and Folder Path share the surplus or shortfall, fixed columns keep their width), so the
  table fills the window and never clips the rightmost visible column.
- Ribbon buttons are 76×58 and their labels wrap onto at most two balanced lines, eliding only a
  line that still does not fit; disabled buttons keep legible muted icons instead of near-invisible
  ones, and the app mark is a smaller square.
- The search row is two framed fields with the magnifier inside; the `.` / `\` / `Aa` toggles are
  bordered toggle buttons with tooltips and all three fit at the right edge.
- Every icon is now a vector shape drawn with the painter (`src/icons.rs`) instead of an emoji
  character. egui's fonts carry no emoji, so the ribbon, result rows and markers used to show empty
  boxes; they stay crisp at any size and need no font glyph.
- Ribbon labels wrap onto two lines and are shortened with `…` only when a line still does not
  fit, so they no longer bleed into the neighbouring buttons or lose their names.
- The PRO badges are gone, with the buttons that carried them; the toolbar now shows only features
  this build actually offers.
- Result rows and the preview list show a file-type icon (document, folder, PDF, Word, sheet,
  slides, image, video, audio, archive, code, program, text) picked from the extension.
- The results header is a flat, bordered band: every column can be sorted by clicking its header,
  the active column shows a painted arrow, and columns are separated by rules.
- The chrome is tighter and squarer (smaller corner radii, spacing and padding), so the window reads
  as a native grid rather than a soft, rounded applet.
- The file-type picker offers Documents, Spreadsheets, Presentations, Images, Audio, Video,
  Archives and Code groups.
- H-DesktopSearch: a Windows desktop app (egui) modelled on Everything, with one search box over
  every fixed drive.
- App icon (an orange folder with a magnifying glass), embedded in the exe and shown in the window and taskbar.
- Hero screenshot in `docs/media/`.
- README: CI, platforms and license badges and a row of quick links under the tagline.
- NTFS master file table indexing, with a parallel folder scan as the fallback. **⚡ Fast NTFS
  indexing** starts a small elevated helper (one UAC prompt) that reads the master file tables for
  the window, which keeps running without administrator rights (FC-18).
- Per-drive index cache in `%LOCALAPPDATA%\H-DesktopSearch\index`, loaded at startup and refreshed
  in the background when older than a configurable age (default 60 minutes); F5 re-indexes.
- Everything-style query language: AND terms, `"phrases"`, `!negation`, `a|b`, wildcards, path
  terms, `ext:`, `file:`, `folder:`, `size:`, `dm:`, `regex:` and `path:`, plus Match case,
  Match path and Regex toggles.
- Results table sortable by name, path, size (folders show their total size) and date, with
  precomputed sort orders, parallel filtering and a cross-drive merge.
- Preview pane for text, images, binary (hex) and folders, with an inline editor that keeps the
  BOM and CRLF line endings, detects changes made on disk, and asks before discarding edits.
- Open, Show in folder, Properties, Copy path and name, and External editor (`H_DESKTOP_SEARCH_EDITOR`,
  `VISUAL` or `EDITOR`, else Notepad) from the context menu, preview pane and keyboard shortcuts.
- Ten theme presets (Dark, Light, PRemoteM, Secret Key, Greystone, Asphalt, Wine, Forest, Soil
  and High Contrast) with swatches in Settings, a top-bar picker and persistence between sessions.
- A top bar with the application mark, a theme picker, Settings and a Shortcuts button (now part of
  the ribbon's tab strip); the results and preview panes get dedicated empty states.
- A keyboard map window (`?` or `Ctrl+/`, also View > Keyboard map) that groups every shortcut,
  including the Windows quick-search bar keys.
- `Ctrl+,` opens Settings.
- Folder exclusions: exclude a folder (and its contents) from the index from Settings, or by
  right-clicking a folder result and choosing "Skip folder in index". Edits apply and
  re-index immediately; while exclusions are set, drives are indexed with the folder scan so the
  exclusions are always honored.
- Additional folders: index folder roots outside the fixed drives (removable and network volumes,
  or folders on an excluded drive) as volumes of their own from Settings. Paths keep their real
  root, edits apply immediately, and folders already covered by an indexed drive are refused to
  avoid duplicate results.
- Settings for the editor command, which drives to index and cache age; window size, sort,
  search options and theme persist between sessions.
- User guide, architecture notes and an opt-in benchmark (`H_DESKTOP_SEARCH_BENCH_ROOT`).
- CI on Windows (check, `clippy -D warnings`, tests) plus `cargo deny` and `cargo audit`. The
  dependency policy in `deny.toml` checks the Windows graph, keeps advisory checks on, allows
  only reviewed licenses and crates.io sources. A lint policy in `Cargo.toml` requires
  `// SAFETY:` comments on `unsafe` blocks (MIN-03).
- CI also runs the tests in the release profile (overflow checks off) and runs every week, so new
  advisories and yanked crates show up between pushes. Third-party actions are pinned to
  commit SHAs, and Dependabot proposes updates (MIN-04).
- Quick search bar: a system-wide hotkey (default Alt+Space, configurable in Settings) opens a small
  always-on-top search box that ranks programs and close name matches first. Enter opens the
  result, Ctrl+Enter shows it in its folder, Shift+Enter shows all results in the main window.
- Notification area icon while quick search is on: clicking it shows the window, and its menu
  offers Open H-DesktopSearch, Quick search and Exit. Starting H-DesktopSearch again shows the running instance.
- Linux support. H-DesktopSearch used to find no drives on Linux, so nothing was indexed and every search
  came back empty. It now indexes the file system root `/` with the folder scan, including the
  file systems mounted below it but not `/proc`, `/sys`, `/dev` and `/run`. Paths use `/`, and
  `\` and `:` are ordinary characters of names. The cache lives in `$XDG_CACHE_HOME/h-desktop-search`
  (by default `~/.cache/h-desktop-search`). The external editor defaults to `H_DESKTOP_SEARCH_EDITOR`, else
  `xdg-open`. Fast NTFS indexing, quick search and Properties are Windows-only and hidden there.
  CI also checks, lints and tests on Linux.
- macOS support. As on Linux, the one volume is `/`, indexed with the folder scan. The scan does
  not enter `/System/Volumes`, whose data volume already appears at `/` through firmlinks (it
  would list every user file twice), or `/dev`. The cache lives in `~/Library/Caches/H-DesktopSearch`.
  Open uses `open`, Show in folder selects the item in the Finder (`open -R`), and the external
  editor defaults to `H_DESKTOP_SEARCH_EDITOR`, else the default text editor (`open -t`). `windows-sys`
  is now a Windows-only dependency. CI also checks, lints and tests on macOS.
- The package and repository descriptions name Windows, Linux and macOS, and the repository
  has the topics `linux`, `macos`, `cross-platform`, `egui` and `everything`. The package has
  crates.io keywords and categories.

### Changed

- The project is renamed H-DesktopSearch: the crate and executable (`H-DesktopSearch.exe`), window
  title, quick search title, tray tooltip, cache folders (`%LOCALAPPDATA%\H-DesktopSearch`,
  `~/Library/Caches/H-DesktopSearch`, `$XDG_CACHE_HOME/h-desktop-search`), settings, environment
  variables (`H_DESKTOP_SEARCH_EDITOR`, `H_DESKTOP_SEARCH_BENCH_ROOT`), helper pipe names, hero
  image and repository metadata all use the new name. Indexes and settings from earlier versions
  are not carried over; the first start rebuilds them.
- H-DesktopSearch is licensed under the GNU General Public License v3.0 or later. The `LICENSE`
  file, the package's `license` field and the README's License section say so.
- Changes are pushed straight to `main` instead of going through pull requests. Force pushes and
  deleting `main` stay blocked, and `AGENTS.md` and the README's Development section say so.
- README and user guide: the reveal action is called "Show in folder", matching the app.
- The hero image shows the H-DesktopSearch name and says it runs on Windows, Linux and macOS.
- Only the rendered hero image (`docs/media/h-desktop-search-hero.png`) is in the repository; its
  source and renderer in `promo/` are kept local.
- README: rewritten with a screenshot, a query example table, a per-platform feature table,
  published-build notes, a repository layout and separate Build and Development sections.
- `AGENTS.md` keeps the short project guidelines and adds the release task.
- With quick search on (the default), closing the window no longer exits H-DesktopSearch: it keeps
  running in the notification area so that the hotkey keeps working. **Exit** (in the File menu or
  the icon's menu) quits, and turning quick search off in Settings restores the old behaviour. The
  first close explains this once and offers to exit instead.
- Dependabot now also proposes weekly updates for the crates in `Cargo.lock`, not only for the
  GitHub Actions. Fixes for crate advisories used to depend on someone running `cargo update`.
- eframe and egui_extras updated to 0.37 together (the separate Dependabot bumps mixed two egui
  versions and did not compile). Replaced the APIs 0.37 deprecates: `Id::new` → `Id::unique`,
  `TextEdit::vertical_align` → `TextEdit::align`.
- `Tab` switches between the search box and the results: from the search box it moves to the
  results (selecting the first one if none is), and from the results it returns to the search box
  with the query selected, so typing replaces it. It used to walk egui's focus order through the
  option toggles, column headers and other controls.

### Fixed

- On Linux and macOS, Help described a quick search hotkey and bar that only exist on Windows. That
  section is now shown on Windows only.
- Status-bar messages such as "Copied full path" stayed up until the next mouse move or key press
  instead of going away after six seconds. The window now wakes up to clear them.
- Choosing Save or Don't save when asked about unsaved changes after clicking another result could
  select a different file, if the index had updated while the question was open. The file clicked
  is now found again in the latest results, and nothing is selected if it is gone.
- Pressing F2 (or View > Preview pane) while editing a file in the preview pane hid the pane, and
  Save and Discard with it. The pane now stays while an edit is open.
- Closing H-DesktopSearch while its window was hidden in the notification area and an inline edit had
  unsaved changes left it running with no way to answer: the question about the changes waited for
  a window that stayed hidden. The window now comes back to ask.
- Opening a file in the external editor (Ctrl+E) froze the window while the editor was looked up
  on `PATH`, for as long as a slow or unreachable network folder there took to answer. The editor
  is now looked up and started in the background, and a failure still shows in the status bar.
- Pressing Enter on a focused button in Settings or Help (such as "Delete cached indexes") opened
  the selected search result instead, and the arrows and other result shortcuts moved or acted on
  the results behind the dialog. Result shortcuts now wait until Settings and Help are closed.
- Cancelling a drive that the NTFS helper is reading (for example by re-indexing it) now stops
  that read. Only drives still waiting for the helper could be cancelled; a running read went on
  to the end of the drive while every other drive waited behind it.
- On Linux and macOS the folder scan no longer runs until memory runs out on a bind mount that
  shows a folder inside itself (such as `mount --bind / /mnt/root`). Each folder is entered once;
  a second path to it is listed but not entered and counted as not followed.
- The folder scan now counts every folder it lists but does not enter. On Linux and macOS, `/proc`,
  `/sys`, `/dev`, `/run`, `/System/Volumes` and symbolic links to folders were left out of the
  count, so the status bar presented the index as complete.
- Fast NTFS indexing no longer gives a file the name or size of a deleted one: a leftover extension
  record of a deleted file was merged into whatever file reused its base record. Extension records
  now count only when their base reference's sequence number matches.
- Fast NTFS indexing no longer aborts H-DesktopSearch when memory runs out while it stores the names and
  hard links of a huge volume: only the record table was allocated with a fallback, the names
  and links grew without one. Running out of memory there now falls back to the folder scan too.
- Fast NTFS indexing no longer loses records that lie in a sparse run of the master file table:
  they were read as zeros, so those files and everything under them silently went missing. Such
  a table now fails the read, and the folder scan indexes the drive instead.
- Searching several drives copied every drive's results twice more than needed on each
  keystroke, and merging them started new threads for every round, more than the CPU runs at
  once with many drives. The matches now go straight into each drive's result list, and the
  merge uses at most as many threads as the CPU runs at once, each started once, and none for
  small results.
- A search whose filter thread crashed was taken for a cancelled one, so no answer came and the
  search spinner kept turning. A crash while searching, merging or ranking now shows an error for
  that query, and the next query is searched as usual.
- Showing the path of an entry more than 512 folders deep whose top folder was never filled in
  (a slot left empty while building the index) crashed H-DesktopSearch. The path is now written from
  its topmost folder, as it already was for shallower entries.
- On Linux and macOS the Date Modified column showed UTC times and `dm:today`, `dm:yesterday` and
  `dm:2026-01-15` started at UTC midnight, so both were off by the local UTC offset. Times now use
  the system time zone (`TZ` or `/etc/localtime`), and each date starts at its own local midnight,
  also across a daylight-saving change, as on Windows.
- Properties (`Alt+Enter` or the context menu) showed no dialog. The shell builds the dialog on a
  thread of its own that, while starting, needs the thread that asked for it to handle messages,
  and that worker thread ended as soon as the request was made. It now keeps handling messages
  until the dialog closes.
- When the quick search bar was told to close (such as by `Alt+F4`) just as the hotkey reopened
  it, the bar stayed open but counted as closed, so the next hotkey press seemed to do nothing.
  The reopen now wins, and the next press closes the bar.
- The quick search bar no longer refuses to open names that end in a dot or space, or that look
  like a device name (`CON`, `NUL.txt`), on systems other than Windows. Only Windows' shell would
  open a different item for those; the main window already made this check on Windows only.
- Turning quick search off no longer freezes the window for up to a second while the hotkey thread
  removes the tray icon. The thread is only asked to stop; turning quick search back on waits on
  its own thread for the old hotkey to be freed, and H-DesktopSearch waits for the icon after its window
  has closed when it exits.
- Turning quick search off or exiting after the hotkey thread had already stopped no longer sends
  H-DesktopSearch's private stop message to the thread's old window handle, which Windows may by then
  have given to another program's window.
- A lock poisoned by an earlier panic no longer brings down the quick search bar or the hotkey
  thread. Taking the bar's state or the next hotkey panicked again, and in the hotkey window's
  procedure that panic crossed into Windows and aborted H-DesktopSearch. The lock is now taken anyway.
- Clicking a quick search result in the same frame as typing no longer opens a result of the
  previous query. Clicks now wait for the search of what was typed, as `Enter` already did.
- Icons in the results, preview pane, sort arrows and status bar (🗀 🗋 ⚡ ⏶ ✔ …) rendered as empty
  boxes: egui 0.37 only bundles its emoji fonts with the `monochrome_emoji_fonts` feature, which is
  now enabled. The few characters no bundled font has (`●`, `→`, `↑`, `↓`) are replaced.
- The deep-chain path query test (FC-12) no longer fails at random in CI: its 500 ms limit sat
  right at the time a glob query takes on a CI runner (520–550 ms). The limit is now 1.5 s, which
  still catches the old quadratic behaviour (about 2 s).
- Choosing *Edit in preview pane* or pressing F4 again while already editing no longer resets the
  buffer and silently discards unsaved changes (FC-03).
- Saving an inline edit no longer recreates a file that was deleted on disk without asking, and
  detects a file that was replaced or rewritten even when its modification time was kept. The
  file is checked and written through one handle, so the path cannot be swapped in between, and
  a copy of the original is kept until the write completes, so a failed save no longer leaves
  it truncated (FC-04).
- A corrupt index cache with an out-of-range build timestamp no longer crashes H-DesktopSearch at
  startup; it is ignored and rebuilt. Loading also rejects caches for another drive, files over
  4 GiB, invalid name ranges, parent loops, incomplete or duplicated sort orders and trailing
  data (FC-02).
- Finishing an index no longer runs its four sort orders side by side. Each sort already uses
  every core, so a large drive briefly ran up to four times as many sort threads as cores and
  held four merge buffers at once, multiplied again when several drives finished together. The
  sorts now run one after another.
- A crafted index cache can no longer make loading run out of memory and crash. Its entry count
  was bounded only by the 4 GiB file size, so it could declare over 100 million entries, needing
  more than 12 GiB while loading. Caches with more than 64 Mi entries (the NTFS reader's limit)
  are now rejected and rebuilt, and the file's bytes are freed before the remaining checks run.
- The index the NTFS helper sends is freed in the same way before its tree and sort orders are
  checked, instead of staying in memory beside the parsed copy until the checks finish.
- A drive with more than 64 Mi entries is no longer written to a cache that loading would reject.
  Its index is still built and searchable, and the drive indicator's hover text says why it is
  not cached.
- Date filters such as `dm:2026-01-15` or `dm:>2026-07-01` now start at local midnight of that
  date. They used the UTC offset in effect today, so for a date on the other side of a
  daylight-saving change the day started and ended an hour early or late. `dm:today` also starts
  at the right time on the day the clocks change.
- Editing a file longer than its preview no longer reads it on the UI thread without a limit.
  The whole file is read on the preview thread, never more than 8 MB, even if it grew after it
  was previewed, and only if it is still a regular file available locally (FC-05).
- Files nested more than 512 folders deep now get their real full path. Before, the top folders
  were dropped and the rest attached to the drive root, so open, edit and save could act on a
  different file. Path sorting and folder sizes use the full depth too, the NTFS index no longer
  skips such files, and caches whose entries do not all reach the root are rejected (FC-06).
- Image previews work on local drives. They used a malformed `file://D:\…` URI that egui's loader
  turned into a network path. Images are now read and decoded on the preview thread within byte,
  size and memory limits, show only their first frame, are scaled down to fit the pane, and their
  texture is freed with the preview. egui's whole-file image loaders are no longer installed (FC-08).
- A malformed image that makes the decoder panic no longer stops previews. The panic ended the
  preview thread, so no other item previewed again (and release builds closed H-DesktopSearch, losing
  unsaved edits); now the pane shows "Cannot show image" for that file.
- Selecting a cloud or archive placeholder that is recalled when it is opened (the
  "recall on open" attribute some sync and storage tiering providers use) no longer downloads it.
  Only offline and recall-on-access placeholders were skipped before; now these get the same
  "not fully available on this device" message instead of a preview.
- Inline editing is limited to files up to 1 MB (was 8 MB); larger files say to use the external
  editor. The editor lays out the whole file as one block of text on every keystroke, so a
  multi-megabyte file took seconds per change and hundreds of MB of memory. A save also no longer
  keeps a second full copy of the text while it runs.
- Save backups in `%LOCALAPPDATA%\H-DesktopSearch\backup` no longer pile up forever. A copy kept after a
  failed save, or one another program held open when the save tried to delete it, stayed there for
  good; H-DesktopSearch now deletes copies older than 7 days when it starts. Like the other writes there,
  the cleanup refuses to work through a junction or symbolic link.
- Open, Show in folder and Properties no longer freeze the window. They ran on the UI thread, where
  looking up the program or building the properties dialog for an item on a slow network share or
  a cloud placeholder could hang H-DesktopSearch for seconds. They now run in the background. Windows'
  own dialogs, such as choosing a program for a file type without one, still appear, and other
  failures are reported in the status bar as before.
- Opening a result or showing it in its folder from the quick search bar no longer freezes
  H-DesktopSearch either. The bar closes at once and the shell works in the background; a failure that
  comes later is reported in the main window's status bar.
- Small correctness fixes (MIN-02):
  - Dates such as `dm:2026-02-31` are rejected instead of rolling over into the next month.
  - A file with mixed `CRLF` and `LF` line endings is no longer converted silently. The editor
    says which ending saving will use, and it is the more common one rather than CRLF whenever
    any line had it.
  - A drive whose indexing thread cannot start shows as failed instead of waiting forever.
  - The drive indicator's hover text reports items a folder scan could not read and cache-save
    errors, which were discarded before.
- The NTFS reader rejects invalid `$MFT` data runs (a negative LCN read as `u64::MAX`, overflowing
  or zero-length runs, runs past the end of the volume) and inconsistent volume geometry, and caps
  the record count at 64 Mi. It falls back to the folder scan instead of reading wrong offsets or
  panicking. Records shorter than the fixed header are skipped instead of read out of bounds (FC-10).
- The window no longer stops responding while the NTFS helper reads a drive. The status bar asked
  whether the helper was still running every frame, and that question waited until the whole
  master file table had been read and sent, so the window froze ("Not Responding") and the
  progress percentage never showed. The answer is now kept apart from the running request.
- An index from the NTFS helper that fails the cache checks no longer turns fast indexing off. The
  helper was dropped as if the connection had broken, so every later drive used the folder scan
  until fast indexing was started again with another UAC prompt. Only a broken or garbled
  exchange stops using the helper now; the rejected drive alone falls back to the folder scan.
- Re-indexing while the NTFS helper is busy no longer queues a full master file table read for
  every superseded job. A cancelled job still asked the helper to read its drive once the pipe was
  free and only then dropped the result, so pressing F5 a few times kept the helper (and the
  spinner) busy for several complete reads. A job cancelled while it waits is no longer sent.
- The elevated NTFS helper stops reading a drive as soon as H-DesktopSearch stops listening (closed or
  gave up on the request). It used to read the whole master file table to the end first, so an
  elevated process kept loading the disk after the window had gone.
- A hung NTFS helper no longer stalls indexing for the rest of the session. H-DesktopSearch waited for
  its answer without a time limit, so a helper stuck on a failing disk kept that drive, and every
  NTFS drive queued behind it, indexing forever. The helper reports progress several times a
  second while it reads; after two minutes without a word H-DesktopSearch stops using it, and the drive
  falls back to the folder scan.
- On NTFS volumes with clusters smaller than a master file table record (formatted with 512-byte
  clusters, for example), a record split across two fragments of the table no longer throws off
  every record after it. Each fragment was cut into records from its own start, so the rest of
  the table was misread: the drive fell back to the slow folder scan, or, when the table had
  spare room, only the first fragment's files were indexed while the drive showed as ready.
  Records are now numbered by their position in the table and put together across fragments.
- A corrupt or crafted NTFS volume can no longer make the master file table reader allocate
  terabytes and abort. A stored `$ATTRIBUTE_LIST` was read one whole run at a time, however long
  the run, before its declared size (at most 16 MB) was checked, and sparse runs had no length
  limit, so their byte counts could wrap. Only the bytes the list declares are read now, and a
  sparse run longer than the volume fails closed like other invalid runs.
- Reading a large master file table on a machine short of memory falls back to the folder scan
  instead of crashing. Its record state (up to about 3.7 GB below the 64 Mi record cap) was
  allocated in a way that ends the process when the memory is not there, so the documented
  fallback never ran.
- Files whose folder is deleted while the master file table is being read are no longer listed
  under whatever new folder reuses its record. The table is read from the live volume, and the
  reader ignored the sequence number NTFS adds to each parent reference, so such files showed up
  with wrong full paths. A parent reference must now match its record's sequence number, and
  entries whose parent does not are left out like other invalid ones.
- A bug in the master file table reader no longer ends H-DesktopSearch or its NTFS helper. Release
  builds aborted the whole process on any panic, so the helper's "the NTFS reader panicked" reply
  could never be sent, and H-DesktopSearch started as administrator closed instead of scanning folders.
  Release builds now unwind: the helper reports the failure and keeps serving, and H-DesktopSearch
  reading the table itself falls back to the folder scan for that drive.
- A panic in one drive's indexing job no longer takes the window down with it. The job held the
  shared drive-status lock while it failed, and the status bar's next read of that lock panicked
  the UI thread; reads now recover the status as it was.
- The drive indicator's hover text says how many linked folders (junctions, symbolic links and
  mounted drives) a folder scan listed without entering. Their contents were left out with no
  sign, so a disk mounted into a folder without a drive letter was never indexed while the drive
  looked complete.
- A fixed drive with an I/O fault no longer brings up a Windows error dialog before H-DesktopSearch's
  window opens. Checking each drive's file system at startup could show a "drive not ready" style
  system message; the check now fails quietly and the drive shows without a file system.
- Out-of-range numbers in queries, such as `size:9223372036854775807` or `dm:9223372036854775807y`,
  are reported as errors instead of panicking the search worker (debug builds) or wrapping into
  wrong filters (release builds). A relative date reaching back before 1601 matches every date.
  The saved re-index age is clamped to the settings range of one week (FC-09).
- Previewing a folder with millions of entries no longer collects and sorts all of them to show
  1,000. Only the first 1,000 in display order are kept while the rest are counted, and the
  listing stops as soon as another item is selected. The folder scan streams large folders in
  bounded batches, so a slow collector holds the workers back, and it can be cancelled part-way
  through a folder (MIN-01).
- Concurrent cache saves for the same drive no longer collide on one `<letter>.tmp` file, which
  made most of them fail under load. Saves use unique, exclusively created and synced staging
  files. A cancelled indexing job no longer replaces the cache, and an older snapshot never
  replaces a newer one from another instance. Leftover staging files are cleaned up (FC-07).
- Saving an inline edit no longer reads, hashes and backs up the whole file on the UI thread
  (FC-13):
  - The save runs on a worker thread, so checking, backing up, writing and flushing no longer
    freeze the window.
  - A file whose length changed since it was loaded is a conflict, found without reading it.
  - Overwrite streams the backup copy instead of holding the file in memory. A file that grew to
    gigabytes can be overwritten without using memory equal to its size.
- Extreme file times, which any user can set, and folder sizes that add up past the maximum no
  longer overflow. Debug builds panicked on the UI thread when such a row was shown; release
  builds could show a wrong date or a folder size of zero (FC-19).
- Deep folder trees index in linear time. Building the full paths for the path sort and summing
  folder sizes both cost time and memory proportional to the depth of every entry. A 32,000-level
  chain took about 4 s and 1.3 GB in release builds; it is now a few milliseconds. The path sort
  now orders folders by their names from the root, compared name by name. This is the same as
  sorting the full path text except where one sibling's name is a prefix of another's (`a` and
  `a b`), where folders sort by their own chain (FC-12).
- Path queries (`\`, `/`, `path:`, *Match path*) no longer rebuild every result's full path from
  the drive root. On a 20,000-level folder chain each keystroke took about 2 s; it now takes
  milliseconds, whatever the sort column (FC-12).
- A quoted term with a `/`, such as `"src/main"`, now matches full paths like the same term
  without quotes. Only unquoted terms had their `/` read as `\`, so quoted ones found nothing.
- `!folder:tmp` and `!file:tmp` now exclude the folders (or files) containing `tmp` and keep
  everything else. The `!` applied only to the text, so `!folder:tmp` meant "folders not
  containing `tmp`" and hid every file.
- A search sorted by name, size or date over several drives no longer copies its whole merged
  result list once more before returning it: about 40 MB of memory traffic per keystroke on a
  5-million-entry index.
- A keystroke no longer starts a thread per drive plus up to 32 more per drive (128 or more on a
  machine with four drives) to filter the index. All drives now share one set of at most as many
  threads as the CPU runs at once, and filtering fewer than 50,000 entries starts none.
- Date filters (`dm:2026-03-29`, `dm:yesterday`, `dm:>date`, `dm:<=date`, `dm:a..b`) now end each
  day at the next date's midnight. They used to add 24 hours to the day's start, so on a
  daylight-saving change day the range ended an hour early or late.
- The searcher no longer keeps an unfiltered result list for every sort order clicked (up to
  eight, about 320 MB on a 5-million-entry index). It keeps the last two, enough to flip a column
  between ascending and descending.
- If the search thread has stopped (after a crash in it), a search now reports "Searching stopped
  working. Restart H-DesktopSearch." instead of showing a spinner that never ends.
- Hiding the preview pane (F2 or *View → Preview pane*) while typing in its editor no longer
  leaves the arrow keys, Enter, F4, Ctrl+E and the other result shortcuts switched off until the
  pane was shown again and the editor lost focus.
- Pressing Enter, F4, the arrow keys and the other result shortcuts while typing in a Settings
  field (such as *External editor* or the hotkey) now edits the field. Enter used to open the
  selected result and the key never reached the field.
- When the preview went away while a save was running, finishing the save no longer drops what
  waited for it: closing the window or switching to another result now goes ahead, and the status
  bar reports whether the file was saved.
- With results sorted by name, keeping the selected item selected when new results arrive no
  longer checks every result: it looks only at the results with the same name. Clearing the query
  on a large index used to compare the name of every entry.
- The taskbar icon loaded at startup is now a shared system icon, so its handle is no longer
  leaked for the life of the process.
- A cache stamped with a build time more than five minutes in the future (clock skew, or a
  corrupt cache) no longer blocks every later save. The drive used to be rebuilt on every launch
  and its new index never written back, silently (FC-11).
- Items whose names end in a dot or a space are previewed, edited and saved themselves. Before,
  Win32 path normalisation sent these actions to a sibling (`report.txt.` opened `report.txt`), and
  the folder scan listed a `sub.` folder's twin `sub` or nothing. File-system calls and the folder
  scan now use verbatim `\\?\` paths. Open, Show in folder, Properties and External editor take
  only plain paths, so they are refused for such names and for device names such as `CON` (FC-15).
- The NTFS index lists a file with several hard links under each of them, as the folder scan
  does. It kept only one name per record before, so the two modes found different sets (MIN-04).
- When a save stops because the file differs on disk, the message says whether it was changed,
  replaced by a different file or deleted, and what Overwrite will do. Before, it said only
  "changed or was deleted", so Overwrite could write into a file that had replaced the original
  without saying so (MIN-04).
- Starting H-DesktopSearch or turning quick search on no longer freezes the window while Explorer is
  slow to add the notification area icon, for example while the taskbar restarts. The background
  thread now reports that it has started before it adds the icon, instead of after.
- When the quick search background thread ends unexpectedly while the window is hidden, H-DesktopSearch
  wakes up to bring the window back and say so. It used to depend on eframe happening to run the
  app's logic for a hidden window, so it could stay unreachable with no tray icon or hotkey.
- The quick search bar hides its window through the message queue instead of with a synchronous
  call made while its state is locked. Had Windows run the bar's UI again during that call,
  H-DesktopSearch would have hung waiting for its own lock.
- The quick search bar takes the keyboard focus once it is actually on screen. The hotkey thread
  used to make it the foreground window before the busy UI thread had shown it, so while
  H-DesktopSearch was indexing or merging, keystrokes could go to an invisible window.
- Pressing the quick search hotkey twice in quick succession closes the bar again. The hotkey
  decided by whether the window was already visible, which lags behind showing and hiding it, so
  a fast second press could open the bar again instead of closing it (and the other way round).
- The notification area icon's menu opens at the icon when opened with the keyboard (the Menu key
  or Shift+F10), instead of wherever the mouse pointer happened to be, and an item can be chosen by
  releasing the right mouse button over it.
- Restoring the notification area icon after Explorer restarts no longer leaks an icon handle
  each time; the icon is loaded as a shared resource.
- Turning quick search off or exiting releases the hotkey explicitly, before removing the
  notification area icon. It was left to window teardown, after the icon, so if Explorer was slow
  to respond, turning quick search back on could report the hotkey as taken by H-DesktopSearch itself.
- Leaving the hotkey field in Settings without changing the hotkey no longer registers it again.
  Each time the field lost focus the hotkey was briefly released and re-registered, so a press at
  that moment was lost. A hotkey that failed to register is still retried.
- Closing Settings while still typing in the hotkey field applies the hotkey typed there. Before,
  only leaving the field did, so Settings kept showing a hotkey that was never registered (and
  was not saved), with no error. Text that is not a hotkey gives way to the hotkey in effect when
  Settings closes, and its error no longer replaces a message saying why quick search is not
  working.
- `Shift+Enter` in the quick search bar no longer discards your saved search options for good. It
  still switches the main window to the default options so that it shows the bar's results, but
  only for the session: your own Match case, Match path and Regex choices are what is remembered,
  unless you change an option yourself afterwards.
- The save conflict check identifies the file by its full 64-bit volume serial and 128-bit file id
  (`FileIdInfo`) and compares its length as well as its content hash. The 64-bit file index used
  before cannot hold ReFS ids (MIN-04).
- `!` and the `file:`, `folder:`, `ext:`, `size:`, `dm:`, `regex:` and `path:` prefixes apply to a
  quoted phrase written after them: `!"old copy"` and `folder:"my docs"` work. They were searched
  for as text before (`!old copy`, `folder:my docs`). Inside quotes everything stays literal (MIN-04).
- Loading a cache checks that its sort orders are sorted exactly as a rebuild would sort them, so
  a tampered cache can no longer show results out of order (MIN-04).
- Indexing fails with a clear error instead of corrupting the index when a drive exceeds the
  index format's limits: about 4 billion entries (the folder scan's id counter used to wrap to the
  root's id) or 4 GiB of file names (offsets used to wrap onto other names) (MIN-04).
- The folder scan's id counter can no longer hand out ids past the limit when several workers run
  out at once. It used to wrap, so workers could draw the reserved id, the root's id and reused ids
  before noticing; it now stops at the last valid id.
- The folder scan stores a name that is not valid Unicode (an NTFS name with an unpaired
  surrogate) as `?`, as the NTFS index does, counts it as skipped and does not enter such a folder.
  It stored the name with a replacement character before, so the entry could not be previewed,
  opened or revealed, its contents were listed under a wrong path, and the drive looked fully indexed.
- The cache of unfiltered results (an empty query) holds the snapshot it was computed on instead of
  only its address, so a newer snapshot allocated at a reused address can never be shown the old
  results (MIN-04).
- Failures of Open report what ShellExecute returned (for example "no application
  is associated with this kind of file") instead of an unrelated last OS error (MIN-04).
- On a volume whose `$MFT` is fragmented enough that its run list continues in an
  `$ATTRIBUTE_LIST`, the NTFS reader no longer indexes only the records the first runs cover
  while reporting the drive as ready. It reads every piece the attribute list names, from the
  extension records holding them, and checks that the pieces join up and cover the whole table.
  A read that cannot be completed consistently falls back to the folder scan (FC-14).
- `cargo deny check` passes again: the lockfile moves `clipboard-win` from the yanked 5.4.1 to
  5.4.3, which the CI supply-chain job rejected (FC-16).
- The NTFS reader no longer defines `read_volume` twice for non-Windows targets, which stopped
  the crate from compiling there with E0428. CI only builds on Windows, so it went unnoticed.
- A drive whose root MFT record cannot be read (for example a torn read of the live volume) is no
  longer indexed as empty. No child record then matched the root, so the NTFS reader returned an
  index with no entries, which was shown as ready, saved to the cache and trusted until it
  expired. The read now fails and the folder scan takes over.
- The quick search bar no longer opens a result of an earlier query. After a query error such as
  `regex:(` it kept the old rows, so Enter opened one while the footer showed the error; and
  Enter pressed right after typing acted on the rows of the previous keystroke. Errors now clear
  the rows, and Enter, Ctrl+Enter and Ctrl+Shift+C wait until the search for what was typed has
  answered.
- Settings no longer accept a quick search hotkey of Shift plus a letter, digit or other ordinary
  key (such as `Shift+A` or `Shift+Space`). Windows reserved it system-wide, so no other program
  could type that capital letter or symbol any more. A hotkey needs Ctrl, Alt or Win, as the
  guide always said; function keys such as `Shift+F5` still work.

### Security

- Another program of the same user can no longer keep the NTFS helper from connecting by
  reconnecting to its pipe in a loop: the helper gave up on a busy pipe after 10 seconds while
  the window waited 60. It now keeps trying for as long as the window waits.
- When `%LOCALAPPDATA%\H-DesktopSearch` was a junction or symbolic link, saving the cache or a backup
  still created a missing `index` or `backup` folder inside the link's target before refusing
  the write. The data folders are now checked from the outermost down, and a missing one is only
  created once the folder above it passed, so nothing is created through a link.
- Another program can no longer stop H-DesktopSearch from starting by creating a window with the class
  name of H-DesktopSearch's hidden window: every start took it for a running H-DesktopSearch, asked it to show
  itself and exited. A window now only counts if its process runs the same H-DesktopSearch executable.
- Another program can no longer switch off the quick search hotkey and tray icon by posting one
  message to H-DesktopSearch's hidden window, whose class name is fixed and easy to find. The private
  stop message now has to carry a random value only H-DesktopSearch knows, and is ignored otherwise.
- External editor launches no longer go through `cmd /C`, so shell syntax in a file name (such as
  `a&calc&.txt` or `%VAR%`) can no longer run commands. The editor is resolved on `PATH` and
  started directly; `.cmd` shims such as VS Code's `code` still work. Quoted editor paths with
  spaces are now accepted (FC-01).
- A rewritten index cache can no longer give an entry a name such as `..\..\Windows\win.ini`, under
  which a harmless-looking row would preview, edit, save or open another file. Loading rejects
  names that are empty, `.`, `..` or contain `\`, `/` or NUL. Show in folder refuses paths with a
  `"`, which could end Explorer's argument and add switches of its own (FC-17).
- An index entry can no longer be named like `notes.txt:payload`. Windows reads such a name as the
  `payload` data stream of the neighbouring file `notes.txt`, so previewing, editing or saving the
  entry acted on a hidden stream of another file. Loading a cache now rejects names containing
  `:`, and the indexers store them as `?`, like other names that are not a usable path component.
- Loading an index cache now applies the same name checks to each entry's lowercased name, which
  search and the selection use. Before, only the displayed name was checked, so a rewritten
  cache could pair a harmless name with a lowercased one such as `..\..\x`.
- Open, Show in folder, Properties and the external editor now also refuse items named like the
  devices `CONIN$`, `CONOUT$` and `CLOCK$`, or `COM¹`–`COM³` and `LPT¹`–`LPT³`, which Windows
  reads as `COM1`–`COM3` and `LPT1`–`LPT3`, and check components separated by `/` as well as
  `\`. Before, such a path was handed to the shell, which acted on a device or a different item.
- An instance running as administrator no longer trusts state that unelevated programs of the same
  user can change (FC-18):
  - It asks before running the external editor command, which comes from saved settings or the
    environment, and shows the program it resolves to. It asks once per command per session.
  - Cache saves, the staging cleanup and save backups refuse to write when `%LOCALAPPDATA%\H-DesktopSearch`,
    `index` or `backup` is a junction or symbolic link, which could aim them at a protected folder.
- The external editor is no longer looked up in the current folder. An empty or relative `PATH`
  entry (`a;;b`, `.\bin`) made H-DesktopSearch look for the editor in whatever folder it was started
  from, so a program planted there could run instead, and the program it reported could differ
  from the one Windows then started. Such entries are skipped, a relative editor path is refused,
  and the editor is started by the full path it was resolved to.
- When H-DesktopSearch runs as administrator, confirming the external editor now runs exactly the
  program the confirmation showed. Before, the command was looked up again by name after you
  confirmed it, so the program that ran was not bound to the one you had checked, and later
  launches of the same command were never checked again. A confirmed command that now resolves to
  another program is asked about again (FC-18).
- Show in folder starts `explorer.exe` from the Windows folder. It ran a bare `explorer`, which
  Windows looks up in H-DesktopSearch's own folder first, so an `explorer.exe` placed next to a portable
  `H-DesktopSearch.exe` ran instead.
- Fast NTFS indexing no longer runs the whole window as administrator (FC-18). **Run as admin**
  restarted H-DesktopSearch elevated, so opening files, editing, saving, backups, cache writes and the
  external editor all ran with administrator rights on state that unelevated programs can change.
  Now only a small helper runs elevated:
  - it reads master file tables and nothing else;
  - it is reached through a single-instance, local-only pipe and cannot be impersonated through it;
  - the window checks everything it sends like a cache file.
  The safeguards above still apply when H-DesktopSearch itself is started as administrator.
- Another program of the same user can no longer pose as the NTFS helper. The pipe's name can be
  listed and any unelevated program could open it first, and H-DesktopSearch trusted whichever program
  connected: it could feed in a made-up index (fake names offered for open, edit and delete, and
  saved to the cache) and lock the real helper out. H-DesktopSearch now checks that the connected
  process is the helper it started, disconnects anyone else and keeps waiting for the helper.
