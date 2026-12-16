# User guide

H-DesktopSearch indexes every file and folder on your fixed drives and finds them as you type,
like [Everything](https://www.voidtools.com/). Start `H-DesktopSearch.exe`; there are no
user-facing command-line options (H-DesktopSearch passes internal ones to its NTFS helper and to a
second copy started from **File → New instance**). When it is already running in the notification
area, starting the same `H-DesktopSearch.exe` again shows its window; a copy elsewhere on disk
starts on its own.

## On Linux

H-DesktopSearch also runs on Linux (`./H-DesktopSearch`). There are no drive letters: the one volume is the
file system root `/`, shown as `/` in the status bar and in Settings. It is always indexed with a
folder scan, which also enters the file systems mounted below `/` but not `/proc`, `/sys`, `/dev`
and `/run`; symbolic links are listed but not followed. The status bar's hover text counts those
folders and folder links as not entered. A folder mounted a second time (a bind mount) is entered
once. Paths use `/` (`etc/host` is a path term),
and `\` and `:` are ordinary characters of names. The cache is kept in
`$XDG_CACHE_HOME/h-desktop-search/index`, by default `~/.cache/h-desktop-search/index`. Open, Show in folder and
the default external editor use `xdg-open`; set `H_DESKTOP_SEARCH_EDITOR` (or the setting) to use another
editor. Fast NTFS indexing, the quick search bar, the notification area icon and Properties exist
on Windows only and are not shown.

## On macOS

H-DesktopSearch runs on macOS too, much as on Linux: the one volume is `/`, indexed with a folder scan,
and paths use `/`. The scan does not enter `/System/Volumes` (the data volume there already
appears at `/`, as `/Users`, `/Applications` and so on, so it would list every file twice) or
`/dev`. The cache is kept in `~/Library/Caches/H-DesktopSearch/index`. **Open** uses the default
application, **Show in folder** selects the item in the Finder, and the default external editor is
the default text editor (`open -t`) unless `H_DESKTOP_SEARCH_EDITOR` (or the setting) names another.
Folders that macOS privacy protection guards (such as Mail or Messages data) are only indexed when
H-DesktopSearch has Full Disk Access; otherwise they count as items that could not be read. Fast NTFS
indexing, the quick search bar, the notification area icon and Properties are not shown.

## Window

The top of the window is a ribbon with a tab strip — an accent **File** menu tab and **Home**,
**Operations**, **View** and **Options** tabs — with the application icon at the left. Each tab
holds named groups of large buttons, drawn with vector icons; a long label wraps onto two lines
rather than being cut short.

- **Home** — include files, include folders, file-type filters, content search, rescan, date and
  size filters, the result-list switches, saved searches, and Settings.
- **Operations** — open, open the file location, properties, copy path/name, delete, bulk rename,
  select all/none/invert, and CSV export or a printable list.
- **View** — automatic size units, the date format, the window font size, the visible columns,
  showing the preview or content pane, and sorting.
- **Options** — language note, Settings, file types, content-search limits, and **Start as
  administrator** (Windows; restarts H-DesktopSearch elevated, one UAC prompt).

Below the ribbon:

- **Search box** — results update on every keystroke. A gold star at the right end saves the current
  search under a name (**Save search**). Beside it are the matching toggles **Aa** (match case),
  **\\** (match the full path instead of the name) and **.\*** (treat the whole query as a regular
  expression). They apply to content search too.
- **Search for file content** — reads the files of the current results and lists the matching
  lines. See [Content search](#content-search).
- **Filters** — chips for the file kinds and extensions the results keep. Click a chip's **×** to
  remove it, or **＋ type** to add one. Files and folders are both included by default; removing the
  last kind keeps the other one on.
- **Search in** — the search always covers every indexed drive and folder; **Add search path**
  indexes another folder (the same list as Settings' additional folders).
- **Results** — Name, Folder Path, Size and Last Modified by default; **View → Visible columns**
  groups the available columns into **Common** (Name, Folder Path, Size, Attributes, File
  Extension, Owner), **Date and Time** (Last Modified, Last Accessed, Creation Date) and
  **Others** (Type, Tags, MD5 Checksum, Permissions). Every header is clickable: click it to sort,
  click again to reverse; drag one header onto another to rearrange the columns, and **View →
  Visible columns → Reset columns** restores the defaults. The **View** drop-down above the
  results switches between **Standard**, **Detailed** and **Thumbnail** (card grid). Under the
  search boxes, the category tabs filter the results (All, Files, Folders, Pictures, Music, Videos,
  Documents, Archives, Code); **Refine** opens a collapsible left pane with Date, Creation Date,
  Keywords and Filename filters plus **Add a refinement**. The arranged order is remembered
  between sessions. Folder sizes are the total size of everything inside them. Hidden and system
  items are shown dimmed. Rows carry Explorer's own icon for each file type (a PDF looks like a
  PDF, an executable like an executable). `Ctrl+click` adds or removes a row, `Shift+click` selects
  a range, and `Ctrl+A` selects everything.
- **Right pane** (F2) — two tabs. **Preview** shows the selected item: text files with an editor;
  images; folders; PDFs as rendered pages with **Previous/Next** page controls; Word `.docx`
  documents as converted rendered pages; Word/ODF/spreadsheet/presentation documents as extracted
  text; videos as a decoded frame or Explorer thumbnail; and audio files with their title, artist,
  album, stream details, cover art or waveform. Formats with no preview show a card naming the
  file type with a collapsed **Show the first bytes as a hex dump** disclosure underneath.
  **Content** lists the matching files and lines from the content search. Drag its left edge to
  resize it; the pane is clamped so the result list always keeps its place and can never be hidden
  behind it.
- **Status bar** — number of results and their total size, search time, and one indicator per drive:
  `…` waiting, `45%` reading the MFT, `1,234,567` entries found by a folder scan so far,
  `✔` ready, `⟳` refreshing in the background, `✖` failed (hover for details). The hover text
  also says how many items a folder scan could not read, how many linked folders (junctions,
  symbolic links, drives mounted into a folder) it listed without entering, and whether the
  index could not be cached. The contents of a drive mounted into a folder are only indexed when
  it also has a drive letter.

## Content search

Type in **Search for file content** to read the files of the current results, not just their names.
It runs in the background and the **Content** tab shows each matching file with the matching lines,
the matched text highlighted, and a progress line while files are read.

- Searches are literal text by default; turn on **.\*** in the name box to use a regular
  expression, and **Aa** for case-sensitive matching.
- The files read are the current results: narrow the name search first to search fewer files.
- Files larger than the size limit, binary files, cloud placeholders and unreadable files are
  skipped. UTF-8, UTF-16 (with a BOM) and UTF-8 with a BOM are read.
- Limits: up to 25,000 files per search and 5 matching lines per file (change both in
  **Options → Configure content search**), reading files up to 4 MB by default.
- Click a matching file in the Content tab to select it in the results; the **Preview** tab then
  shows it. Press `Esc` in the content box to clear the content search.

## Quick search bar

While the tray/background is running, **double-tap Ctrl** anywhere in Windows to bring the main
H-DesktopSearch window forward. A held Ctrl, a Ctrl combination such as `Ctrl+C`, or another key
pressed between taps does not trigger it.

Press **Alt+Space** anywhere in Windows to open a small search box in the middle of the screen you
are working on. It takes the same search syntax as the main window, and shows the best eight
results: names that match what you typed most closely come first, and programs and shortcuts before
other files. It always searches with the default options (not the **Search** menu's), and
`Shift+Enter` switches the main window to those options too, so it shows the same results. That
lasts until H-DesktopSearch restarts: your own options are still the ones remembered, unless you change
an option yourself in the meantime.

| Key | Action |
| --- | --- |
| `↑` `↓` | Move the selection |
| `Enter` / click | Open with the default application |
| `Ctrl+Enter` | Show in folder |
| `Shift+Enter` | Show all results in the main window |
| `Ctrl+Shift+C` | Copy the full path |
| `Esc`, the hotkey, or clicking elsewhere | Close the bar |

Opening or showing a result in Explorer closes the bar at once. If Windows then fails to open it,
the main window's status bar says why.

The rows on screen can still belong to the previous keystroke while a search runs. `Enter`, a
click, `Ctrl+Enter` and `Ctrl+Shift+C` do nothing until the results for what you typed have
arrived, so they never act on an older result; try again once the footer shows the results. When
the query is invalid, the old rows are cleared and the footer shows the error.

While quick search is on, H-DesktopSearch keeps running in the notification area: closing the window only
hides it, and the indexes stay in memory. Click the icon or start H-DesktopSearch again to bring the
window back, and right-click the icon or use **File → Exit** to quit. The first time you close the
window, H-DesktopSearch says this once and offers to exit instead.
H-DesktopSearch does not start with Windows by itself, so the hotkey works once you have started it.

Change the hotkey or turn all this off in **Settings**. If another program already uses the hotkey,
Settings says so.

## Indexing

On start, each drive's index is loaded from the cache in `%LOCALAPPDATA%\H-DesktopSearch\index`,
so the window is searchable in about a second. A drive is then re-indexed in the background when
its cache is older than the configured age (default 60 minutes); **File → Refresh** or
**Home → Rescan** (F5) forces it. Results stay searchable while re-indexing runs. Additional
folders are not cached: they are walked again on each start.

To skip a folder from the results list, right-click it and choose **Skip folder in index**. The
dialog opens with the folder path pre-filled so it can be edited before pressing **Save**; saving
adds the skipped-folder rule and re-indexes without that folder. The same path can be changed in
Settings under **Files** by selecting a row and using **Edit path** (Save keeps the row's action).
A non-folder path keeps the dialog open with an error instead of saving.

With **Fast NTFS indexing** on (or when H-DesktopSearch runs as administrator), a stale cache and
the idle window are refreshed incrementally through the NTFS USN change journal instead of
rereading the whole drive: about once a minute only files created, renamed/moved, deleted or
changed since the last checkpoint are patched into the index. If the journal is missing, was
recreated or wrapped past the checkpoint, or has too many changes, H-DesktopSearch automatically
falls back to a full MFT rebuild. Folder-scan indexes and additional folders still refresh by
walking when their cache ages out.

| Mode | When | Speed |
| --- | --- | --- |
| **NTFS MFT** | Fast NTFS indexing is on (or H-DesktopSearch runs as administrator), NTFS drive | Reads the master file table directly: seconds per drive |
| **Folder scan** | Otherwise (or if the MFT read fails) | Parallel directory walk: ~20 s for 4 million files on an SSD, longer on hard disks |

Click **⚡ Fast NTFS indexing** in the status bar (or **File → Fast NTFS indexing**) to turn it
on. Windows asks once for administrator rights, for a small helper that only reads the master
file tables and hands the results to H-DesktopSearch. H-DesktopSearch itself keeps running without
administrator rights, so opening files, editing and the external editor never run elevated. The
helper ends when H-DesktopSearch closes. A folder scan cannot see into folders your account cannot open; the MFT read sees
everything on the volume. A heavily fragmented master file table is read in full too; if its
layout cannot be read consistently, H-DesktopSearch uses the folder scan instead of a partial index.

Without Fast NTFS indexing the folder-scan index does not follow changes live: files created or
deleted after the last index appear on the next re-index. With Fast NTFS indexing on, changes are
applied incrementally from the USN change journal about once a minute without rescanning the
machine.

## Search syntax

Terms separated by spaces must all match. Matching is case-insensitive unless **Match case** is on.

| Query | Finds |
| --- | --- |
| `foo bar` | names containing `foo` and `bar` |
| `"foo bar"` | names containing the exact text `foo bar` |
| `!foo` | names not containing `foo` |
| `foo\|bar` | names containing `foo` or `bar` |
| `*.rs`, `a?c` | wildcards, matched against the whole name |
| `src\main`, `c:/users/` | a term with `\` or `/` matches the full path |
| `ext:pdf;docx` | files with these extensions |
| `file:` / `folder:` | only files / only folders; `folder:src` = folders containing `src`, `!folder:src` = everything else |
| `size:>100mb` | file size; also `>=`, `<`, `<=`, `size:1mb..10mb`, `size:empty` |
| `dm:today` | modified today; also `yesterday`, `30min`, `24h`, `7d`, `2w`, `1y` |
| `dm:2026-01-31` | modified that day; also `dm:>2026-01-01`, `dm:<2026-01-01`, `dm:2026-01-01..2026-02-01` |
| `regex:^IMG_\d+\.jpg$` | regular expression on the name |
| `path:foo` | match this term against the full path |

Prefixes combine with everything else: `report ext:pdf dm:7d !draft`. They also apply to a
quoted phrase written right after them: `!"old copy"` excludes names containing `old copy`, and
`folder:"my docs"` finds folders containing `my docs`. Inside the quotes everything is literal
text, so `"!draft"` searches for `!draft`.

## Reading and editing files

Select a file to preview it. Text files show their first 512 KB. Images (PNG, JPEG, GIF, BMP,
ICO, WebP) up to 64 MB and 16,384 pixels per side are shown scaled to fit; animations show their
first frame.

- **✏ Edit** (or F4) turns the preview into an editor for files up to 1 MB that are UTF-8 text;
  open larger files in the external editor (Ctrl+E).
  **Ctrl+S** saves. The file's byte-order mark and Windows (`CRLF`) line endings are kept. A file
  that mixes `CRLF` and `LF` shows a notice while editing: saving uses its more common ending for
  every line.
  A file longer than the preview is first read in full in the background, and editing starts
  when that is done. If it has grown past 1 MB by then, editing is refused. Saving runs in the
  background, so the window stays responsive; while it runs, switching to another result or
  closing waits for it. A file that grew while you were editing it is reported as changed on disk
  without being read, and Overwrite still saves it, however large it has become.
- If the file was changed, replaced or deleted on disk after you started editing, saving stops
  and offers **Overwrite** or **Reload from disk**. The message says which of the three happened
  and what Overwrite does: replace the other changes, write into the file that replaced yours,
  or create a deleted file again.
- Saving writes into the existing file, so its permissions, attributes and hard links are kept.
  A copy of the original is kept in `%LOCALAPPDATA%\H-DesktopSearch\backup` until the write finishes;
  if a save fails and the original cannot be restored, the error names that copy. Copies older
  than 7 days are deleted when H-DesktopSearch starts, so recover one before then.
- Saving fails with "being used by another process" while another program has the file open
  for writing.
- Switching to another result or closing the window with unsaved changes asks whether to save.
- **External editor** (Ctrl+E) opens the file in the editor set in **Settings** (default: the
  `H_DESKTOP_SEARCH_EDITOR`, `VISUAL` or `EDITOR` environment variable, else Notepad). For VS Code use `code`.
  When H-DesktopSearch runs as administrator the editor would too, so the first launch of each editor
  command in a session shows the command and its program and asks before running it. Confirming
  runs exactly the program shown; if the command later resolves to a different program, H-DesktopSearch
  asks again.
- H-DesktopSearch refuses to save its cache or a backup copy when its data folder
  (`%LOCALAPPDATA%\H-DesktopSearch`, `index` or `backup`) is a junction or symbolic link, so those
  writes cannot be redirected to another folder; it does not create a missing folder through one
  either.

## Actions

Right-click a result, use the preview pane buttons, or the keyboard. Actions that change files
(delete, bulk rename) act on the whole selection after one confirmation; the preview always shows
the focused row.

| Key | Action |
| --- | --- |
| `↑` `↓` `PgUp` `PgDn`, `Ctrl+Home` `Ctrl+End` | Move the selection |
| `Ctrl+A` | Select every result |
| `Ctrl+click` / `Shift+click` | Add one row / select a range |
| `Enter` / double-click | Open with the default application |
| `Ctrl+Enter` | Show in folder |
| `Alt+Enter` | Properties |
| `F4` | Edit in the preview pane |
| `Ctrl+S` | Save the file being edited |
| `Ctrl+E` | Open in the external editor |
| `Ctrl+Shift+C` | Copy the full path (one per line for a selection) |
| `Del` | Delete the selected items (asks first) |
| `Ctrl+F` / `Esc` | Focus the search box / clear it |
| `Tab` | From the search box: move to the results. From the results: back to the search box, with the query selected |
| `Ctrl+,` | Open Settings |
| `?` / `Ctrl+/` | Show or hide the keyboard map |
| `F1` | Search syntax and shortcuts |
| `F2` | Toggle the preview pane (not while editing in it) |
| `F5` | Re-index everything |

### Delete and bulk rename

**Delete** (Operations → Delete, the context menu or `Del`) asks once, naming the first items and
their count, then deletes files and folders (folders with everything inside them) on a worker
thread and re-indexes. It cannot be undone. Copy path, Delete and Bulk rename accept at most
200,000 selected rows; larger selections are refused so a stray `Ctrl+A` cannot start hours of
deletion.

**Bulk rename** (Operations → Bulk rename) replaces text in the *file names* of the selected files;
folder parts are never touched. Type the text to find and its replacement (with **Match case**
optional) and the dialog previews every new name. The whole plan is checked first: empty names,
names containing a path separator, two files that would get the same name, and an existing target
all stop the rename before anything changes. Folders can be renamed the same way.

### Export and print

**Operations → Export** writes the current results as CSV (Name, Folder Path, Size, Last Modified)
to a path you choose; **Print list** writes a printable HTML page of the results and opens it in
your browser, where you can print it or save it as PDF. Both run in the background from a snapshot
of the results and stop at 200,000 rows, saying so when the list was longer.

The selection keys, the `Enter` keys, `F4`, `Ctrl+E`, `Ctrl+Shift+C`, `Del` and `Esc` act on the
results while the search box, the content box or the preview text has focus. In the inline editor
and the fields of **Settings** they act on the text instead (`Esc` leaves the field). `Tab` keeps
its usual meaning there and in the preview text, moving to the next control. `Esc` first closes any
open dialog, then clears the content search, then the name search.

Windows rewrites some names when a program opens them: a trailing dot or space is dropped, and
`CON`, `NUL`, `CONIN$`, `COM1`, `COM¹` and similar are devices. H-DesktopSearch previews and edits such
items themselves. It refuses to open them, show them in Explorer, show their properties or pass
them to the external editor, since those would act on a different item.

## Saved searches

**Home → Save search** remembers the current query under a name. **Home → My searches** loads one,
or forgets them all. They are kept between sessions.

## View and Options

- **Automatic unit** — sizes as KB/MB/GB, or exact bytes when off.
- **Date format** — date and time, date only, or relative ("3 d ago").
- **Font size** — scales the whole window (90–150%).
- **Visible columns** — Name, Folder Path, Size, Last Modified, File Extension, Attributes and Type.
  At least Name always stays on.
- **Show or hide** — the Preview and Content panes, F2, and the keyboard map.
- **Options → File types** — keep only the extensions you tick (documents, images, audio, video,
  archives, code) or type your own; the chosen types appear as chips under the search boxes.
- **Options → Configure content search** — the file size limit (1–64 MB) and matching lines per
  file (1–50).
- **Options → Start as administrator** — restarts H-DesktopSearch elevated so NTFS indexing needs
  no helper (`File → New instance` opens a second copy that leaves the hotkey and tray icon to the
  first).

## Settings

**File → Settings…** (or **Ctrl+,**)

- **Appearance** — pick a theme. The palette covers the ribbon, search boxes, results table,
  preview pane, dialogs and status bar.
- **Additional folders** - one folder per line. These roots are indexed on their own, which is how
  to index a removable or network folder, or a folder on a drive you excluded. Press **Add folders
  to index**; the change applies immediately. Folders on a drive that is already indexed as a
  whole are refused (their files would be listed twice), as are paths that are not readable
  folders.
- **Excluded folders** - one folder per line. A folder and everything under it are left out of the
  index. Press **Apply exclusions** to save; the change re-indexes and reflects immediately. You
  can also right-click a folder result and choose **Skip folder in index**. While any folder
  is excluded, Fast NTFS indexing is disabled and drives are indexed with the folder scan so the
  exclusions are always honored.
- **External editor** — command line used by Ctrl+E; the file path is appended. The program must
  be an `.exe`, `.com`, `.bat` or `.cmd` on `PATH` or a full path (quote paths with spaces, e.g.
  `"C:\Program Files\Editor\editor.exe" -n`). It runs directly, not through a shell. It is never
  looked up in the current folder: relative paths are refused, and empty or relative `PATH`
  entries are skipped.
- **Drives** — untick a drive to stop indexing and searching it.
- **Re-index on startup when older than** — cache age in minutes, up to 10,080 (one week); 0
  re-indexes on every start.
- **Delete cached indexes** — removes the cache files; drives are rebuilt on the next re-index.
- **Quick search** — the hotkey and the notification area icon. Write the hotkey as modifiers and a
  key, like `Alt+Space` or `Ctrl+Shift+K`; the key is a letter, digit, `F1`–`F24`, `Space`, `Tab`,
  `Enter`, `Insert`, `Delete`, `Home`, `End`, `PageUp`, `PageDown` or `` ` ``. Only function keys
  work without Ctrl, Alt or Win; Shift alone does not count, since the hotkey would take capital
  letters away from every other program. A new hotkey takes effect when you click **Confirm**;
  if what you typed is not a hotkey, Confirm keeps the one already in effect. **Cancel**,
  Esc or the window close button discards every unsaved Settings edit. Turned off, closing the
  main window exits H-DesktopSearch.

Settings, the window size, sort order, search options, filters, columns, date format, saved
searches, content-search limits and theme are remembered between sessions.
