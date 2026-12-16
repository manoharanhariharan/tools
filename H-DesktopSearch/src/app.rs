//! The desktop UI.

use crate::actions;
use crate::content::{ContentFile, ContentOptions, ContentSearcher, FILE_LIMIT};
use crate::dialogs::{
    self, ContentSettingsDialog, DeleteDialog, FileTypesDialog, Outcome, RenameDialog, TextDialog,
};
use crate::export;
use crate::extras::{ExtraCache, ExtraInfo};
use crate::hotkey::{self, Background, BarSignals, DEFAULT_HOTKEY, Hotkey};
use crate::icons::{self, Icon};
use crate::index::{ATTR_HIDDEN, ATTR_SYSTEM, Index, SortKey, Source, data_dir};
use crate::indexer::{Drive, IndexEvent, Indexer, Phase, fixed_drives};
use crate::mft_helper::MftHelper;
use crate::preview::{Content, ImagePreview, Preview, PreviewLoader, SaveError};
use crate::quick_bar::{self, QuickBar};
use crate::rename::{self, RenamePlan};
use crate::ribbon::{self, Tab};
use crate::search::{Hit, SearchOptions, Searcher, Sort, find_row};
use crate::shell_icons::ShellIcons;
use crate::theme::{self, ThemeMode};
use crate::util::{
    TICKS_PER_SEC, format_filetime, format_size, fs_path, group_digits, local_offset, now_filetime,
    volume_name, win32_alias,
};
use eframe::egui::{self, Align, Color32, Key, Layout, Modifiers, RichText, Stroke};
use egui_extras::{Column, TableBuilder};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const KEY_EDITOR: &str = "editor";
const KEY_EXCLUDED: &str = "excluded_drives";
const KEY_MAX_AGE: &str = "reindex_after_minutes";
const KEY_PREVIEW: &str = "show_preview";
const KEY_OPTIONS: &str = "search_options";
const KEY_SORT: &str = "sort";
const KEY_QUICK_SEARCH: &str = "quick_search";
const KEY_HOTKEY: &str = "quick_search_hotkey";
const KEY_CLOSE_NOTICE_SHOWN: &str = "close_notice_shown";
const KEY_THEME: &str = "theme";
const KEY_EXCLUDED_FOLDERS: &str = "excluded_folders";
const KEY_EXTRA_FOLDERS: &str = "extra_folders";
const KEY_CONTENT_MAX_MB: &str = "content_max_mb";
const KEY_CONTENT_MATCHES: &str = "content_matches";
const KEY_COLUMNS: &str = "columns";
const KEY_COLUMN_ORDER: &str = "column_order";
const KEY_TYPES: &str = "file_types";
const KEY_KINDS: &str = "included_kinds";
const KEY_RIBBON_TAB: &str = "ribbon_tab";
const KEY_RIGHT_TAB: &str = "right_tab";
const KEY_AUTO_UNIT: &str = "automatic_unit";
const KEY_TIME_FORMAT: &str = "time_format";
const KEY_SAVED_SEARCHES: &str = "saved_searches";
const KEY_SETTINGS_PAGE: &str = "settings_page";
const KEY_FOLDER_RULES: &str = "folder_rules";
const KEY_BROWSER_FLAGS: &str = "browser_flags";
const KEY_SCHEDULE_DAYS: &str = "schedule_days";
const KEY_DAILY_TIME: &str = "daily_index_time";
const KEY_CLOUD_MAX_MB: &str = "cloud_max_mb";
const KEY_ADVANCED_FLAGS: &str = "advanced_flags";
const KEY_CATEGORIES: &str = "categories_to_display";
const KEY_VIEW_MODE: &str = "view_mode";
const KEY_RECENT_SEARCHES: &str = "recent_searches";
const KEY_REFINE: &str = "show_refine";

/// Environment variable naming a PNG for one rendered frame (a developer aid for UI checks).
const SCREENSHOT_VAR: &str = "HDS_SCREENSHOT";
/// The frame the first screenshot is taken on, after the panels have settled.
const SCREENSHOT_FRAME: u32 = 4;
/// How often the screenshot is refreshed while [`SCREENSHOT_VAR`] is set: every 20 frames, which
/// is about five seconds.
const SCREENSHOT_EVERY: u32 = 20;
/// How long the content box waits after the last keystroke before reading files.
const CONTENT_DEBOUNCE: Duration = Duration::from_millis(300);
/// The most rows Copy path, Delete and Bulk rename accept at once; beyond this the selection is
/// almost certainly accidental, and building one path per row would cost more memory than the app
/// should spend on a click.
const ACTION_LIMIT: usize = 200_000;
/// Upper end of the "re-index when older than" setting: one week.
const MAX_AGE_LIMIT_MINUTES: u64 = 10_080;
/// How long a status message stays in the status bar.
const STATUS_DURATION: Duration = Duration::from_secs(6);
/// How often a running app checks the NTFS USN journal for incremental index updates.
const INCREMENTAL_REFRESH_INTERVAL: Duration = Duration::from_secs(60);
/// Width below which the header's right-hand buttons use short labels: the theme picker, the
/// keyboard map and Settings must always fit inside a narrow window.
const COMPACT_HEADER_WIDTH: f32 = 860.0;
/// Height of the header's top row (mark, File menu, tabs, right-hand buttons). Allocating it
/// explicitly keeps the header panel from measuring itself against the whole window.
#[cfg(test)]
const HEADER_ROW_HEIGHT: f32 = 30.0;
/// The text fields the result keys (arrows, Enter, F4 …) keep working in: the search box and the
/// read-only preview text. Any other focused text field gets those keys itself.
const SEARCH_BOX_ID: &str = "search_box";
const CONTENT_BOX_ID: &str = "content_box";
const PREVIEW_TEXT_ID: &str = "preview_text";
const DOCUMENT_TEXT_ID: &str = "document_text";

enum Pending {
    /// The item to select, by lower-case name and full path: rows move when the index updates.
    Select {
        lower_name: String,
        path: String,
    },
    Close,
}

/// A save running on a worker thread.
struct Saving {
    done: std::sync::mpsc::Receiver<crate::preview::SaveDone>,
    /// What to do once it succeeds.
    then: Option<Pending>,
}

/// An elevated launch of the external editor waiting for the user's confirmation.
struct EditorConfirm {
    /// The editor command line; its arguments are passed to the program.
    command: String,
    file: PathBuf,
    /// The program the editor command resolved to, which is what runs once confirmed.
    program: Result<PathBuf, String>,
}

/// What closing the window comes to, once no edits stand in the way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CloseStep {
    Exit,
    Hide,
    /// Say once that H-DesktopSearch keeps running, before hiding for the first time.
    NoticeThenHide,
}

/// The notice only makes sense on a window the user can see and has just closed; anything else
/// (an outside close of a hidden window) must not use it up unseen.
/// Whether this process was started as an extra instance (`--new-instance`, or the elevated
/// restart) and must not take over the first instance's hotkey and tray icon.
fn standalone() -> bool {
    std::env::args_os().any(|arg| arg == "--new-instance" || arg == "--elevated-restart")
}

fn close_step(
    has_background: bool,
    quitting: bool,
    notice_shown: bool,
    window_visible: bool,
) -> CloseStep {
    if !has_background || quitting {
        CloseStep::Exit
    } else if notice_shown || !window_visible {
        CloseStep::Hide
    } else {
        CloseStep::NoticeThenHide
    }
}

/// Where Tab takes the keyboard focus in the main window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TabMove {
    /// From the search box to the results.
    ToResults,
    /// From the results back to the search box, with its text selected.
    ToSearchBox,
}

/// Takes a plain Tab for switching between the search box and the results, in place of egui's own
/// focus traversal. Any other focused text field (the preview text, the inline editor) keeps it.
fn take_tab(ctx: &egui::Context) -> Option<TabMove> {
    let search_box = egui::Id::unique(SEARCH_BOX_ID);
    let tab_move = if ctx.memory(|m| m.has_focus(search_box)) {
        TabMove::ToResults
    } else if ctx.text_edit_focused() {
        return None;
    } else {
        TabMove::ToSearchBox
    };
    if !ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
        return None;
    }
    ctx.memory_mut(|m| {
        // egui read the Tab when the pass began and would hand the focus to the next widget.
        m.move_focus(egui::FocusDirection::None);
        match tab_move {
            TabMove::ToResults => m.surrender_focus(search_box),
            TabMove::ToSearchBox => m.request_focus(search_box),
        }
    });
    Some(tab_move)
}

/// Selects all of `text` in the text field `id`, so typing replaces it.
fn select_all_text(ctx: &egui::Context, id: egui::Id, text: &str) {
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let all = egui::text::CCursorRange::two(
        egui::text::CCursor::new(0),
        egui::text::CCursor::new(text.chars().count()),
    );
    state.cursor.set_char_range(Some(all));
    state.store(ctx, id);
}

/// What becomes of the text in the settings' hotkey field.
#[cfg(test)]
#[derive(Clone, PartialEq, Eq, Debug)]
enum HotkeyEdit {
    /// The user is still typing.
    Wait,
    /// The hotkey in effect stays as it is: the field shows it again, nothing is registered.
    Keep,
    /// Register this hotkey.
    Apply(Hotkey),
    /// The text is no hotkey, for this reason.
    Invalid(String),
}

/// The field is settled when it loses the focus, or when Settings closes: that takes the field
/// away without it ever losing the focus, and a hotkey typed there would stay on display without
/// being registered. Text that is no hotkey then gives way to the hotkey in effect, as nothing is
/// left to say what is wrong with it.
///
/// Registering again the hotkey that is already registered would lose a press made meanwhile, so
/// an unchanged hotkey that works is kept. One that does not work is registered again when the
/// user leaves the field with it, in case whatever held it has let go, but not on every close.
#[cfg(test)]
fn hotkey_edit(
    text: &str,
    in_effect: Hotkey,
    works: bool,
    lost_focus: bool,
    settings_closed: bool,
) -> HotkeyEdit {
    if !lost_focus && !settings_closed {
        return HotkeyEdit::Wait;
    }
    match Hotkey::parse(text) {
        Ok(hotkey) if hotkey == in_effect && (works || !lost_focus) => HotkeyEdit::Keep,
        Ok(hotkey) => HotkeyEdit::Apply(hotkey),
        Err(_) if settings_closed => HotkeyEdit::Keep,
        Err(e) => HotkeyEdit::Invalid(e),
    }
}

/// The hotkey applied by Settings **Confirm**: valid field text wins; unfinished or invalid
/// text falls back to the hotkey already in effect.
fn hotkey_on_confirm(text: &str, in_effect: Hotkey) -> Hotkey {
    Hotkey::parse(text).unwrap_or(in_effect)
}

/// The search options to remember. `Shift+Enter` in the bar switches the main window to the
/// default options, to show the bar's results; that lasts for the session, and the user's own
/// options are still the ones saved, unless the user changes an option in the meantime.
fn options_to_save(options: SearchOptions, before_bar: Option<SearchOptions>) -> SearchOptions {
    match before_bar {
        Some(own) if options == SearchOptions::default() => own,
        _ => options,
    }
}

/// One excluded folder per line, in the text area of Settings.
fn split_paths(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect()
}

fn join_paths(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| p.to_string_lossy())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The smallest width the results pane keeps when the preview pane is open.
const RESULTS_MIN_WIDTH: f32 = 300.0;
/// The widest the results pane needs before the preview starts growing instead.
const RESULTS_COMFY_WIDTH: f32 = 440.0;

/// The width range of the right pane: `(min, max, default)`, outer sizes.
///
/// The results table is never allowed to be squeezed out of sight. On a narrow window the right
/// pane takes what is left once the results have [`RESULTS_MIN_WIDTH`]; on a wide one it starts
/// at its preferred 440 px and may be dragged out until the results keep
/// [`RESULTS_COMFY_WIDTH`]. A size remembered from a wider window is clamped into this range, so
/// shrinking the window cannot hide the results either.
fn right_pane_range(total_width: f32) -> (f32, f32, f32) {
    let keep_for_results = (total_width * 0.42).clamp(RESULTS_MIN_WIDTH, RESULTS_COMFY_WIDTH);
    let max = (total_width - keep_for_results).max(200.0);
    let min = 220.0_f32.min(max);
    let default = 440.0_f32.clamp(min, max);
    (min, max, default)
}

/// Whether the header is too narrow for the full button labels; it then shortens the keyboard
/// map button so the right-hand controls never reach past the window edge.
fn header_compact(available: f32) -> bool {
    available < COMPACT_HEADER_WIDTH
}

/// Trims and de-duplicates a folder list, normalizing separators on Windows so the same folder
/// written with `/` or `\` is kept once, and dropping trailing separators so paths join cleanly.
fn normalize_folder_list(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for path in paths {
        let mut s = path.to_string_lossy().trim().to_string();
        if s.is_empty() {
            continue;
        }
        #[cfg(windows)]
        {
            s = s.replace('/', "\\");
            // Keep drive roots (`D:\`) intact; trim separators from deeper paths so that
            // `D:\Projects\` and `D:\Projects` are one entry.
            if s.len() > 3 {
                s = s.trim_end_matches('\\').to_string();
            }
        }
        #[cfg(not(windows))]
        {
            if s.len() > 1 {
                s = s.trim_end_matches('/').to_string();
            }
        }
        let path = PathBuf::from(s);
        let dup = out.iter().any(|e| {
            #[cfg(windows)]
            {
                e.to_string_lossy()
                    .eq_ignore_ascii_case(&path.to_string_lossy())
            }
            #[cfg(not(windows))]
            {
                e.to_string_lossy() == path.to_string_lossy()
            }
        });
        if !dup {
            out.push(path);
        }
    }
    out
}

/// Synthetic volume letter for an additional folder. It comes from the Unicode private-use area,
/// so it never collides with a real drive letter (and there is room for far more than 26 folders).
fn extra_letter(index: usize) -> char {
    char::from_u32(0xE000 + index as u32).unwrap_or('\u{E000}')
}

/// Turns the additional folders into drive-shaped units for the indexer.
fn extra_drives(folders: &[PathBuf]) -> Vec<Drive> {
    folders
        .iter()
        .enumerate()
        .map(|(i, folder)| Drive {
            letter: extra_letter(i),
            filesystem: String::new(),
            label: String::new(),
            root: Some(folder.clone()),
        })
        .collect()
}

#[derive(Clone, Copy)]
enum RowAction {
    Open,
    Reveal,
    Properties,
    EditInline,
    EditExternal,
    CopyPath,
    CopyName,
    Delete,
    Rename,
    ExcludeFolder,
}

/// A column the result table can show.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ColumnKind {
    Name,
    Folder,
    Size,
    Attributes,
    Extension,
    Owner,
    Modified,
    Accessed,
    Created,
    Kind,
    Tags,
    Checksum,
    Permissions,
}

impl ColumnKind {
    const ALL: [ColumnKind; 13] = [
        ColumnKind::Name,
        ColumnKind::Folder,
        ColumnKind::Size,
        ColumnKind::Attributes,
        ColumnKind::Extension,
        ColumnKind::Owner,
        ColumnKind::Modified,
        ColumnKind::Accessed,
        ColumnKind::Created,
        ColumnKind::Kind,
        ColumnKind::Tags,
        ColumnKind::Checksum,
        ColumnKind::Permissions,
    ];

    /// The columns of the Visible columns menu, grouped like the reference menu.
    const GROUPS: [(&'static str, &'static [ColumnKind]); 3] = [
        (
            "Common",
            &[
                ColumnKind::Name,
                ColumnKind::Folder,
                ColumnKind::Size,
                ColumnKind::Attributes,
                ColumnKind::Extension,
                ColumnKind::Owner,
            ],
        ),
        (
            "Date and Time",
            &[
                ColumnKind::Modified,
                ColumnKind::Accessed,
                ColumnKind::Created,
            ],
        ),
        (
            "Others",
            &[
                ColumnKind::Kind,
                ColumnKind::Tags,
                ColumnKind::Checksum,
                ColumnKind::Permissions,
            ],
        ),
    ];

    fn label(self) -> &'static str {
        match self {
            ColumnKind::Name => "Name",
            ColumnKind::Folder => "Folder Path",
            ColumnKind::Size => "Size",
            ColumnKind::Attributes => "Attributes",
            ColumnKind::Extension => "File Extension",
            ColumnKind::Owner => "Owner",
            ColumnKind::Modified => "Last Modified",
            ColumnKind::Accessed => "Last Accessed",
            ColumnKind::Created => "Creation Date",
            ColumnKind::Kind => "Type",
            ColumnKind::Tags => "Tags",
            ColumnKind::Checksum => "MD5 Checksum",
            ColumnKind::Permissions => "Permissions",
        }
    }

    /// The key this column sorts by.
    fn sort_key(self) -> SortKey {
        match self {
            ColumnKind::Name => SortKey::Name,
            ColumnKind::Folder => SortKey::Path,
            ColumnKind::Size => SortKey::Size,
            ColumnKind::Attributes => SortKey::Attributes,
            ColumnKind::Extension => SortKey::Extension,
            ColumnKind::Owner => SortKey::Owner,
            ColumnKind::Modified => SortKey::Modified,
            ColumnKind::Accessed => SortKey::Accessed,
            ColumnKind::Created => SortKey::Created,
            ColumnKind::Kind => SortKey::Kind,
            ColumnKind::Tags => SortKey::Tags,
            ColumnKind::Checksum => SortKey::Checksum,
            ColumnKind::Permissions => SortKey::Permissions,
        }
    }

    fn bit(self) -> u16 {
        match self {
            ColumnKind::Name => 1 << 0,
            ColumnKind::Folder => 1 << 1,
            ColumnKind::Size => 1 << 2,
            ColumnKind::Attributes => 1 << 3,
            ColumnKind::Extension => 1 << 4,
            ColumnKind::Owner => 1 << 5,
            ColumnKind::Modified => 1 << 6,
            ColumnKind::Accessed => 1 << 7,
            ColumnKind::Created => 1 << 8,
            ColumnKind::Kind => 1 << 9,
            ColumnKind::Tags => 1 << 10,
            ColumnKind::Checksum => 1 << 11,
            ColumnKind::Permissions => 1 << 12,
        }
    }

    fn width(self) -> (f32, f32) {
        match self {
            // The preferred width of the flexible path column is only its starting point; the
            // table gives it the space the other columns leave.
            ColumnKind::Name => (280.0, 120.0),
            ColumnKind::Folder => (300.0, 140.0),
            ColumnKind::Size => (85.0, 60.0),
            ColumnKind::Attributes => (95.0, 60.0),
            ColumnKind::Extension => (90.0, 60.0),
            ColumnKind::Owner => (140.0, 80.0),
            ColumnKind::Modified => (135.0, 80.0),
            ColumnKind::Accessed => (135.0, 80.0),
            ColumnKind::Created => (135.0, 80.0),
            ColumnKind::Kind => (110.0, 60.0),
            ColumnKind::Tags => (100.0, 60.0),
            ColumnKind::Checksum => (160.0, 100.0),
            ColumnKind::Permissions => (100.0, 70.0),
        }
    }

    /// The letter that stores this column in the settings string.
    fn key_char(self) -> char {
        match self {
            ColumnKind::Name => 'n',
            ColumnKind::Folder => 'p',
            ColumnKind::Size => 's',
            ColumnKind::Attributes => 'a',
            ColumnKind::Extension => 'e',
            ColumnKind::Owner => 'o',
            ColumnKind::Modified => 'm',
            ColumnKind::Accessed => 'l',
            ColumnKind::Created => 'c',
            ColumnKind::Kind => 't',
            ColumnKind::Tags => 'g',
            ColumnKind::Checksum => 'h',
            ColumnKind::Permissions => 'r',
        }
    }

    /// The column a stored letter names.
    fn from_key_char(c: char) -> Option<ColumnKind> {
        ColumnKind::ALL
            .into_iter()
            .find(|kind| kind.key_char() == c)
    }
}

/// The visible columns as a bit set, remembered between sessions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Columns(u16);

impl Default for Columns {
    fn default() -> Self {
        Columns(
            ColumnKind::Name.bit()
                | ColumnKind::Folder.bit()
                | ColumnKind::Size.bit()
                | ColumnKind::Modified.bit(),
        )
    }
}

impl Columns {
    fn shows(self, kind: ColumnKind) -> bool {
        self.0 & kind.bit() != 0
    }

    fn set(&mut self, kind: ColumnKind, on: bool) {
        if on {
            self.0 |= kind.bit();
        } else {
            self.0 &= !kind.bit();
        }
    }

    fn encode(self) -> String {
        ColumnKind::ALL
            .into_iter()
            .filter(|kind| self.shows(*kind))
            .map(ColumnKind::key_char)
            .collect()
    }

    fn decode(text: &str) -> Self {
        let mut columns = Columns(0);
        for c in text.chars() {
            if let Some(kind) = ColumnKind::from_key_char(c) {
                columns.set(kind, true);
            }
        }
        if columns.0 == 0 {
            return Columns::default();
        }
        columns
    }
}

/// How dates are written in the results.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum TimeFormat {
    #[default]
    DateTime,
    DateOnly,
    Relative,
}

impl TimeFormat {
    const ALL: [TimeFormat; 3] = [
        TimeFormat::DateTime,
        TimeFormat::DateOnly,
        TimeFormat::Relative,
    ];

    fn label(self) -> &'static str {
        match self {
            TimeFormat::DateTime => "Date and time",
            TimeFormat::DateOnly => "Date only",
            TimeFormat::Relative => "Relative",
        }
    }

    fn key(self) -> &'static str {
        match self {
            TimeFormat::DateTime => "datetime",
            TimeFormat::DateOnly => "date",
            TimeFormat::Relative => "relative",
        }
    }

    fn from_key(key: &str) -> TimeFormat {
        TimeFormat::ALL
            .into_iter()
            .find(|format| format.key() == key)
            .unwrap_or_default()
    }
}

/// Which tab the right pane shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum RightTab {
    #[default]
    Preview,
    Content,
}

impl RightTab {
    fn key(self) -> &'static str {
        match self {
            RightTab::Preview => "preview",
            RightTab::Content => "content",
        }
    }

    fn from_key(key: &str) -> RightTab {
        if key == "content" {
            RightTab::Content
        } else {
            RightTab::Preview
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum SettingsPage {
    #[default]
    Files,
    Browsers,
    Indexing,
    Advanced,
    Appearance,
    Search,
}

impl SettingsPage {
    const ALL: [SettingsPage; 6] = [
        SettingsPage::Files,
        SettingsPage::Browsers,
        SettingsPage::Indexing,
        SettingsPage::Advanced,
        SettingsPage::Appearance,
        SettingsPage::Search,
    ];

    fn label(self) -> &'static str {
        match self {
            SettingsPage::Files => "Files",
            SettingsPage::Browsers => "Browsers",
            SettingsPage::Indexing => "Indexing & Performance",
            SettingsPage::Advanced => "Advanced",
            SettingsPage::Appearance => "Appearance",
            SettingsPage::Search => "Search & hotkey",
        }
    }

    fn key(self) -> &'static str {
        match self {
            SettingsPage::Files => "files",
            SettingsPage::Browsers => "browsers",
            SettingsPage::Indexing => "indexing",
            SettingsPage::Advanced => "advanced",
            SettingsPage::Appearance => "appearance",
            SettingsPage::Search => "search",
        }
    }

    fn from_key(key: &str) -> SettingsPage {
        Self::ALL
            .into_iter()
            .find(|page| page.key() == key)
            .unwrap_or_default()
    }
}

/// What indexing does with a folder rule's path.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum FolderAction {
    #[default]
    Include,
    Skip,
}

impl FolderAction {
    fn label(self) -> &'static str {
        match self {
            FolderAction::Include => "Folders and subfolders",
            FolderAction::Skip => "Skip all",
        }
    }
}

/// One row in the Files page's folder table.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FolderRule {
    path: PathBuf,
    action: FolderAction,
    priority: bool,
}

/// The folder-path dialog: editing an existing rule (`index` is `Some`) or saving the
/// right-click "Skip folder in index" action (`index` is `None`, `action` is `Skip`).
struct FolderPathEdit {
    dialog: TextDialog,
    index: Option<usize>,
    action: FolderAction,
}

/// The editable fields shown in the Options window, captured when it opens so **Cancel**
/// (and closing the window) can restore them and discard uncommitted changes.
#[derive(Clone)]
struct SettingsSnapshot {
    theme: ThemeMode,
    editor: String,
    folder_rules: Vec<FolderRule>,
    selected_folder_rule: Option<usize>,
    browser_flags: u8,
    schedule_days: u64,
    max_age_minutes: u64,
    daily_index_time: String,
    cloud_max_mb: u64,
    advanced_flags: u8,
    categories_to_display: u8,
    quick_search: bool,
    hotkey: Hotkey,
    hotkey_text: String,
    hotkey_text_error: Option<String>,
    hotkey_error: Option<String>,
    content_options: ContentOptions,
    type_filters: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsAction {
    Confirm,
    Cancel,
}

/// Applies an edited folder path to the rule table. Editing an existing row rejects a path
/// already used by another row; a skip action from the result list merges into an existing row
/// for the same path instead of adding a duplicate.
fn apply_folder_path_edit(
    rules: &mut Vec<FolderRule>,
    index: Option<usize>,
    action: FolderAction,
    path: PathBuf,
) -> Result<usize, String> {
    if !path.is_dir() {
        return Err(format!("Not a folder: {}", path.display()));
    }
    match index {
        Some(i) => {
            if i >= rules.len() {
                return Err("That folder row is no longer in the list.".into());
            }
            if rules
                .iter()
                .enumerate()
                .any(|(j, rule)| j != i && rule.path == path)
            {
                return Err("That folder is already in the list.".into());
            }
            rules[i].path = path;
            rules[i].action = action;
            Ok(i)
        }
        None => {
            if let Some(j) = rules.iter().position(|rule| rule.path == path) {
                rules[j].action = action;
                Ok(j)
            } else {
                rules.push(FolderRule {
                    path,
                    action,
                    priority: false,
                });
                Ok(rules.len() - 1)
            }
        }
    }
}

/// How the results are drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum ViewMode {
    #[default]
    Standard,
    Detailed,
    Thumbnail,
}

impl ViewMode {
    const ALL: [ViewMode; 3] = [ViewMode::Standard, ViewMode::Detailed, ViewMode::Thumbnail];

    fn label(self) -> &'static str {
        match self {
            ViewMode::Standard => "Standard",
            ViewMode::Detailed => "Detailed",
            ViewMode::Thumbnail => "Thumbnail",
        }
    }

    fn key(self) -> &'static str {
        match self {
            ViewMode::Standard => "standard",
            ViewMode::Detailed => "detailed",
            ViewMode::Thumbnail => "thumbnail",
        }
    }

    fn from_key(key: &str) -> ViewMode {
        Self::ALL
            .into_iter()
            .find(|mode| mode.key() == key)
            .unwrap_or_default()
    }
}

/// The category tabs under the search boxes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CategoryTab {
    All,
    Files,
    Folders,
    Pictures,
    Music,
    Videos,
    Documents,
    Archives,
    Code,
}

impl CategoryTab {
    const ALL: [CategoryTab; 9] = [
        CategoryTab::All,
        CategoryTab::Files,
        CategoryTab::Folders,
        CategoryTab::Pictures,
        CategoryTab::Music,
        CategoryTab::Videos,
        CategoryTab::Documents,
        CategoryTab::Archives,
        CategoryTab::Code,
    ];

    fn label(self) -> &'static str {
        match self {
            CategoryTab::All => "All",
            CategoryTab::Files => "Files",
            CategoryTab::Folders => "Folders",
            CategoryTab::Pictures => "Pictures",
            CategoryTab::Music => "Music",
            CategoryTab::Videos => "Videos",
            CategoryTab::Documents => "Documents",
            CategoryTab::Archives => "Archives",
            CategoryTab::Code => "Code",
        }
    }

    fn icon(self) -> Icon {
        match self {
            CategoryTab::All => Icon::Panel,
            CategoryTab::Files => Icon::Document,
            CategoryTab::Folders => Icon::Folder,
            CategoryTab::Pictures => Icon::Image,
            CategoryTab::Music => Icon::Audio,
            CategoryTab::Videos => Icon::Video,
            CategoryTab::Documents => Icon::Text,
            CategoryTab::Archives => Icon::Archive,
            CategoryTab::Code => Icon::Code,
        }
    }

    /// The bit for the categories-to-display setting; `All` is always shown.
    fn display_bit(self) -> u8 {
        match self {
            CategoryTab::All => 0,
            CategoryTab::Files => 1 << 0,
            CategoryTab::Folders => 1 << 1,
            CategoryTab::Pictures => 1 << 2,
            CategoryTab::Music => 1 << 3,
            CategoryTab::Videos => 1 << 4,
            CategoryTab::Documents => 1 << 5,
            CategoryTab::Archives => 1 << 6,
            CategoryTab::Code => 1 << 7,
        }
    }

    /// The query fragment this tab filters by, if any.
    fn filter_term(self) -> Option<&'static str> {
        match self {
            CategoryTab::All => None,
            CategoryTab::Files => Some("file:"),
            CategoryTab::Folders => Some("folder:"),
            CategoryTab::Pictures => Some("ext:png;jpg;jpeg;gif;bmp;webp;ico;svg;tif;tiff;heic"),
            CategoryTab::Music => Some("ext:mp3;wav;flac;aac;ogg;wma;m4a;opus;mid;midi"),
            CategoryTab::Videos => Some("ext:mp4;mkv;avi;mov;wmv;webm;flv;mpg;mpeg;m4v"),
            CategoryTab::Documents => {
                Some("ext:pdf;doc;docx;odt;rtf;txt;md;xls;xlsx;ods;csv;ppt;pptx;odp")
            }
            CategoryTab::Archives => Some("ext:zip;7z;rar;tar;gz;bz2;xz;iso;cab"),
            CategoryTab::Code => Some(
                "ext:rs;c;h;cpp;hpp;cs;java;js;ts;tsx;jsx;py;go;rb;php;swift;kt;kts;html;css;scss;json;xml;yml;yaml;toml;sql;sh;bat;cmd;ps1;lua;pl",
            ),
        }
    }
}

/// The refinements shown in the left Refine pane.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RefineKind {
    Date,
    CreationDate,
    Keywords,
    Filename,
}

impl RefineKind {
    const ALL: [RefineKind; 4] = [
        RefineKind::Date,
        RefineKind::CreationDate,
        RefineKind::Keywords,
        RefineKind::Filename,
    ];

    fn label(self) -> &'static str {
        match self {
            RefineKind::Date => "Date",
            RefineKind::CreationDate => "Creation Date",
            RefineKind::Keywords => "Keywords",
            RefineKind::Filename => "Filename",
        }
    }

    fn is_date(self) -> bool {
        matches!(self, RefineKind::Date | RefineKind::CreationDate)
    }
}

/// One refinement row: a date choice or a free-text filter.
#[derive(Clone, Debug)]
struct Refinement {
    kind: RefineKind,
    /// Index into [`REFINE_DATES`] for date fields.
    date: usize,
    text: String,
}

const REFINE_DATES: [&str; 5] = [
    "Any time",
    "Today",
    "Last 7 days",
    "Last 30 days",
    "This year",
];

impl Refinement {
    fn term(&self) -> Option<String> {
        if self.kind.is_date() {
            match self.date {
                1 => Some("dm:today".into()),
                2 => Some("dm:7d".into()),
                3 => Some("dm:30d".into()),
                4 => Some("dm:1y".into()),
                _ => None,
            }
        } else {
            let text = self.text.trim();
            if text.is_empty() {
                None
            } else {
                let quoted = if text.contains(' ') {
                    format!("\"{}\"", text.replace('"', ""))
                } else {
                    text.to_string()
                };
                Some(quoted)
            }
        }
    }
}

/// Work that finished on a worker thread and has a message for the status bar.
enum Maintenance {
    Deleted(usize),
    Renamed(usize),
    Exported {
        path: PathBuf,
        rows: usize,
        truncated: bool,
    },
    Failed(String),
}

/// State of the content search shown in the right pane.
struct ContentState {
    searcher: ContentSearcher,
    /// The text the shown files were found with.
    query: String,
    files: Vec<ContentFile>,
    scanned: usize,
    total: usize,
    matched_files: usize,
    matched_lines: usize,
    running: bool,
    error: Option<String>,
    elapsed: Option<Duration>,
    started: Option<Instant>,
}

impl ContentState {
    fn new(ctx: &egui::Context) -> Self {
        let repaint = ctx.clone();
        Self {
            searcher: ContentSearcher::new(move || repaint.request_repaint()),
            query: String::new(),
            files: Vec::new(),
            scanned: 0,
            total: 0,
            matched_files: 0,
            matched_lines: 0,
            running: false,
            error: None,
            elapsed: None,
            started: None,
        }
    }

    /// Drops the shown results; the running search stops too.
    fn clear(&mut self) {
        self.searcher.cancel();
        self.query.clear();
        self.files.clear();
        self.scanned = 0;
        self.total = 0;
        self.matched_files = 0;
        self.matched_lines = 0;
        self.running = false;
        self.error = None;
        self.elapsed = None;
        self.started = None;
    }

    fn files_truncated(&self) -> bool {
        self.total >= FILE_LIMIT
    }
}

pub struct HDesktopSearchApp {
    indexer: Indexer,
    /// Next time the idle app asks NTFS journals for incremental updates.
    next_incremental_refresh: Instant,
    searcher: Searcher,
    drives: Vec<Drive>,
    /// Latest snapshot of all indexed volumes.
    index: Index,

    query: String,
    options: SearchOptions,
    /// The user's own options while the default ones of a query from the bar stand in for them.
    options_before_bar: Option<SearchOptions>,
    sort: Sort,
    /// The order `hits` are in, which `sort` gets ahead of while a search runs.
    shown_sort: Sort,
    needs_search: bool,
    latest_generation: u64,
    searching: bool,
    search_error: Option<String>,
    search_time: Duration,
    /// Snapshot the current `hits` refer to.
    shown: Index,
    hits: Arc<Vec<Hit>>,

    selected: Option<Hit>,
    selected_row: Option<usize>,
    selected_path: Option<(String, String)>,
    /// One flag per result row; a `Vec<bool>` keeps a million-row selection small.
    selection: Vec<bool>,
    selected_count: usize,
    anchor: Option<usize>,
    scroll_to_selected: bool,
    visible_rows: usize,
    /// Size of the shown results, when it is cheap enough to add up.
    shown_bytes: Option<u64>,

    /// The ribbon tab and the columns the result table shows.
    tab: Tab,
    columns: Columns,
    /// The order the user arranged the columns in, remembered between sessions.
    column_order: Vec<ColumnKind>,
    /// The column being dragged in the results header, if any.
    dragging_column: Option<ColumnKind>,
    /// Lazy owner/permissions/checksum values for the extra columns.
    extra_cache: ExtraCache,
    auto_unit: bool,
    time_format: TimeFormat,
    right_tab: RightTab,
    /// Which kinds and extensions the filters keep.
    include_files: bool,
    include_folders: bool,
    type_filters: Vec<String>,
    saved_searches: Vec<(String, String)>,

    /// Content search over the files in the current results.
    content_query: String,
    content: ContentState,
    content_due: Option<Instant>,
    content_options: ContentOptions,
    focus_content: bool,

    /// Dialogs opened from the ribbon; `None` when closed.
    file_types: Option<FileTypesDialog>,
    export_dialog: Option<TextDialog>,
    add_folder: Option<TextDialog>,
    folder_edit: Option<FolderPathEdit>,
    delete_dialog: Option<DeleteDialog>,
    rename_dialog: Option<RenameDialog>,
    content_settings: Option<ContentSettingsDialog>,
    save_search: Option<TextDialog>,
    /// Deletions, renames and exports running on worker threads.
    maintenance: (
        std::sync::mpsc::Sender<Maintenance>,
        std::sync::mpsc::Receiver<Maintenance>,
    ),

    show_preview: bool,
    preview: Option<Preview>,
    preview_loader: PreviewLoader,
    /// Explorer's own icons, drawn once per extension and reused by every result row.
    shell_icons: ShellIcons,
    /// The application mark shown at the left of the tab strip.
    logo: egui::TextureHandle,
    /// Frames drawn so far, for the `HDS_SCREENSHOT` aid.
    frames: u32,
    /// Where `HDS_SCREENSHOT` asks for one frame to be written.
    debug_screenshot: Option<String>,
    preview_request: Option<PathBuf>,
    edit_when_ready: bool,
    pending: Option<Pending>,
    saving: Option<Saving>,
    /// The NTFS helper being started (UAC prompt, connection).
    helper_start: Option<std::sync::mpsc::Receiver<std::io::Result<MftHelper>>>,
    allow_close: bool,
    /// The user asked to exit, as opposed to closing the window while the tray icon stays.
    quitting: bool,

    quick_bar: Arc<Mutex<QuickBar>>,
    bar_signals: Arc<BarSignals>,
    /// Queries the bar hands over to this window.
    from_bar: crossbeam_channel::Receiver<String>,
    /// The hotkey and tray icon. While this exists, closing the window hides it.
    background: Option<Background>,
    quick_search: bool,
    /// The hotkey in the settings field, possibly half-typed.
    hotkey_text: String,
    /// Why the text in the hotkey field is no hotkey.
    hotkey_text_error: Option<String>,
    /// The last valid hotkey that was asked for.
    hotkey: Hotkey,
    /// Why quick search or its hotkey does not work.
    hotkey_error: Option<String>,
    /// The notice about keeping running is open.
    close_notice: bool,
    close_notice_shown: bool,

    editor: String,
    /// Elevated only: the editor command the user agreed to run as administrator this session,
    /// and the program it resolved to then. The command comes from settings or the environment,
    /// which unelevated code can change.
    editor_confirmed: Option<(String, PathBuf)>,
    /// Elevated only: a file waiting for that confirmation before it opens in the editor.
    editor_confirm: Option<EditorConfirm>,
    /// Failures of shell actions (open, show in folder, properties), which run on worker threads.
    shell_errors: (
        std::sync::mpsc::Sender<String>,
        std::sync::mpsc::Receiver<String>,
    ),
    /// Elevated only: editor commands resolved on a worker thread, as `PATH` can name slow or dead
    /// shares; each waits there for the confirmation.
    editor_resolved: (
        std::sync::mpsc::Sender<EditorConfirm>,
        std::sync::mpsc::Receiver<EditorConfirm>,
    ),
    excluded: BTreeSet<char>,
    /// Folders (and their contents) the user excluded from the index.
    excluded_folders: Vec<PathBuf>,
    /// The Settings text area for the excluded folders, edited in place.
    excluded_text: String,
    /// Additional folder roots the user asked to index, beyond the fixed drives.
    extra_folders: Vec<PathBuf>,
    /// The Settings text area for the additional folders, edited in place.
    extra_text: String,
    max_age_minutes: u64,
    theme: ThemeMode,
    /// Settings dialog state and the extra settings pages.
    settings_page: SettingsPage,
    folder_rules: Vec<FolderRule>,
    selected_folder_rule: Option<usize>,
    browser_flags: u8,
    schedule_days: u64,
    daily_index_time: String,
    cloud_max_mb: u64,
    advanced_flags: u8,
    categories_to_display: u8,
    view_mode: ViewMode,
    recent_searches: Vec<String>,
    show_refine: bool,
    refinements: Vec<Refinement>,
    active_category: CategoryTab,
    category_counts: [usize; 9],
    playing_audio: Option<PathBuf>,
    show_settings: bool,
    /// Settings was shown on the last pass, so that closing it, however it happens, is noticed.
    settings_shown: bool,
    /// Fields as they were when Options opened, restored on Cancel/window close.
    settings_snapshot: Option<SettingsSnapshot>,
    show_help: bool,
    show_keymap: bool,
    focus_search: bool,
    status: Option<(String, Instant)>,
    /// Wakes the window when the status text expires.
    egui_ctx: egui::Context,
    tz_offset: i64,
}

impl HDesktopSearchApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let get = |key: &str| cc.storage.and_then(|s| s.get_string(key));
        let editor = get(KEY_EDITOR)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(actions::default_editor);
        let excluded: BTreeSet<char> = get(KEY_EXCLUDED)
            .unwrap_or_default()
            .chars()
            .filter(char::is_ascii_uppercase)
            .collect();
        // Clamped like the settings field, so an edited value cannot overflow the duration.
        let max_age_minutes = get(KEY_MAX_AGE)
            .and_then(|s| s.parse().ok())
            .unwrap_or(60)
            .min(MAX_AGE_LIMIT_MINUTES);
        let show_preview = get(KEY_PREVIEW).is_none_or(|s| s == "1");
        let flags = get(KEY_OPTIONS).unwrap_or_default();
        let options = SearchOptions {
            match_case: flags.contains('c'),
            match_path: flags.contains('p'),
            regex: flags.contains('r'),
        };
        let sort = get(KEY_SORT).map(|s| decode_sort(&s)).unwrap_or_default();
        let theme_mode = get(KEY_THEME)
            .and_then(|s| ThemeMode::from_key(&s))
            .unwrap_or_default();
        let columns = get(KEY_COLUMNS)
            .map(|s| Columns::decode(&s))
            .unwrap_or_default();
        let column_order = get(KEY_COLUMN_ORDER)
            .map(|s| decode_column_order(&s))
            .unwrap_or_else(|| ColumnKind::ALL.to_vec());
        let auto_unit = get(KEY_AUTO_UNIT).is_none_or(|s| s == "1");
        let time_format = get(KEY_TIME_FORMAT)
            .map(|s| TimeFormat::from_key(&s))
            .unwrap_or_default();
        let tab = Tab::from_key(&get(KEY_RIBBON_TAB).unwrap_or_default());
        let right_tab = RightTab::from_key(&get(KEY_RIGHT_TAB).unwrap_or_default());
        let kinds = get(KEY_KINDS).unwrap_or_else(|| "fd".into());
        let include_files = kinds.contains('f');
        let include_folders = kinds.contains('d');
        let type_filters = dialogs::normalize_types(&get(KEY_TYPES).unwrap_or_default());
        let saved_searches = dialogs::decode_saved(&get(KEY_SAVED_SEARCHES).unwrap_or_default());
        let content_max_mb = get(KEY_CONTENT_MAX_MB)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(4)
            .clamp(1, 64);
        let content_matches = get(KEY_CONTENT_MATCHES)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(5)
            .clamp(1, 50);
        let content_options = ContentOptions {
            match_case: options.match_case,
            regex: options.regex,
            max_file_bytes: content_max_mb * 1024 * 1024,
            max_matches: content_matches,
            max_files: FILE_LIMIT,
        };
        theme::set_mode(theme_mode);
        theme::install(&cc.egui_ctx);
        let settings_page = get(KEY_SETTINGS_PAGE)
            .map(|s| SettingsPage::from_key(&s))
            .unwrap_or_default();
        let drives = fixed_drives();
        let folder_rules = get(KEY_FOLDER_RULES)
            .map(|s| decode_folder_rules(&s))
            .filter(|rules| !rules.is_empty())
            .unwrap_or_else(|| default_folder_rules(&drives));
        let browser_flags = get(KEY_BROWSER_FLAGS)
            .unwrap_or_default()
            .bytes()
            .fold(0u8, |bits, byte| bits | browser_flag_bit(byte));
        let schedule_days = get(KEY_SCHEDULE_DAYS)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(4)
            .clamp(1, 365);
        let daily_index_time = get(KEY_DAILY_TIME).unwrap_or_else(|| "00:00".into());
        let cloud_max_mb = get(KEY_CLOUD_MAX_MB)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(50)
            .clamp(1, 4096);
        let advanced_flags = get(KEY_ADVANCED_FLAGS)
            .unwrap_or_else(|| "hs".into())
            .bytes()
            .fold(0u8, |bits, byte| bits | advanced_flag_bit(byte));
        let categories_to_display = get(KEY_CATEGORIES)
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(u8::MAX);
        let view_mode = get(KEY_VIEW_MODE)
            .map(|s| ViewMode::from_key(&s))
            .unwrap_or_default();
        let recent_searches = get(KEY_RECENT_SEARCHES)
            .map(|s| {
                s.lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_string)
                    .take(20)
                    .collect()
            })
            .unwrap_or_default();
        let show_refine = get(KEY_REFINE).is_some_and(|s| s == "1");
        // A small copy of the application icon for the tab strip, decoded once.
        let logo = {
            let image = image::load_from_memory(include_bytes!("../assets/logos/icon.png"))
                .expect("bundled icon is a valid PNG")
                .thumbnail(64, 64)
                .to_rgba8();
            let (width, height) = image.dimensions();
            cc.egui_ctx.load_texture(
                "app-logo",
                egui::ColorImage::from_rgba_unmultiplied(
                    [width as usize, height as usize],
                    image.as_raw(),
                ),
                egui::TextureOptions::LINEAR,
            )
        };

        let ctx = cc.egui_ctx.clone();
        let searcher = Searcher::new(move || ctx.request_repaint());
        let ctx = cc.egui_ctx.clone();
        let mut indexer = Indexer::new(move || ctx.request_repaint());
        let excluded_folders =
            normalize_folder_list(split_paths(&get(KEY_EXCLUDED_FOLDERS).unwrap_or_default()));
        indexer.set_excluded_folders(excluded_folders.clone());
        let extra_folders =
            normalize_folder_list(split_paths(&get(KEY_EXTRA_FOLDERS).unwrap_or_default()));
        let ctx = cc.egui_ctx.clone();
        let preview_loader = PreviewLoader::new(move || ctx.request_repaint());

        let drives = fixed_drives();
        let included: Vec<Drive> = drives
            .iter()
            .filter(|d| !excluded.contains(&d.letter))
            .cloned()
            .collect();
        let mut units = included;
        units.extend(extra_drives(&extra_folders));
        indexer.start(units, Duration::from_secs(max_age_minutes * 60), false);

        let quick_search = get(KEY_QUICK_SEARCH).is_none_or(|s| s == "1");
        let hotkey = get(KEY_HOTKEY)
            .and_then(|s| Hotkey::parse(&s).ok())
            .unwrap_or_else(|| Hotkey::parse(DEFAULT_HOTKEY).expect("the default is valid"));
        let bar_signals = Arc::new(BarSignals::default());
        let (to_main, from_bar) = crossbeam_channel::unbounded();
        let shell_errors = std::sync::mpsc::channel();
        let quick_bar = Arc::new(Mutex::new(QuickBar::new(
            cc.egui_ctx.clone(),
            Arc::clone(&bar_signals),
            to_main,
            shell_errors.0.clone(),
        )));

        let mut app = HDesktopSearchApp {
            indexer,
            next_incremental_refresh: Instant::now() + INCREMENTAL_REFRESH_INTERVAL,
            searcher,
            drives,
            index: Index::default(),
            query: String::new(),
            options,
            options_before_bar: None,
            sort,
            shown_sort: sort,
            needs_search: true,
            latest_generation: 0,
            searching: false,
            search_error: None,
            search_time: Duration::ZERO,
            shown: Index::default(),
            hits: Arc::new(Vec::new()),
            selected: None,
            selected_row: None,
            selected_path: None,
            selection: Vec::new(),
            selected_count: 0,
            anchor: None,
            scroll_to_selected: false,
            visible_rows: 20,
            shown_bytes: None,
            tab,
            columns,
            column_order,
            dragging_column: None,
            extra_cache: ExtraCache::new({
                let ctx = cc.egui_ctx.clone();
                move || ctx.request_repaint()
            }),
            auto_unit,
            time_format,
            right_tab,
            include_files,
            include_folders,
            type_filters,
            saved_searches,
            content_query: String::new(),
            content: ContentState::new(&cc.egui_ctx),
            content_due: None,
            content_options,
            focus_content: false,
            file_types: None,
            export_dialog: None,
            add_folder: None,
            folder_edit: None,
            delete_dialog: None,
            rename_dialog: None,
            content_settings: None,
            save_search: None,
            maintenance: std::sync::mpsc::channel(),
            show_preview,
            preview: None,
            preview_loader,
            shell_icons: ShellIcons::default(),
            logo,
            frames: 0,
            debug_screenshot: std::env::var(SCREENSHOT_VAR)
                .ok()
                .filter(|p| !p.trim().is_empty()),
            preview_request: None,
            edit_when_ready: false,
            pending: None,
            saving: None,
            helper_start: None,
            allow_close: false,
            quitting: false,
            quick_bar,
            bar_signals,
            from_bar,
            background: None,
            quick_search,
            hotkey_text: hotkey.to_string(),
            hotkey_text_error: None,
            hotkey,
            hotkey_error: None,
            close_notice: false,
            close_notice_shown: get(KEY_CLOSE_NOTICE_SHOWN).is_some_and(|s| s == "1"),
            editor,
            editor_confirmed: None,
            editor_confirm: None,
            shell_errors,
            editor_resolved: std::sync::mpsc::channel(),
            excluded,
            excluded_folders: excluded_folders.clone(),
            excluded_text: join_paths(&excluded_folders),
            extra_folders: extra_folders.clone(),
            extra_text: join_paths(&extra_folders),
            max_age_minutes,
            theme: theme_mode,
            settings_page,
            folder_rules,
            selected_folder_rule: None,
            browser_flags,
            schedule_days,
            daily_index_time,
            cloud_max_mb,
            advanced_flags,
            categories_to_display,
            view_mode,
            recent_searches,
            show_refine,
            refinements: RefineKind::ALL
                .into_iter()
                .map(|kind| Refinement {
                    kind,
                    date: 0,
                    text: String::new(),
                })
                .collect(),
            active_category: CategoryTab::All,
            category_counts: [0; 9],
            playing_audio: None,
            show_settings: false,
            settings_shown: false,
            settings_snapshot: None,
            show_help: false,
            show_keymap: false,
            focus_search: true,
            status: None,
            egui_ctx: cc.egui_ctx.clone(),
            tz_offset: local_offset(),
        };
        // The hotkey and tray icon exist on Windows only. A second instance leaves them to the
        // first one, whose hotkey and tray icon are already registered.
        if app.quick_search && cfg!(windows) && !standalone() {
            app.start_background(&cc.egui_ctx);
        }
        app
    }

    // ── Quick search and the background window ──

    fn start_background(&mut self, ctx: &egui::Context) {
        match Background::start(self.hotkey, ctx.clone(), Arc::clone(&self.bar_signals)) {
            Ok(background) => self.background = Some(background),
            Err(e) => self.hotkey_error = Some(format!("Quick search is not available: {e}")),
        }
    }

    fn show_main(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd_to(
            egui::ViewportId::ROOT,
            egui::ViewportCommand::Minimized(false),
        );
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        self.focus_search = true;
    }

    /// Exits the program. Unsaved edits need the window, to ask about them.
    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        if self.saving.is_some() || self.preview.as_ref().is_some_and(|p| p.dirty) {
            self.show_main(ctx);
        }
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
    }

    /// Finishes closing the window, now that no edits stand in the way.
    fn close_window(&mut self, ctx: &egui::Context) {
        let visible = ctx.input(|i| i.viewport().visible()) != Some(false);
        match close_step(
            self.background.is_some(),
            self.quitting,
            self.close_notice_shown,
            visible,
        ) {
            CloseStep::Exit => {
                self.allow_close = true;
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
            }
            CloseStep::Hide => ctx.send_viewport_cmd_to(
                egui::ViewportId::ROOT,
                egui::ViewportCommand::Visible(false),
            ),
            CloseStep::NoticeThenHide => self.close_notice = true,
        }
    }

    /// Says once, the first time closing the window would hide it, that H-DesktopSearch keeps running and
    /// how to quit. It is a dialog rather than a tray balloon, because Windows drops those silently
    /// while notifications are off, which would use up the only time this is shown.
    fn close_notice_modal(&mut self, ctx: &egui::Context) {
        if !self.close_notice {
            return;
        }
        let mut keep_running = false;
        let mut exit = false;
        let modal = egui::Modal::new(egui::Id::unique("close-notice")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.heading("H-DesktopSearch keeps running");
            ui.label(format!(
                "Closing the window keeps H-DesktopSearch in the notification area, so {} can open quick search from anywhere and double-tapping Ctrl brings this window back.",
                self.hotkey
            ));
            if let Some(err) = &self.hotkey_error {
                ui.add_space(4.0);
                ui.colored_label(ui.visuals().error_fg_color, format!("{err}. Choose another hotkey in File > Settings."));
            }
            ui.add_space(4.0);
            ui.label("To quit, use File > Exit or right-click the icon. To close normally instead, turn off quick search in File > Settings.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                keep_running = ui.button("Keep running").clicked();
                exit = ui.button("Exit now").clicked();
            });
        });
        // Dismissing it leaves the window open and answers nothing, so it can ask again.
        if modal.should_close() && !keep_running && !exit {
            self.close_notice = false;
        }
        if keep_running || exit {
            self.close_notice = false;
            self.close_notice_shown = true;
        }
        if exit {
            self.quit(ctx);
        } else if keep_running {
            self.close_window(ctx);
        }
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.allow_close {
            return;
        }
        if let Some(saving) = self.saving.as_mut() {
            // Close once the save in progress has finished.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            saving.then = Some(Pending::Close);
        } else if self.preview.as_ref().is_some_and(|p| p.dirty) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(Pending::Close);
            // Closed while hidden (a logoff, the taskbar): the question needs the window.
            self.show_main(ctx);
        } else if self.background.is_some() && !self.quitting {
            // Only the window goes away; the hotkey and the tray icon stay.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_window(ctx);
        }
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        if self.options != SearchOptions::default() {
            // The user has chosen options again since a query came from the bar.
            self.options_before_bar = None;
        }
        while let Ok(query) = self.from_bar.try_recv() {
            // The bar searches with the default options, so this shows the same results. They
            // stand in for the user's own only in this session: those are still what is saved.
            if self.options != SearchOptions::default() {
                self.options_before_bar = Some(self.options);
            }
            self.options = SearchOptions::default();
            self.query = query;
            self.submit_search();
            self.show_main(ctx);
        }
        while let Some(background) = &self.background {
            let event = match background.events.try_recv() {
                Ok(event) => event,
                Err(crossbeam_channel::TryRecvError::Empty) => break,
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    // No tray icon or hotkey is left to bring a hidden window back.
                    self.background = None;
                    self.hotkey_error = Some(
                        "Quick search stopped unexpectedly. Turn it off and on to restart it."
                            .into(),
                    );
                    self.show_main(ctx);
                    break;
                }
            };
            match event {
                hotkey::Event::ShowMain => self.show_main(ctx),
                hotkey::Event::Quit => self.quit(ctx),
                hotkey::Event::HotkeyRegistered(result) => {
                    if let Err(e) = &result {
                        self.set_status(e.clone());
                    }
                    self.hotkey_error = result.err();
                }
            }
        }
    }

    /// Tells the bar about a new snapshot of the index.
    fn publish_index(&self) {
        self.quick_bar
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_index(self.index.clone());
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now()));
        // An idle window paints nothing on its own, and the text would stay up for good.
        self.egui_ctx.request_repaint_after(STATUS_DURATION);
    }

    fn max_age(&self) -> Duration {
        Duration::from_secs(self.max_age_minutes * 60)
    }

    fn included_drives(&self) -> Vec<Drive> {
        self.drives
            .iter()
            .filter(|d| !self.excluded.contains(&d.letter))
            .cloned()
            .collect()
    }

    /// Every unit to index: the enabled drives plus the additional folders.
    fn all_units(&self) -> Vec<Drive> {
        let mut units = self.included_drives();
        units.extend(extra_drives(&self.extra_folders));
        units
    }

    // ── Background results ──

    fn poll(&mut self) {
        while let Ok(IndexEvent::Ready(volume)) = self.indexer.events.try_recv() {
            if !self.excluded.contains(&volume.letter) {
                self.index = self.index.with_volume(volume);
                self.needs_search = true;
                self.publish_index();
            }
        }

        while let Ok(res) = self.searcher.results.try_recv() {
            if res.generation != self.latest_generation {
                continue;
            }
            self.searching = false;
            if let Some(err) = res.error {
                // Keep the previous results visible while the query is being typed.
                self.search_error = Some(err);
                continue;
            }
            self.search_error = None;
            self.search_time = res.elapsed;
            self.hits = res.hits;
            self.shown = res.index;
            self.shown_sort = res.sort;
            self.category_counts = category_counts(&self.shown, &self.hits);
            // Adding up a very long list on every search would cost more than the search itself.
            self.shown_bytes = (self.hits.len() <= 200_000).then(|| {
                self.hits
                    .iter()
                    .map(|hit| self.shown.volume(hit.vol).entry(hit.idx).size)
                    .sum()
            });
            self.restore_selection(res.sort);
            if !self.content_query.trim().is_empty() {
                // The content search reads the files of these results, so it follows them.
                self.schedule_content();
            }
        }

        if let Some(preview) = self.preview_loader.poll()
            && self.preview_request.as_ref() == Some(&preview.path)
        {
            self.preview_request = None;
            self.preview = Some(preview);
            if std::mem::take(&mut self.edit_when_ready) {
                self.start_edit();
            }
        }

        if self.needs_search {
            self.needs_search = false;
            self.searching = true;
            let text = self.effective_query();
            self.latest_generation =
                self.searcher
                    .submit(self.index.clone(), &text, self.options, self.sort);
        }
    }

    /// Finds the previously selected item in the new results (by name, then full path).
    fn restore_selection(&mut self, sort: Sort) {
        self.selected = None;
        self.selected_row = None;
        self.selection.clear();
        self.selection.resize(self.hits.len(), false);
        self.selected_count = 0;
        let Some((lower_name, path)) = &self.selected_path else {
            self.anchor = None;
            return;
        };
        let found = find_row(&self.shown, &self.hits, sort, lower_name, path);
        match found {
            Some(row) => {
                self.selected_row = Some(row);
                self.selected = Some(self.hits[row]);
                self.selection[row] = true;
                self.selected_count = 1;
                self.anchor = Some(row);
            }
            None => {
                self.selected_path = None;
                self.anchor = None;
                if !self.preview.as_ref().is_some_and(|p| p.dirty) {
                    self.preview = None;
                    self.preview_request = None;
                    self.edit_when_ready = false;
                }
            }
        }
    }

    /// The query the search engine runs: the typed text plus the ribbon's filters, the selected
    /// category tab and the left Refine pane's filters.
    fn effective_query(&self) -> String {
        let mut query = compose_query(
            &self.query,
            &self.type_filters,
            self.include_files,
            self.include_folders,
        );
        if let Some(term) = self.active_category.filter_term() {
            if !query.is_empty() {
                query.push(' ');
            }
            query.push_str(term);
        }
        for refinement in &self.refinements {
            if let Some(term) = refinement.term() {
                if !query.is_empty() {
                    query.push(' ');
                }
                query.push_str(&term);
            }
        }
        query
    }

    fn saved_search_terms_enabled(&self) -> bool {
        self.advanced_flags & (1 << 1) != 0
    }

    fn search_as_you_type_enabled(&self) -> bool {
        self.advanced_flags & (1 << 2) != 0
    }

    fn remember_search(&mut self) {
        if !self.saved_search_terms_enabled() {
            return;
        }
        let query = self.query.trim();
        if query.is_empty() {
            return;
        }
        self.recent_searches.retain(|saved| saved != query);
        self.recent_searches.insert(0, query.to_string());
        self.recent_searches.truncate(20);
    }

    /// Applies the Files page's folder table to the indexer.
    fn apply_folder_rules(&mut self) {
        let mut excluded_paths = Vec::new();
        let mut extra_paths = Vec::new();
        let mut drive_rules = Vec::new();
        for rule in &self.folder_rules {
            if let Some(letter) = drive_root_letter(&rule.path) {
                drive_rules.push((letter, rule.action == FolderAction::Include));
            } else if rule.action == FolderAction::Skip {
                excluded_paths.push(rule.path.clone());
            } else {
                extra_paths.push(rule.path.clone());
            }
        }
        for (letter, include) in drive_rules {
            let included_now = !self.excluded.contains(&letter);
            if include == included_now {
                continue;
            }
            if include {
                self.excluded.remove(&letter);
                if let Some(drive) = self.drives.iter().find(|d| d.letter == letter).cloned() {
                    self.indexer.start(vec![drive], self.max_age(), false);
                }
            } else {
                self.excluded.insert(letter);
                self.indexer.remove(letter);
                self.index = self.index.without_volume(letter);
                self.publish_index();
            }
        }
        let exclusions_changed =
            normalize_folder_list(excluded_paths.clone()) != self.excluded_folders;
        let extras_changed = normalize_folder_list(extra_paths.clone()) != self.extra_folders;
        if exclusions_changed {
            self.set_excluded_folders(excluded_paths);
        }
        if extras_changed {
            self.set_extra_folders(extra_paths);
        }
        self.submit_search();
        if !exclusions_changed && !extras_changed {
            self.set_status("Folder rules applied.");
        }
    }

    /// Adds a term (a date or size filter) to the search box and searches again.
    fn add_query_term(&mut self, term: &str) {
        let query = self.query.trim_end();
        if query.is_empty() {
            self.query = term.to_string();
        } else {
            self.query = format!("{query} {term}");
        }
        self.submit_search();
        self.focus_search = true;
    }

    fn submit_search(&mut self) {
        self.needs_search = true;
    }

    // ── Selection ──

    fn request_select(&mut self, row: usize) {
        if row >= self.hits.len() {
            return;
        }
        let same = self.selected_row == Some(row);
        if !same && self.saving.is_some() {
            self.set_status("Still saving…");
            return;
        }
        if !same && self.preview.as_ref().is_some_and(|p| p.dirty) {
            let v = self.shown.volume(self.hits[row].vol);
            let idx = self.hits[row].idx;
            self.pending = Some(Pending::Select {
                lower_name: v.lower_name(idx).to_string(),
                path: v.full_path(idx),
            });
            return;
        }
        self.select(row);
    }

    /// Makes `row` the focused result and the only selected one.
    fn select(&mut self, row: usize) {
        self.ensure_selection_len();
        self.clear_selection_flags();
        if row < self.selection.len() {
            self.selection[row] = true;
            self.selected_count = 1;
        }
        self.anchor = Some(row);
        self.focus_row(row);
    }

    fn ensure_selection_len(&mut self) {
        if self.selection.len() != self.hits.len() {
            self.selection.resize(self.hits.len(), false);
        }
    }

    /// Clears every flag; the common empty selection costs nothing.
    fn clear_selection_flags(&mut self) {
        if self.selected_count > 0 {
            self.selection.fill(false);
        }
        self.selected_count = 0;
    }

    fn is_selected(&self, row: usize) -> bool {
        self.selection.get(row).copied().unwrap_or(false)
    }

    fn first_selected(&self) -> Option<usize> {
        self.selection.iter().position(|selected| *selected)
    }

    /// Moves the preview to `row` without touching the rest of the selection.
    fn focus_row(&mut self, row: usize) {
        let hit = self.hits[row];
        let v = self.shown.volume(hit.vol);
        self.selected = Some(hit);
        self.selected_row = Some(row);
        self.selected_path = Some((v.lower_name(hit.idx).to_string(), v.full_path(hit.idx)));
        self.scroll_to_selected = true;
        self.load_preview();
    }

    /// Ctrl+click: adds or removes one row.
    fn toggle_row(&mut self, row: usize) {
        if self.editing_blocks_selection() {
            return;
        }
        self.ensure_selection_len();
        let Some(slot) = self.selection.get_mut(row) else {
            return;
        };
        *slot = !*slot;
        if *slot {
            self.selected_count += 1;
        } else {
            self.selected_count = self.selected_count.saturating_sub(1);
        }
        if self.selected_count == 0 {
            self.selected = None;
            self.selected_row = None;
            self.selected_path = None;
            self.anchor = None;
            if !self.preview.as_ref().is_some_and(|p| p.dirty) {
                self.preview = None;
                self.preview_request = None;
            }
            return;
        }
        if self.is_selected(row) {
            self.anchor = Some(row);
            self.focus_row(row);
        } else if let Some(first) = self.first_selected() {
            self.anchor = Some(first);
            self.focus_row(first);
        }
    }

    /// Shift+click: selects everything between the anchor and `row`.
    fn select_range(&mut self, row: usize) {
        if self.editing_blocks_selection() {
            return;
        }
        let Some(anchor) = self.anchor else {
            self.select(row);
            return;
        };
        self.ensure_selection_len();
        let (low, high) = (anchor.min(row), anchor.max(row));
        let high = high.min(self.selection.len().saturating_sub(1));
        let mut added = 0;
        for slot in &mut self.selection[low..=high] {
            if !*slot {
                *slot = true;
                added += 1;
            }
        }
        self.selected_count += added;
        self.focus_row(row);
    }

    fn select_all_rows(&mut self) {
        if self.hits.is_empty() || self.editing_blocks_selection() {
            return;
        }
        self.selection.clear();
        self.selection.resize(self.hits.len(), true);
        self.selected_count = self.hits.len();
        let row = self.selected_row.unwrap_or(0);
        self.anchor = Some(row);
        self.focus_row(row);
        self.set_status(format!("{} selected", group_digits(self.selected_count)));
    }

    fn select_no_rows(&mut self) {
        if self.editing_blocks_selection() {
            return;
        }
        self.clear_selection_flags();
        self.anchor = None;
        self.selected = None;
        self.selected_row = None;
        self.selected_path = None;
        self.preview = None;
        self.preview_request = None;
        self.edit_when_ready = false;
    }

    fn invert_selection(&mut self) {
        if self.hits.is_empty() || self.editing_blocks_selection() {
            return;
        }
        self.ensure_selection_len();
        for slot in &mut self.selection {
            *slot = !*slot;
        }
        self.selected_count = self.hits.len() - self.selected_count;
        match self.first_selected() {
            Some(row) => {
                self.anchor = Some(row);
                self.focus_row(row);
            }
            None => {
                self.selected = None;
                self.selected_row = None;
                self.selected_path = None;
                self.anchor = None;
                self.preview = None;
                self.preview_request = None;
            }
        }
    }

    /// The focused row or, failing that, the first selected one.
    fn focused_row(&self) -> Option<usize> {
        self.selected_row.or_else(|| self.first_selected())
    }

    /// The file-system paths of the selected rows, for delete, rename and copy.
    fn action_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::with_capacity(self.selected_count.max(1));
        if self.selected_count == 0 {
            if let Some(row) = self.selected_row
                && let Some(hit) = self.hits.get(row)
            {
                let v = self.shown.volume(hit.vol);
                paths.push(fs_path(&v.full_path(hit.idx)));
            }
            return paths;
        }
        for (row, selected) in self.selection.iter().enumerate() {
            if !selected {
                continue;
            }
            if let Some(hit) = self.hits.get(row) {
                let v = self.shown.volume(hit.vol);
                paths.push(fs_path(&v.full_path(hit.idx)));
            }
        }
        paths
    }

    fn editing_blocks_selection(&mut self) -> bool {
        if self.preview.as_ref().is_some_and(|p| p.dirty) {
            self.set_status("Finish or discard the edit before selecting more files");
            true
        } else {
            false
        }
    }

    /// Selects the result with this path, when it is still in the list.
    fn select_path(&mut self, path: &Path) {
        let text = path.to_string_lossy();
        let target = text.strip_prefix(r"\\?\").unwrap_or(&text);
        let row = self.hits.iter().position(|hit| {
            let v = self.shown.volume(hit.vol);
            v.full_path(hit.idx) == target
        });
        if let Some(row) = row {
            self.request_select(row);
            self.anchor = Some(row);
        }
    }

    /// Selects the item a pending selection named, wherever the latest results put it.
    fn select_pending(&mut self, lower_name: &str, path: &str) {
        if let Some(row) = find_row(&self.shown, &self.hits, self.shown_sort, lower_name, path) {
            self.select(row);
        }
    }

    fn load_preview(&mut self) {
        if !self.show_preview {
            return;
        }
        let Some(hit) = self.selected else { return };
        let v = self.shown.volume(hit.vol);
        let path = fs_path(&v.full_path(hit.idx));
        if self
            .preview
            .as_ref()
            .is_some_and(|p| p.path == path || p.dirty)
            || self.preview_request.as_ref() == Some(&path)
        {
            return;
        }
        self.request_preview(path, v.entry(hit.idx).is_dir());
    }

    fn request_preview(&mut self, path: PathBuf, is_dir: bool) {
        self.request_preview_page(path, is_dir, 0);
    }

    fn request_preview_page(&mut self, path: PathBuf, is_dir: bool, page: usize) {
        self.preview = None;
        self.edit_when_ready = false;
        self.preview_request = Some(path.clone());
        self.preview_loader.submit_page(path, is_dir, page);
    }

    /// Starts editing the loaded preview. A truncated text preview is first read in full on the
    /// preview thread (the current preview stays visible); editing starts when that arrives.
    fn start_edit(&mut self) {
        let Some(p) = self.preview.as_mut() else {
            return;
        };
        if p.needs_full_read() {
            let path = p.path.clone();
            self.preview_request = Some(path.clone());
            self.preview_loader.submit_edit(path);
            self.edit_when_ready = true;
            self.set_status("Reading the whole file for editing…");
        } else if let Err(e) = p.begin_edit() {
            self.set_status(e);
        }
    }

    fn run_action(&mut self, action: RowAction, ctx: &egui::Context) {
        // Copy, delete and rename apply to the whole selection; the rest to the focused row.
        if matches!(
            action,
            RowAction::CopyPath | RowAction::Delete | RowAction::Rename
        ) {
            if self.selected_count > ACTION_LIMIT {
                self.set_status(format!(
                    "Too many items selected (limit {}); narrow the results first",
                    group_digits(ACTION_LIMIT)
                ));
                return;
            }
            let paths = self.action_paths();
            if paths.is_empty() {
                self.set_status("Select a result first");
                return;
            }
            match action {
                RowAction::CopyPath => {
                    let text = paths
                        .iter()
                        .map(|p| p.to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("\n");
                    ctx.copy_text(text);
                    self.set_status(format!(
                        "Copied {} path{}",
                        paths.len(),
                        if paths.len() == 1 { "" } else { "s" }
                    ));
                }
                RowAction::Delete => {
                    self.delete_dialog = Some(DeleteDialog::new(paths));
                }
                RowAction::Rename => {
                    self.rename_dialog = Some(RenameDialog::new(paths));
                }
                _ => unreachable!(),
            }
            return;
        }
        let Some(hit) = self.selected else { return };
        let v = self.shown.volume(hit.vol);
        let full = v.full_path(hit.idx);
        // File-system calls (preview, edit) use the verbatim path; the shell and external programs
        // only take plain paths, so items Win32 would resolve to another file are refused (FC-15).
        let path = fs_path(&full);
        let shell_path = if cfg!(windows) && win32_alias(&full) {
            Err(std::io::Error::other(
                "the name ends in a dot or space or is a device name, so Windows would open a different item",
            ))
        } else {
            Ok(PathBuf::from(&full))
        };
        let name = v.name(hit.idx).to_string();
        let result = match action {
            // The shell can block for seconds (slow share, placeholder, handler load): worker thread.
            RowAction::Open => {
                shell_path.and_then(|p| self.shell_in_background(ctx, move || actions::open(&p)))
            }
            RowAction::Reveal => {
                shell_path.and_then(|p| self.shell_in_background(ctx, move || actions::reveal(&p)))
            }
            RowAction::Properties => shell_path
                .and_then(|p| self.shell_in_background(ctx, move || actions::properties(&p))),
            RowAction::EditExternal => shell_path.and_then(|p| {
                let editor = self.editor.clone();
                if !self.indexer.elevated {
                    // Resolving looks through every PATH directory, which can hang on a dead
                    // share, so it runs on the worker thread with the launch.
                    return self.shell_in_background(ctx, move || {
                        let program = actions::editor_program(&editor)?;
                        actions::edit_with(&program, &editor, &p)
                    });
                }
                // Elevated, the editor would run as administrator: confirm the command first, once
                // it has resolved (FC-18). The program confirmed is the program launched.
                let resolved = self.editor_resolved.0.clone();
                let repaint = ctx.clone();
                actions::in_background(
                    move || {
                        let program = actions::editor_program(&editor).map_err(|e| e.to_string());
                        let _ = resolved.send(EditorConfirm {
                            command: editor,
                            file: p,
                            program,
                        });
                        repaint.request_repaint();
                        Ok(())
                    },
                    |_| {},
                )
            }),
            RowAction::CopyName => {
                ctx.copy_text(name);
                self.set_status("Copied name");
                Ok(())
            }
            RowAction::EditInline => {
                if !self.show_preview {
                    self.show_preview = true;
                    self.load_preview();
                }
                if self.preview_request.as_ref() == Some(&path) {
                    self.edit_when_ready = true;
                }
                if self.preview.as_ref().is_some_and(|p| p.path == path) {
                    self.start_edit();
                }
                Ok(())
            }
            RowAction::ExcludeFolder => {
                self.folder_edit = Some(FolderPathEdit {
                    dialog: TextDialog::new(
                        "Skip folder in index",
                        "Folder path to skip (edit it before saving):",
                        r"C:\Users\me\Documents\projects",
                        full,
                    )
                    .with_confirm("Save"),
                    index: None,
                    action: FolderAction::Skip,
                });
                Ok(())
            }
            RowAction::Delete | RowAction::Rename | RowAction::CopyPath => unreachable!(),
        };
        if let Err(e) = result {
            self.set_status(format!("Failed: {e}"));
        }
    }

    /// Runs a shell action on a worker thread; a failure reaches the status bar through
    /// [`Self::poll_shell`].
    fn shell_in_background(
        &self,
        ctx: &egui::Context,
        action: impl FnOnce() -> std::io::Result<()> + Send + 'static,
    ) -> std::io::Result<()> {
        let errors = self.shell_errors.0.clone();
        let repaint = ctx.clone();
        actions::in_background(action, move |result| {
            if let Err(e) = result {
                let _ = errors.send(e.to_string());
                repaint.request_repaint();
            }
        })
    }

    fn poll_shell(&mut self, ctx: &egui::Context) {
        while let Ok(e) = self.shell_errors.1.try_recv() {
            self.set_status(format!("Failed: {e}"));
        }
        while let Ok(confirm) = self.editor_resolved.1.try_recv() {
            // A command that now resolves to another program is asked about again.
            let confirmed = self
                .editor_confirmed
                .as_ref()
                .is_some_and(|(command, confirmed)| {
                    *command == confirm.command
                        && confirm.program.as_ref().is_ok_and(|p| p == confirmed)
                });
            match confirm {
                EditorConfirm {
                    command,
                    file,
                    program: Ok(program),
                } if confirmed => {
                    if let Err(e) = self.shell_in_background(ctx, move || {
                        actions::edit_with(&program, &command, &file)
                    }) {
                        self.set_status(format!("Failed: {e}"));
                    }
                }
                confirm => self.editor_confirm = Some(confirm),
            }
        }
    }

    // ── Content search ──

    /// Restarts the content search once typing has settled.
    fn schedule_content(&mut self) {
        self.content_due = Some(Instant::now() + CONTENT_DEBOUNCE);
    }

    fn maybe_start_content(&mut self) {
        let Some(due) = self.content_due else { return };
        if Instant::now() < due {
            return;
        }
        self.content_due = None;
        self.start_content_search();
    }

    fn start_content_search(&mut self) {
        let query = self.content_query.trim().to_string();
        if query.is_empty() {
            self.content.clear();
            return;
        }
        // The preview's own "Match case" and "Regular expression" toggles apply here too.
        let options = ContentOptions {
            match_case: self.options.match_case,
            regex: self.options.regex,
            ..self.content_options
        };
        let paths = self.content_paths();
        self.content.error = None;
        self.content.files.clear();
        self.content.query = query.clone();
        self.content.started = Some(Instant::now());
        self.content.elapsed = None;
        match self.content.searcher.start(paths, &query, options) {
            Ok(true) => {
                self.content.running = true;
                let progress = self.content.searcher.progress();
                self.content.total = progress.total;
                self.content.scanned = progress.scanned;
                self.content.matched_files = 0;
                self.content.matched_lines = 0;
                self.right_tab = RightTab::Content;
            }
            Ok(false) => {
                self.content.running = false;
            }
            Err(e) => {
                self.content.running = false;
                self.content.error = Some(e);
            }
        }
    }

    /// The files content search reads: the files of the current results, within the size limit.
    fn content_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for hit in self.hits.iter() {
            if paths.len() >= FILE_LIMIT {
                break;
            }
            let v = self.shown.volume(hit.vol);
            let entry = v.entry(hit.idx);
            if entry.is_dir() || entry.size == 0 || entry.size > self.content_options.max_file_bytes
            {
                continue;
            }
            paths.push(fs_path(&v.full_path(hit.idx)));
        }
        paths
    }

    fn poll_content(&mut self) {
        for file in self.content.searcher.poll() {
            self.content.files.push(file);
        }
        let progress = self.content.searcher.progress();
        self.content.scanned = progress.scanned;
        self.content.total = progress.total;
        let (files, lines) = self.content.searcher.matched();
        self.content.matched_files = files;
        self.content.matched_lines = lines;
        self.content.running = self.content.searcher.is_running();
        if !self.content.running
            && self.content.elapsed.is_none()
            && let Some(started) = self.content.started
        {
            self.content.elapsed = Some(started.elapsed());
        }
    }

    // ── Deleting, renaming and exporting ──

    /// Deletes on a worker thread: a folder can hold thousands of files.
    fn delete_paths(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        if paths.is_empty() {
            return;
        }
        let total = paths.len();
        let tx = self.maintenance.0.clone();
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("delete".into())
            .spawn(move || {
                let mut deleted = 0;
                let mut failure = None;
                for path in &paths {
                    let result = if path.is_dir() {
                        std::fs::remove_dir_all(path)
                    } else {
                        std::fs::remove_file(path)
                    };
                    match result {
                        Ok(()) => deleted += 1,
                        Err(e) => {
                            failure = Some(format!(
                                "Deleted {deleted} of {total} items; {}: {e}",
                                path.display()
                            ));
                            break;
                        }
                    }
                }
                let message = failure.map_or(Maintenance::Deleted(deleted), Maintenance::Failed);
                let _ = tx.send(message);
                repaint.request_repaint();
            });
        match spawned {
            Ok(_) => self.set_status("Deleting…"),
            Err(e) => self.set_status(format!("Cannot start deleting: {e}")),
        }
    }

    fn apply_rename(&mut self, plan: RenamePlan, ctx: &egui::Context) {
        if plan.is_empty() {
            return;
        }
        let total = plan.pairs.len();
        let tx = self.maintenance.0.clone();
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("rename".into())
            .spawn(move || {
                let message = match rename::apply(&plan) {
                    Ok(done) => Maintenance::Renamed(done),
                    Err((done, e)) => {
                        Maintenance::Failed(format!("Renamed {done} of {total}; {e}"))
                    }
                };
                let _ = tx.send(message);
                repaint.request_repaint();
            });
        match spawned {
            Ok(_) => self.set_status("Renaming…"),
            Err(e) => self.set_status(format!("Cannot start renaming: {e}")),
        }
    }

    /// Writes the current results from a snapshot, so sorting or typing can go on meanwhile.
    fn export_results(&mut self, path: PathBuf, html: bool, ctx: &egui::Context) {
        let index = self.shown.clone();
        let hits = Arc::clone(&self.hits);
        let tz = self.tz_offset;
        let format = self.time_format;
        let query = self.query.clone();
        let tx = self.maintenance.0.clone();
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("export".into())
            .spawn(move || {
                let mut rows = Vec::new();
                let mut truncated = false;
                for hit in hits.iter() {
                    if rows.len() >= export::MAX_ROWS {
                        truncated = true;
                        break;
                    }
                    let volume = index.volume(hit.vol);
                    let entry = volume.entry(hit.idx);
                    rows.push(export::Row {
                        name: volume.name(hit.idx).to_string(),
                        folder: volume.parent_path(hit.idx),
                        size: entry.size,
                        modified: time_text(entry.mtime, tz, format),
                    });
                }
                let count = rows.len();
                let written = if html {
                    std::fs::write(&path, export::html(&rows, &query))
                } else {
                    export::write_csv(&path, &rows)
                };
                let message = match written {
                    Ok(()) => Maintenance::Exported {
                        path,
                        rows: count,
                        truncated,
                    },
                    Err(e) => {
                        Maintenance::Failed(format!("Export to {} failed: {e}", path.display()))
                    }
                };
                let _ = tx.send(message);
                repaint.request_repaint();
            });
        match spawned {
            Ok(_) => self.set_status("Exporting…"),
            Err(e) => self.set_status(format!("Cannot start exporting: {e}")),
        }
    }

    fn print_results(&mut self, ctx: &egui::Context) {
        let path = std::env::temp_dir().join("h-desktop-search-results.html");
        self.export_results(path, true, ctx);
    }

    fn poll_maintenance(&mut self, ctx: &egui::Context) {
        while let Ok(message) = self.maintenance.1.try_recv() {
            match message {
                Maintenance::Deleted(count) => {
                    self.set_status(format!(
                        "Deleted {} item{}",
                        group_digits(count),
                        if count == 1 { "" } else { "s" }
                    ));
                    self.select_no_rows();
                    self.rescan();
                }
                Maintenance::Renamed(count) => {
                    self.set_status(format!(
                        "Renamed {} item{}",
                        group_digits(count),
                        if count == 1 { "" } else { "s" }
                    ));
                    self.rescan();
                }
                Maintenance::Exported {
                    path,
                    rows,
                    truncated,
                } => {
                    let mut text =
                        format!("Exported {} rows to {}", group_digits(rows), path.display());
                    if truncated {
                        text.push_str(&format!(
                            " (the first {} only)",
                            group_digits(export::MAX_ROWS)
                        ));
                    }
                    self.set_status(text);
                    if path.extension().is_some_and(|ext| ext == "html")
                        && let Err(e) = self.shell_in_background(ctx, move || actions::open(&path))
                    {
                        self.set_status(format!("Failed: {e}"));
                    }
                }
                Maintenance::Failed(e) => self.set_status(e),
            }
        }
    }

    fn saved_search(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let query = self.query.clone();
        self.saved_searches.retain(|(saved, _)| saved != name);
        self.saved_searches.push((name.to_string(), query));
        self.saved_searches.sort_by(|a, b| a.0.cmp(&b.0));
        self.set_status(format!("Saved search “{name}”"));
    }

    fn load_saved_search(&mut self, query: &str) {
        self.query = query.to_string();
        self.submit_search();
        self.focus_search = true;
    }

    fn rescan(&mut self) {
        let units = self.all_units();
        self.indexer.start(units, self.max_age(), true);
        self.set_status("Re-indexing all drives and folders…");
    }

    /// Replaces the excluded-folder list, syncs the Settings text and re-indexes immediately, so
    /// the change is reflected without a restart.
    fn set_excluded_folders(&mut self, folders: Vec<PathBuf>) {
        self.excluded_folders = normalize_folder_list(folders);
        self.excluded_text = join_paths(&self.excluded_folders);
        self.indexer
            .set_excluded_folders(self.excluded_folders.clone());
        self.rescan();
    }

    /// The drive a folder lies on, when that drive is indexed as a whole. Indexing the folder as
    /// an extra root would then list its files twice, so it is refused.
    fn covered_drive(&self, folder: &Path) -> Option<char> {
        #[cfg(windows)]
        {
            let s = folder.to_string_lossy();
            let mut chars = s.chars();
            let letter = chars.next()?.to_ascii_uppercase();
            if chars.next() == Some(':') && !self.excluded.contains(&letter) {
                return self
                    .drives
                    .iter()
                    .find(|d| d.letter == letter)
                    .map(|d| d.letter);
            }
        }
        let _ = folder;
        None
    }

    /// Replaces the additional-folder list, validates it, syncs the Settings text and indexes the
    /// new roots immediately. Removed folders drop their volumes at once.
    fn set_extra_folders(&mut self, folders: Vec<PathBuf>) {
        for i in 0..self.extra_folders.len() {
            let letter = extra_letter(i);
            self.indexer.remove(letter);
            self.index = self.index.without_volume(letter);
        }
        let mut kept = Vec::new();
        let mut skipped = Vec::new();
        for folder in normalize_folder_list(folders) {
            if let Some(letter) = self.covered_drive(&folder) {
                skipped.push(format!(
                    "{} is already indexed with {letter}:",
                    folder.display()
                ));
            } else if !folder.is_dir() {
                skipped.push(format!("{} is not a readable folder", folder.display()));
            } else {
                kept.push(folder);
            }
        }
        self.extra_folders = kept;
        self.extra_text = join_paths(&self.extra_folders);
        let units = extra_drives(&self.extra_folders);
        let count = units.len();
        self.indexer.start(units, self.max_age(), true);
        self.publish_index();
        self.submit_search();
        if skipped.is_empty() {
            self.set_status(format!("Indexing {count} additional folder(s)."));
        } else {
            self.set_status(format!(
                "Indexing {count} additional folder(s); skipped: {}",
                skipped.join("; ")
            ));
        }
    }

    /// Starts the elevated NTFS helper (UAC prompt) on a background thread. The window keeps
    /// running without administrator rights (FC-18); NTFS drives are re-indexed once it is up.
    fn start_fast_indexing(&mut self, ctx: &egui::Context) {
        if self.helper_start.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("start NTFS helper".into())
            .spawn(move || {
                let _ = tx.send(MftHelper::launch());
                repaint.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.helper_start = Some(rx);
                self.set_status("Starting the NTFS helper…");
            }
            Err(e) => self.set_status(format!("Could not start the NTFS helper: {e}")),
        }
    }

    fn poll_helper_start(&mut self) {
        let Some(rx) = &self.helper_start else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err(std::io::Error::other("the start thread stopped"))
            }
        };
        self.helper_start = None;
        match result {
            Ok(helper) => {
                self.indexer.set_mft_helper(helper);
                let drives = self.included_drives();
                self.indexer.start(drives, self.max_age(), true);
                self.set_status("Fast NTFS indexing is on: re-indexing NTFS drives…");
            }
            Err(e) => self.set_status(format!("Fast NTFS indexing is not available: {e}")),
        }
    }

    /// Starts saving the edit buffer on a worker thread, so the window stays responsive while
    /// the file is checked, backed up, written and flushed (FC-13). `then` runs once the save
    /// succeeds (switching to another result, or closing).
    fn save_edit(&mut self, force: bool, then: Option<Pending>, ctx: &egui::Context) {
        if self.saving.is_some() {
            self.set_status("Still saving…");
            return;
        }
        let Some(p) = self.preview.as_ref() else {
            return;
        };
        let job = p.save_job(force);
        let (tx, rx) = std::sync::mpsc::channel();
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("save".into())
            .spawn(move || {
                let _ = tx.send(job.run());
                repaint.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.saving = Some(Saving { done: rx, then });
                self.set_status("Saving…");
            }
            Err(e) => self.set_status(format!("Save failed: {e}")),
        }
    }

    /// Applies a finished save, then continues with whatever waited for it.
    fn poll_save(&mut self, ctx: &egui::Context) {
        let Some(saving) = &self.saving else { return };
        let done = match saving.done.try_recv() {
            Ok(done) => done,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.saving = None;
                self.quitting = false;
                self.set_status("Save failed: the save thread stopped");
                return;
            }
        };
        let then = self.saving.take().and_then(|s| s.then);
        let file_name = |path: &std::path::Path| {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let (name, result, dirty) = match self.preview.as_mut() {
            Some(p) => {
                let name = file_name(&p.path);
                let result = p.finish_save(done);
                (name, result, p.dirty)
            }
            // The preview went away while saving. The save still happened (or failed), and
            // whatever waited for it still has to go on.
            None => {
                let (path, result) = done.into_outcome();
                (file_name(&path), result, false)
            }
        };
        match result {
            Ok(()) => {
                self.set_status(format!("Saved {name}"));
                match then {
                    // Typed while saving: ask again rather than drop those edits.
                    Some(next) if dirty => self.pending = Some(next),
                    Some(Pending::Select { lower_name, path }) => {
                        self.preview = None;
                        self.select_pending(&lower_name, &path);
                    }
                    Some(Pending::Close) => self.close_window(ctx),
                    None => {}
                }
            }
            Err(SaveError::Conflict(kind)) => {
                self.quitting = false;
                let choose = if self.preview.is_some() {
                    " Choose Overwrite or Reload."
                } else {
                    ""
                };
                self.set_status(format!("Not saved. {}{choose}", kind.describe()));
            }
            Err(SaveError::Io(e)) => {
                self.quitting = false;
                self.set_status(format!("Save failed: {e}"));
            }
        }
    }

    // ── Keyboard ──

    fn handle_keys(&mut self, ctx: &egui::Context) {
        // Settings and Help keep egui's Tab order between their own fields.
        if !self.show_settings && !self.show_help {
            match take_tab(ctx) {
                Some(TabMove::ToResults) => {
                    if self.selected_row.is_none() {
                        self.request_select(0);
                    }
                }
                Some(TabMove::ToSearchBox) => {
                    select_all_text(ctx, egui::Id::unique(SEARCH_BOX_ID), &self.query)
                }
                None => {}
            }
        }
        let focused = ctx.memory(|m| m.focused());
        let search_focused = focused == Some(egui::Id::unique(SEARCH_BOX_ID));
        let editing_text = ctx.text_edit_focused()
            && focused.is_some_and(|id| {
                id != egui::Id::unique(SEARCH_BOX_ID)
                    && id != egui::Id::unique(CONTENT_BOX_ID)
                    && id != egui::Id::unique(PREVIEW_TEXT_ID)
            });
        // Settings, Help and the ribbon's dialogs take Enter and the arrows for their own controls.
        let dialog_open =
            self.show_settings || self.show_help || self.show_keymap || self.any_dialog_open();
        let mut nav: isize = 0;
        let mut jump: Option<bool> = None; // Some(true) = end, Some(false) = start
        let mut action = None;
        let mut select_all = false;
        let (mut f1, mut f2, mut f5, mut find, mut save, mut esc) =
            (false, false, false, false, false, false);
        let (mut keymap, mut settings_shortcut) = (false, false);
        let page = self.visible_rows.max(1) as isize;

        ctx.input_mut(|i| {
            f1 = i.consume_key(Modifiers::NONE, Key::F1);
            f2 = i.consume_key(Modifiers::NONE, Key::F2);
            f5 = i.consume_key(Modifiers::NONE, Key::F5);
            find = i.consume_key(Modifiers::COMMAND, Key::F);
            save = i.consume_key(Modifiers::COMMAND, Key::S);
            keymap = i.consume_key(Modifiers::COMMAND, Key::Slash)
                || (!search_focused
                    && !editing_text
                    && (i.consume_key(Modifiers::NONE, Key::Questionmark)
                        || i.consume_key(Modifiers::SHIFT, Key::Questionmark)));
            settings_shortcut = i.consume_key(Modifiers::COMMAND, Key::Comma);
            if editing_text {
                return;
            }
            esc = i.consume_key(Modifiers::NONE, Key::Escape);
            if dialog_open {
                return;
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                nav = 1;
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                nav = -1;
            }
            if i.consume_key(Modifiers::NONE, Key::PageDown) {
                nav = page;
            }
            if i.consume_key(Modifiers::NONE, Key::PageUp) {
                nav = -page;
            }
            if i.consume_key(Modifiers::COMMAND, Key::Home) {
                jump = Some(false);
            }
            if i.consume_key(Modifiers::COMMAND, Key::End) {
                jump = Some(true);
            }
            if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C) {
                action = Some(RowAction::CopyPath);
            } else if i.consume_key(Modifiers::COMMAND, Key::Enter) {
                action = Some(RowAction::Reveal);
            } else if i.consume_key(Modifiers::ALT, Key::Enter) {
                action = Some(RowAction::Properties);
            } else if i.consume_key(Modifiers::NONE, Key::Enter) {
                action = Some(RowAction::Open);
            } else if i.consume_key(Modifiers::COMMAND, Key::E) {
                action = Some(RowAction::EditExternal);
            } else if i.consume_key(Modifiers::NONE, Key::F4) {
                action = Some(RowAction::EditInline);
            } else if i.consume_key(Modifiers::NONE, Key::Delete) {
                action = Some(RowAction::Delete);
            }
            select_all = i.consume_key(Modifiers::COMMAND, Key::A);
        });

        if f1 {
            self.show_help = !self.show_help;
            if self.show_help {
                self.show_keymap = false;
            }
        }
        if keymap {
            self.show_keymap = !self.show_keymap;
            if self.show_keymap {
                self.show_help = false;
            }
        }
        if settings_shortcut {
            self.show_settings = true;
            self.show_help = false;
            self.show_keymap = false;
        }
        // Hiding the pane mid-edit would take Save and Discard away with it.
        if f2 && !self.preview.as_ref().is_some_and(|p| p.editing) {
            self.show_preview = !self.show_preview;
            self.load_preview();
        }
        if f5 {
            self.rescan();
        }
        if find {
            self.focus_search = true;
        }
        if save && self.preview.as_ref().is_some_and(|p| p.editing) {
            self.save_edit(false, None, ctx);
        }
        if esc {
            if self.any_dialog_open() {
                self.close_dialogs();
            } else if self.show_keymap {
                self.show_keymap = false;
            } else if self.show_help || self.show_settings {
                self.show_help = false;
                if self.show_settings {
                    self.cancel_settings(ctx);
                }
            } else if !self.content_query.is_empty() {
                self.content_query.clear();
                self.content.clear();
                self.content_due = None;
            } else if !self.query.is_empty() {
                self.query.clear();
                self.submit_search();
            }
            self.focus_search = true;
        }
        if select_all {
            self.select_all_rows();
        }

        let len = self.hits.len();
        if len > 0 {
            if nav != 0 {
                let target = match self.focused_row() {
                    Some(r) => (r as isize + nav).clamp(0, len as isize - 1) as usize,
                    None => 0,
                };
                self.request_select(target);
            }
            match jump {
                Some(true) => self.request_select(len - 1),
                Some(false) => self.request_select(0),
                None => {}
            }
        }
        if let Some(a) = action {
            if self.selected.is_none() && len > 0 && matches!(a, RowAction::Open) {
                self.request_select(0);
            }
            self.run_action(a, ctx);
        }
    }

    // ── Panels ──

    // ── Ribbon ──

    fn ribbon(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut picked_theme = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        // The top-level menu as a tab strip: the File menu is an accent-filled tab, the task
        // tabs sit beside it with real padding and spacing, and the right-hand controls stay
        // inside the strip. Its background is the tab bar colour; the active tab takes the
        // ribbon surface colour and opens onto the commands below it.
        egui::Frame::new()
            .fill(theme::panel())
            .inner_margin(egui::Margin {
                left: 10,
                right: 10,
                top: 4,
                bottom: 0,
            })
            .show(ui, |ui| {
                let compact = header_compact(ui.available_width());
                let reserve = if compact { 210.0 } else { 300.0 };
                let left = (ui.available_width() - reserve).max(200.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.allocate_ui_with_layout(
                        egui::vec2(left, ribbon::TAB_HEIGHT),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            app_mark(ui, &self.logo);
                            ui.add_space(6.0);
                            ribbon::menu_tab(ui, "File", |ui| self.file_menu(ui, ctx));
                            ui.add_space(4.0);
                            ribbon::tabs(ui, &mut self.tab);
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.spacing_mut().button_padding = egui::vec2(10.0, 3.0);
                        if ui.button("Settings").clicked() {
                            self.show_settings = true;
                            self.show_help = false;
                            self.show_keymap = false;
                        }
                        let shortcuts = if compact { "?" } else { "Shortcuts" };
                        if ui
                            .button(shortcuts)
                            .on_hover_text("Show the keyboard map (?)")
                            .clicked()
                        {
                            self.show_keymap = true;
                            self.show_help = false;
                        }
                        ui.menu_button("Theme", |ui| {
                            for mode in ThemeMode::ALL {
                                if ui
                                    .selectable_label(self.theme == mode, mode.label())
                                    .clicked()
                                {
                                    picked_theme = Some(mode);
                                    ui.close();
                                }
                            }
                        });
                    });
                });
            });
        if let Some(mode) = picked_theme {
            self.choose_theme(ctx, mode);
        }
        let body = egui::Frame::new()
            .fill(theme::bg())
            .inner_margin(egui::Margin {
                left: 10,
                right: 10,
                top: 4,
                bottom: 4,
            })
            .show(ui, |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("ribbon")
                    .max_height(94.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            match self.tab {
                                Tab::Home => self.ribbon_home(ui, ctx),
                                Tab::Operations => self.ribbon_operations(ui, ctx),
                                Tab::View => self.ribbon_view(ui, ctx),
                                Tab::Options => self.ribbon_options(ui, ctx),
                            }
                        });
                    });
            });
        // A crisp line separates the ribbon surface from the search area below.
        let rect = body.response.rect;
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, theme::grid()),
        );
    }

    fn file_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if ui.button("Add directory…").clicked() {
            self.add_folder = Some(TextDialog::new(
                "Add directory",
                "Folder to index (with everything inside it):",
                r"C:\Users\me\Documents\projects",
                "",
            ));
            ui.close();
        }
        if ui
            .add(egui::Button::new("Refresh").shortcut_text("F5"))
            .clicked()
        {
            self.rescan();
            ui.close();
        }
        if ui.button("New instance").clicked() {
            if let Err(e) = actions::new_instance() {
                self.set_status(format!("Failed: {e}"));
            }
            ui.close();
        }
        ui.separator();
        if ui.button("Export…").clicked() {
            self.export_dialog = Some(dialogs::export_dialog());
            ui.close();
        }
        if ui.button("Print list").clicked() {
            self.print_results(ctx);
            ui.close();
        }
        ui.separator();
        if cfg!(windows)
            && !self.indexer.fast_indexing()
            && ui
                .add_enabled(
                    self.helper_start.is_none(),
                    egui::Button::new("Fast NTFS indexing (asks for administrator rights)"),
                )
                .clicked()
        {
            self.start_fast_indexing(ctx);
            ui.close();
        }
        if ui
            .add(egui::Button::new("Settings").shortcut_text("Ctrl+,"))
            .clicked()
        {
            self.show_settings = true;
            ui.close();
        }
        if ui
            .add(egui::Button::new("Help").shortcut_text("F1"))
            .clicked()
        {
            self.show_help = true;
            ui.close();
        }
        ui.separator();
        if ui.button("Exit").clicked() {
            self.quit(ctx);
        }
    }

    fn ribbon_home(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ribbon::group(ui, "File filters", |ui| {
            if ribbon::toggle(
                ui,
                Icon::Document,
                "Include files",
                self.include_files,
                true,
                "Show files in the results",
            ) {
                self.include_files = !self.include_files;
                if !self.include_files && !self.include_folders {
                    self.include_folders = true;
                }
                self.submit_search();
            }
            if ribbon::toggle(
                ui,
                Icon::Folder,
                "Include folders",
                self.include_folders,
                true,
                "Show folders in the results",
            ) {
                self.include_folders = !self.include_folders;
                if !self.include_files && !self.include_folders {
                    self.include_files = true;
                }
                self.submit_search();
            }
            if ribbon::button(
                ui,
                Icon::Filter,
                "File types",
                true,
                "Keep only the file types you pick",
            ) {
                self.file_types = Some(FileTypesDialog::new(&self.type_filters));
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Search", |ui| {
            if ribbon::button(
                ui,
                Icon::Content,
                "Content",
                true,
                "Search inside the files of the current results",
            ) {
                self.focus_content = true;
                self.right_tab = RightTab::Content;
                if !self.show_preview {
                    self.show_preview = true;
                }
            }
            if ribbon::button(
                ui,
                Icon::Refresh,
                "Rescan",
                true,
                "Re-index everything (F5)",
            ) {
                self.rescan();
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Date filters", |ui| {
            let picked = ribbon::menu_button(
                ui,
                Icon::Calendar,
                "Date modified",
                "Add a last-modified filter to the search",
                |ui| {
                    let mut picked = None;
                    for (label, term) in DATE_TERMS {
                        if ui.button(*label).clicked() {
                            picked = Some(*term);
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Clear date filters").clicked() {
                        picked = Some("");
                        ui.close();
                    }
                    picked
                },
            )
            .flatten();
            if let Some(term) = picked {
                if term.is_empty() {
                    self.remove_query_prefix(&["dm:", "modified:", "datemodified:"]);
                    self.submit_search();
                } else {
                    self.add_query_term(term);
                }
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Size filters", |ui| {
            let picked = ribbon::menu_button(
                ui,
                Icon::Size,
                "File size",
                "Add a size filter to the search",
                |ui| {
                    let mut picked = None;
                    for (label, term) in SIZE_TERMS {
                        if ui.button(*label).clicked() {
                            picked = Some(*term);
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Clear size filters").clicked() {
                        picked = Some("");
                        ui.close();
                    }
                    picked
                },
            )
            .flatten();
            if let Some(term) = picked {
                if term.is_empty() {
                    self.remove_query_prefix(&["size:"]);
                    self.submit_search();
                } else {
                    self.add_query_term(term);
                }
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Result list", |ui| {
            let editing = self.preview.as_ref().is_some_and(|p| p.editing);
            if ribbon::toggle(
                ui,
                Icon::Panel,
                "Preview pane",
                self.show_preview,
                !editing,
                "Show the preview pane (F2)",
            ) {
                self.show_preview = !self.show_preview;
                if self.show_preview {
                    self.right_tab = RightTab::Preview;
                    self.load_preview();
                }
            }
            self.sort_button(ui);
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "My searches", |ui| {
            let picked =
                ribbon::menu_button(ui, Icon::Star, "My searches", "Load a saved search", |ui| {
                    if self.saved_searches.is_empty() {
                        ui.weak("No saved searches yet.");
                        return None;
                    }
                    let mut picked = None;
                    for (name, query) in self.saved_searches.clone() {
                        if ui
                            .add(egui::Button::new(format!("{name}   ·   {query}")))
                            .clicked()
                        {
                            picked = Some((name, query));
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Forget all saved searches").clicked() {
                        picked = Some((String::new(), String::new()));
                        ui.close();
                    }
                    picked
                })
                .flatten();
            if let Some((name, query)) = picked {
                if name.is_empty() {
                    self.saved_searches.clear();
                    self.set_status("Forgot every saved search");
                } else {
                    self.load_saved_search(&query);
                    self.set_status(format!("Loaded “{name}”"));
                }
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Tools", |ui| {
            if ribbon::button(
                ui,
                Icon::Gear,
                "Settings",
                true,
                "Drives, folders, themes, quick search and the index cache",
            ) {
                self.show_settings = true;
            }
            if ribbon::button(
                ui,
                Icon::Question,
                "Central index",
                true,
                "How the index is built and where it is cached",
            ) {
                self.show_help = true;
            }
        });
        let _ = ctx;
    }

    fn ribbon_operations(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let has = self.selected_row.is_some() || self.selected_count > 0;
        let selected = self.selected_count;
        ribbon::group(ui, "Open", |ui| {
            if ribbon::button(
                ui,
                Icon::Open,
                "Open",
                has,
                "Open the selected item (Enter)",
            ) {
                self.run_action(RowAction::Open, ctx);
            }
            if ribbon::button(
                ui,
                Icon::Folder,
                "Open file location",
                has && cfg!(windows),
                "Show the item in its folder (Ctrl+Enter)",
            ) {
                self.run_action(RowAction::Reveal, ctx);
            }
            if ribbon::button(
                ui,
                Icon::Panel,
                "Properties",
                has && cfg!(windows),
                "Windows file properties (Alt+Enter)",
            ) {
                self.run_action(RowAction::Properties, ctx);
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Clipboard", |ui| {
            if ribbon::button(
                ui,
                Icon::Copy,
                "Copy path",
                has,
                "Copy the full path of every selected file (Ctrl+Shift+C)",
            ) {
                self.run_action(RowAction::CopyPath, ctx);
            }
            if ribbon::button(ui, Icon::Copy, "Copy name", has, "Copy the file name") {
                self.run_action(RowAction::CopyName, ctx);
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Organize", |ui| {
            if ribbon::button(
                ui,
                Icon::Delete,
                "Delete",
                has,
                "Delete the selected items after one confirmation (Del)",
            ) {
                self.run_action(RowAction::Delete, ctx);
            }
            if ribbon::button(
                ui,
                Icon::Rename,
                "Bulk rename",
                has,
                "Find and replace text in the names of the selected files",
            ) {
                self.run_action(RowAction::Rename, ctx);
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Select", |ui| {
            let any = !self.hits.is_empty();
            if ribbon::button(
                ui,
                Icon::SelectAll,
                "Select all",
                any,
                "Select every result (Ctrl+A)",
            ) {
                self.select_all_rows();
            }
            if ribbon::button(
                ui,
                Icon::SelectNone,
                "Select none",
                selected > 0,
                "Clear the selection",
            ) {
                self.select_no_rows();
            }
            if ribbon::button(
                ui,
                Icon::SelectAll,
                "Invert selection",
                any,
                "Select what is not selected",
            ) {
                self.invert_selection();
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Export", |ui| {
            if ribbon::button(
                ui,
                Icon::Export,
                "Export",
                !self.hits.is_empty(),
                "Write the current results as CSV",
            ) {
                self.export_dialog = Some(dialogs::export_dialog());
            }
            if ribbon::button(
                ui,
                Icon::Print,
                "Print list",
                !self.hits.is_empty(),
                "Open a printable page of the current results",
            ) {
                self.print_results(ctx);
            }
        });
        if selected > 0 {
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!("{selected} selected"))
                    .color(theme::muted())
                    .size(11.0),
            );
        }
    }

    fn ribbon_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ribbon::group(ui, "Unit", |ui| {
            if ribbon::toggle(
                ui,
                Icon::Size,
                "Automatic unit",
                self.auto_unit,
                true,
                "Show sizes as KB, MB and GB instead of bytes",
            ) {
                self.auto_unit = !self.auto_unit;
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Date and time", |ui| {
            let picked = ribbon::menu_button(
                ui,
                Icon::Calendar,
                "Date format",
                "How last-modified times are written",
                |ui| {
                    let mut picked = None;
                    for format in TimeFormat::ALL {
                        if ui
                            .selectable_label(self.time_format == format, format.label())
                            .clicked()
                        {
                            picked = Some(format);
                            ui.close();
                        }
                    }
                    picked
                },
            )
            .flatten();
            if let Some(format) = picked {
                self.time_format = format;
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Font size", |ui| {
            let picked = ribbon::menu_button(
                ui,
                Icon::Size,
                "Font size",
                "Scale the whole window",
                |ui| {
                    let mut picked = None;
                    for percent in [90, 100, 110, 125, 150] {
                        let current = (ctx.zoom_factor() * 100.0).round() as i32;
                        if ui
                            .selectable_label(current == percent, format!("{percent}%"))
                            .clicked()
                        {
                            picked = Some(percent);
                            ui.close();
                        }
                    }
                    picked
                },
            )
            .flatten();
            if let Some(percent) = picked {
                ctx.set_zoom_factor(percent as f32 / 100.0);
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Visible columns", |ui| {
            let _ = ribbon::menu_button(
                ui,
                Icon::Panel,
                "Visible columns",
                "Choose the columns of the result list",
                |ui| {
                    let mut columns = self.columns;
                    for (group, kinds) in ColumnKind::GROUPS {
                        ui.label(RichText::new(group).small().color(theme::muted()));
                        for &kind in kinds {
                            let mut on = columns.shows(kind);
                            if ui.checkbox(&mut on, kind.label()).changed() {
                                columns.set(kind, on);
                            }
                        }
                        ui.add_space(3.0);
                    }
                    if ColumnKind::ALL.iter().all(|kind| !columns.shows(*kind)) {
                        columns.set(ColumnKind::Name, true);
                    }
                    self.columns = columns;
                    ui.separator();
                    if ui
                        .button("Reset columns")
                        .on_hover_text("Show the default columns in their default order")
                        .clicked()
                    {
                        self.columns = Columns::default();
                        self.column_order = ColumnKind::ALL.to_vec();
                        ui.close();
                    }
                },
            );
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Show or hide", |ui| {
            let editing = self.preview.as_ref().is_some_and(|p| p.editing);
            if ribbon::toggle(
                ui,
                Icon::Panel,
                "Preview pane",
                self.show_preview && self.right_tab == RightTab::Preview,
                !editing,
                "Show the file preview (F2)",
            ) {
                if self.show_preview && self.right_tab == RightTab::Preview {
                    self.show_preview = false;
                } else {
                    self.show_preview = true;
                    self.right_tab = RightTab::Preview;
                    self.load_preview();
                }
            }
            if ribbon::toggle(
                ui,
                Icon::Content,
                "Content results",
                self.show_preview && self.right_tab == RightTab::Content,
                true,
                "Show the content-search pane",
            ) {
                self.show_preview = true;
                self.right_tab = RightTab::Content;
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Sort", |ui| {
            if ribbon::button(
                ui,
                Icon::Ascending,
                "Ascending",
                true,
                "Sort in ascending order",
            ) {
                self.sort.descending = false;
                self.submit_search();
            }
            if ribbon::button(
                ui,
                Icon::Descending,
                "Descending",
                true,
                "Sort in descending order",
            ) {
                self.sort.descending = true;
                self.submit_search();
            }
        });
    }

    fn ribbon_options(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ribbon::group(ui, "Application", |ui| {
            if ribbon::button(
                ui,
                Icon::Text,
                "Language",
                true,
                "H-DesktopSearch is available in English only",
            ) {
                self.set_status("English is the only language in this build");
            }
            if ribbon::button(
                ui,
                Icon::Gear,
                "Miscellaneous",
                true,
                "Drives, folders, themes, quick search and the index cache",
            ) {
                self.show_settings = true;
            }
            if ribbon::button(
                ui,
                Icon::Admin,
                "Start as administrator",
                cfg!(windows) && !self.indexer.elevated,
                "Restart with administrator rights (fast NTFS indexing)",
            ) {
                match actions::start_as_administrator() {
                    Ok(()) => self.quit(ctx),
                    Err(e) => self.set_status(format!("Could not start as administrator: {e}")),
                }
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Filter options", |ui| {
            if ribbon::button(
                ui,
                Icon::Filter,
                "File types",
                true,
                "Choose which file types the results keep",
            ) {
                self.file_types = Some(FileTypesDialog::new(&self.type_filters));
            }
            if ribbon::button(
                ui,
                Icon::Filter,
                "Exclude filter",
                true,
                "Folders left out of the index",
            ) {
                self.show_settings = true;
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Content search", |ui| {
            if ribbon::button(
                ui,
                Icon::Content,
                "Configure content search",
                true,
                "File size and per-file match limits",
            ) {
                self.content_settings = Some(ContentSettingsDialog::new(
                    self.content_options.max_file_bytes / (1024 * 1024),
                    self.content_options.max_matches,
                ));
            }
        });
        ribbon::group_gap(ui);
        ribbon::group(ui, "Help", |ui| {
            if ribbon::button(
                ui,
                Icon::Question,
                "Learn about the index",
                true,
                "Search syntax, shortcuts and how indexing works",
            ) {
                self.show_help = true;
            }
            if ribbon::button(
                ui,
                Icon::Question,
                "Keyboard map",
                true,
                "Every shortcut (?)",
            ) {
                self.show_keymap = true;
            }
        });
        let _ = ctx;
    }

    /// The sort menu, shared by the Home, View and result-table controls.
    fn sort_button(&mut self, ui: &mut egui::Ui) {
        let picked = ribbon::menu_button(
            ui,
            Icon::Sort,
            "Sort by",
            "Choose the order of the results",
            |ui| {
                let mut picked: Option<Sort> = None;
                for key in [
                    SortKey::Name,
                    SortKey::Path,
                    SortKey::Size,
                    SortKey::Modified,
                    SortKey::Extension,
                    SortKey::Attributes,
                    SortKey::Kind,
                    SortKey::Owner,
                    SortKey::Accessed,
                    SortKey::Created,
                    SortKey::Tags,
                    SortKey::Checksum,
                    SortKey::Permissions,
                ] {
                    if ui
                        .selectable_label(self.sort.key == key, sort_label(key))
                        .clicked()
                    {
                        picked = Some(Sort {
                            key,
                            descending: self.sort.descending,
                        });
                        ui.close();
                    }
                }
                ui.separator();
                if ui
                    .selectable_label(!self.sort.descending, "Ascending")
                    .clicked()
                {
                    picked = Some(Sort {
                        key: self.sort.key,
                        descending: false,
                    });
                    ui.close();
                }
                if ui
                    .selectable_label(self.sort.descending, "Descending")
                    .clicked()
                {
                    picked = Some(Sort {
                        key: self.sort.key,
                        descending: true,
                    });
                    ui.close();
                }
                ui.separator();
                if ui.button("Reset sort (Name, A to Z)").clicked() {
                    picked = Some(Sort::default());
                    ui.close();
                }
                picked
            },
        )
        .flatten();
        if let Some(sort) = picked {
            self.sort = sort;
            self.submit_search();
        }
    }

    /// Removes the generated filter terms that start with one of `prefixes`.
    fn remove_query_prefix(&mut self, prefixes: &[&str]) {
        let kept: Vec<&str> = self
            .query
            .split_whitespace()
            .filter(|term| {
                let lower = term.to_ascii_lowercase();
                !prefixes.iter().any(|prefix| lower.starts_with(prefix))
            })
            .collect();
        self.query = kept.join(" ");
    }

    fn choose_theme(&mut self, ctx: &egui::Context, mode: ThemeMode) {
        self.theme = mode;
        theme::set_mode(mode);
        theme::apply_visuals(ctx);
        ctx.request_repaint();
        self.set_status(format!("Theme: {}", mode.label()));
    }

    fn search_bar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        // The name search: a framed box that holds the magnifier, the field and its matching
        // toggles, so the row reads as one control instead of loose parts.
        ui.horizontal(|ui| {
            egui::Frame::new()
                .fill(theme::input())
                .stroke(Stroke::new(1.0, theme::grid()))
                .corner_radius(3)
                .inner_margin(egui::Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (magnifier, _) = ui
                            .allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                        icons::paint(ui.painter(), magnifier, Icon::Search, theme::accent());
                        let toggles =
                            3.0 * 26.0 + 22.0 + 5.0 * ui.spacing().item_spacing.x;
                        let width = (ui.available_width() - toggles).max(120.0);
                        let response = ui.add_sized(
                            [width, 24.0],
                            egui::TextEdit::singleline(&mut self.query)
                                .id(egui::Id::unique(SEARCH_BOX_ID))
                                .frame(egui::Frame::NONE)
                                .hint_text(
                                    "Search everything.   e.g.  report ext:pdf   *.rs   size:>100mb   dm:today   folder:src",
                                )
                                .font(egui::TextStyle::Body)
                                .align(egui::Align2::LEFT_CENTER),
                        );
                        if self.focus_search {
                            response.request_focus();
                            self.focus_search = false;
                        }
                        let text_changed = response.changed();
                        let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter))
                            && (response.has_focus() || response.lost_focus());
                        let lost_focus = response.lost_focus();
                        let mut toggles_changed = false;
                        // Saving a search belongs beside the search it saves, not at the far
                        // end of the ribbon.
                        let (save_rect, save) = ui
                            .allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
                        let save_color = if self.query.trim().is_empty() {
                            theme::faint()
                        } else {
                            theme::accent()
                        };
                        icons::paint(ui.painter(), save_rect.shrink(3.0), Icon::Star, save_color);
                        let save = save.on_hover_text("Save this search");
                        if save.clicked() && !self.query.trim().is_empty() {
                            self.save_search = Some(TextDialog::new(
                                "Save search",
                                "Name of this search:",
                                "e.g. Invoices",
                                "",
                            ));
                        }
                        let mut toggle = |on: &mut bool, label: &str, tip: &str| {
                            let response = ui
                                .add(
                                    egui::Button::new(RichText::new(label).monospace())
                                        .selected(*on)
                                        .min_size(egui::vec2(26.0, 22.0)),
                                )
                                .on_hover_text(tip);
                            if response.clicked() {
                                *on = !*on;
                                toggles_changed = true;
                            }
                        };
                        toggle(&mut self.options.regex, ".*", "Regular expression");
                        toggle(&mut self.options.match_path, "\\", "Match the whole path");
                        toggle(&mut self.options.match_case, "Aa", "Match case");
                        if toggles_changed
                            || (text_changed && self.search_as_you_type_enabled())
                            || enter_pressed
                        {
                            self.options_changed();
                        }
                        if enter_pressed || lost_focus {
                            self.remember_search();
                        }
                    });
                });
        });
        // Content search reads the files of the results above; it is a field of the same shape.
        ui.horizontal(|ui| {
            egui::Frame::new()
                .fill(theme::input())
                .stroke(Stroke::new(1.0, theme::grid()))
                .corner_radius(3)
                .inner_margin(egui::Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (content_icon, _) =
                            ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                        icons::paint(ui.painter(), content_icon, Icon::Search, theme::muted());
                        let width = (ui.available_width() - 170.0).max(160.0);
                        let response = ui.add_sized(
                            [width, 24.0],
                            egui::TextEdit::singleline(&mut self.content_query)
                                .id(egui::Id::unique(CONTENT_BOX_ID))
                                .frame(egui::Frame::NONE)
                                .hint_text("Search for file content")
                                .font(egui::TextStyle::Body)
                                .align(egui::Align2::LEFT_CENTER),
                        );
                        if self.focus_content {
                            response.request_focus();
                            self.focus_content = false;
                        }
                        if response.changed() {
                            if self.content_query.trim().is_empty() {
                                self.content.clear();
                                self.content_due = None;
                            } else {
                                self.show_preview = true;
                                self.right_tab = RightTab::Content;
                                self.schedule_content();
                            }
                        }
                        if self.content.running {
                            ui.spinner();
                            ui.weak(format!(
                                "{} of {} files",
                                group_digits(self.content.scanned),
                                group_digits(self.content.total)
                            ));
                        } else if !self.content.query.is_empty() {
                            ui.weak(format!(
                                "{} files - {} lines",
                                group_digits(self.content.matched_files),
                                group_digits(self.content.matched_lines)
                            ));
                        } else {
                            ui.weak(format!("in {} results", group_digits(self.hits.len())));
                        }
                    });
                });
        });
        if let Some(err) = &self.content.error {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("Content search: {err}"),
            );
        }
        // The category tabs under the search boxes, like the reference's icon strip.
        self.category_tabs(ui);
        // What the results are filtered to, like the reference's filter chips.
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Filters:").color(theme::muted()));
            self.filter_chips(ui);
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Search in:").color(theme::muted()));
            ui.add_enabled_ui(false, |ui| {
                let mut suggested = true;
                ui.checkbox(&mut suggested, "Suggested paths")
                    .on_disabled_hover_text(
                        "The search always covers every indexed drive and folder; manage them in Settings.",
                    );
            });
            if ui
                .button("+ Add search path")
                .on_hover_text("Index another folder")
                .clicked()
            {
                self.add_folder = Some(TextDialog::new(
                    "Add directory",
                    "Folder to index (with everything inside it):",
                    r"C:\Users\me\Documents\projects",
                    "",
                ));
            }
            if let Some(err) = &self.search_error {
                ui.colored_label(ui.visuals().error_fg_color, format!("Error: {err}"));
            }
        });
        ui.add_space(4.0);
    }

    fn options_changed(&mut self) {
        self.content_options.match_case = self.options.match_case;
        self.content_options.regex = self.options.regex;
        self.submit_search();
        if !self.content_query.trim().is_empty() {
            self.schedule_content();
        }
    }

    /// The icon-and-count category tabs under the search boxes.
    fn category_tabs(&mut self, ui: &mut egui::Ui) {
        let mut picked: Option<CategoryTab> = None;
        let mut refine_toggled = false;
        let mut reset = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (index, tab) in CategoryTab::ALL.into_iter().enumerate() {
                if tab != CategoryTab::All && self.categories_to_display & tab.display_bit() == 0 {
                    continue;
                }
                let selected = self.active_category == tab;
                let count = self.category_counts[index];
                let font = egui::FontId::proportional(12.0);
                let label_galley = ui.painter().layout_no_wrap(
                    tab.label().to_owned(),
                    font.clone(),
                    theme::text(),
                );
                let count_text = (index == 0 || count > 0).then(|| group_digits(count));
                let count_width = count_text.as_ref().map_or(0.0, |text| {
                    ui.painter()
                        .layout_no_wrap(
                            text.clone(),
                            egui::FontId::proportional(11.0),
                            theme::muted(),
                        )
                        .size()
                        .x
                        + 7.0
                });
                let width = 30.0 + label_galley.size().x + count_width;
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(width, 28.0), egui::Sense::click());
                if selected {
                    ui.painter().rect_filled(rect, 3.0, theme::accent_dim());
                    ui.painter().rect_stroke(
                        rect,
                        3.0,
                        Stroke::new(1.0, theme::accent()),
                        egui::StrokeKind::Inside,
                    );
                } else if response.hovered() {
                    ui.painter().rect_filled(rect, 3.0, theme::widget_hover());
                }
                let icon_rect = egui::Rect::from_min_size(
                    egui::pos2(rect.left() + 6.0, rect.center().y - 8.0),
                    egui::vec2(16.0, 16.0),
                );
                icons::paint_colorful(ui.painter(), icon_rect, tab.icon());
                ui.painter().text(
                    egui::pos2(icon_rect.right() + 4.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    tab.label(),
                    font,
                    theme::text(),
                );
                if let Some(count_text) = count_text {
                    ui.painter().text(
                        egui::pos2(rect.right() - 6.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        count_text,
                        egui::FontId::proportional(11.0),
                        theme::muted(),
                    );
                }
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    picked = Some(tab);
                }
            }
            ui.separator();
            if ui
                .selectable_label(self.show_refine, "Refine")
                .on_hover_text("Show or hide the refinement pane")
                .clicked()
            {
                refine_toggled = true;
            }
            if ui
                .button("Reset")
                .on_hover_text("Clear the query, filters and refinements")
                .clicked()
            {
                reset = true;
            }
        });
        if let Some(tab) = picked
            && self.active_category != tab
        {
            self.active_category = tab;
            self.submit_search();
        }
        if refine_toggled {
            self.show_refine = !self.show_refine;
        }
        if reset {
            self.query.clear();
            self.type_filters.clear();
            self.include_files = true;
            self.include_folders = true;
            self.active_category = CategoryTab::All;
            for refinement in &mut self.refinements {
                refinement.date = 0;
                refinement.text.clear();
            }
            self.submit_search();
            self.focus_search = true;
        }
    }

    /// The collapsible left Refine pane.
    fn refine_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Refine");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .small_button("×")
                    .on_hover_text("Hide refinements")
                    .clicked()
                {
                    self.show_refine = false;
                }
            });
        });
        ui.separator();
        let mut changed = false;
        let mut remove = None;
        let mut add: Option<RefineKind> = None;
        for (index, refinement) in self.refinements.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                if refinement.kind.is_date() {
                    ui.label(
                        RichText::new(refinement.kind.label())
                            .small()
                            .color(theme::muted()),
                    );
                    egui::ComboBox::from_id_salt(("refine_date", index))
                        .selected_text(REFINE_DATES[refinement.date])
                        .width(132.0)
                        .show_ui(ui, |ui| {
                            for (choice, label) in REFINE_DATES.iter().enumerate() {
                                if ui
                                    .selectable_label(refinement.date == choice, *label)
                                    .clicked()
                                {
                                    refinement.date = choice;
                                    changed = true;
                                }
                            }
                        });
                } else {
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut refinement.text)
                            .hint_text(refinement.kind.label())
                            .desired_width(156.0),
                    );
                    if response.changed() {
                        changed = true;
                    }
                }
                if ui
                    .small_button("×")
                    .on_hover_text("Remove this refinement")
                    .clicked()
                {
                    remove = Some(index);
                }
            });
            ui.add_space(3.0);
        }
        if let Some(index) = remove {
            self.refinements.remove(index);
            changed = true;
        }
        ui.separator();
        let missing: Vec<RefineKind> = RefineKind::ALL
            .into_iter()
            .filter(|kind| !self.refinements.iter().any(|r| r.kind == *kind))
            .collect();
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("add_refinement")
                .selected_text("Add a refinement")
                .width(156.0)
                .show_ui(ui, |ui| {
                    for kind in &missing {
                        if ui.button(kind.label()).clicked() {
                            add = Some(*kind);
                            ui.close();
                        }
                    }
                    if missing.is_empty() {
                        ui.weak("All refinements are shown.");
                    }
                });
            if ui
                .button("+")
                .on_hover_text("Add the next refinement")
                .clicked()
                && let Some(kind) = missing.first()
            {
                add = Some(*kind);
            }
        });
        if let Some(kind) = add {
            self.refinements.push(Refinement {
                kind,
                date: 0,
                text: String::new(),
            });
        }
        if changed {
            self.submit_search();
        }
    }

    /// The removable chips under the search boxes.
    fn filter_chips(&mut self, ui: &mut egui::Ui) {
        let mut remove_files = false;
        let mut remove_folders = false;
        let mut removed_types: Vec<String> = Vec::new();
        if self.include_files {
            remove_files = chip(ui, "Files");
        } else if self.include_folders && self.type_filters.is_empty() {
            ui.weak("folders only");
        }
        if self.include_folders {
            remove_folders = chip(ui, "Folders");
        }
        for ext in &self.type_filters {
            if chip(ui, &ext.to_uppercase()) {
                removed_types.push(ext.clone());
            }
        }
        if self.type_filters.is_empty()
            && ui
                .button("+ type")
                .on_hover_text("Add a file-type filter")
                .clicked()
        {
            self.file_types = Some(FileTypesDialog::new(&self.type_filters));
        }
        let mut changed = false;
        if remove_files {
            self.include_files = false;
            if !self.include_folders {
                self.include_folders = true;
            }
            changed = true;
        }
        if remove_folders {
            self.include_folders = false;
            if !self.include_files {
                self.include_files = true;
            }
            changed = true;
        }
        if !removed_types.is_empty() {
            self.type_filters.retain(|ext| !removed_types.contains(ext));
            changed = true;
        }
        if changed {
            self.submit_search();
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            let count = self.hits.len();
            let unfiltered = self.query.trim().is_empty()
                && self.type_filters.is_empty()
                && self.include_files
                && self.include_folders;
            let mut text = if unfiltered {
                format!("{} objects", group_digits(count))
            } else {
                format!(
                    "{} file{} found",
                    group_digits(count),
                    if count == 1 { "" } else { "s" }
                )
            };
            if let Some(bytes) = self.shown_bytes
                && count > 0
            {
                text.push_str(&format!(" ({})", format_size(bytes)));
            }
            if !unfiltered {
                text.push_str(&format!(
                    " of {} objects",
                    group_digits(self.shown.total_entries())
                ));
            }
            if self.selected_count > 1 {
                text.push_str(&format!(
                    " · {} selected",
                    group_digits(self.selected_count)
                ));
            }
            ui.label(RichText::new(text).strong());
            if self.searching {
                ui.spinner();
                ui.weak("Searching…");
            } else if !self.hits.is_empty() || !self.query.is_empty() {
                ui.weak(format!("{:.0} ms", self.search_time.as_secs_f64() * 1000.0));
            }
            if let Some((msg, at)) = &self.status
                && at.elapsed() < STATUS_DURATION
            {
                ui.separator();
                ui.label(RichText::new(msg).color(ui.visuals().warn_fg_color));
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if cfg!(windows)
                    && !self.indexer.fast_indexing()
                    && ui
                        .add_enabled(self.helper_start.is_none(), egui::Button::new("Fast NTFS indexing").small())
                        .on_hover_text(
                            "Starts a small helper with administrator rights (one UAC prompt) that reads the NTFS master \
                             file table: indexing takes seconds instead of minutes. H-DesktopSearch itself keeps running without them.",
                        )
                        .clicked()
                {
                    self.start_fast_indexing(ctx);
                }
                let statuses: Vec<_> = self.indexer.status.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect();
                for s in statuses.iter().rev() {
                    drive_chip(ui, s);
                }
            });
        });
    }

    fn results_table(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // The results caption and the display-type picker (Standard / Detailed / Thumbnail).
        let mut new_view_mode = self.view_mode;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} item{} found",
                    group_digits(self.hits.len()),
                    if self.hits.len() == 1 { "" } else { "s" }
                ))
                .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                egui::ComboBox::from_id_salt("result_view_mode")
                    .selected_text(new_view_mode.label())
                    .width(100.0)
                    .show_ui(ui, |ui| {
                        for mode in ViewMode::ALL {
                            if ui
                                .selectable_label(new_view_mode == mode, mode.label())
                                .clicked()
                            {
                                new_view_mode = mode;
                            }
                        }
                    });
                ui.label(RichText::new("View:").color(theme::muted()));
            });
        });
        if new_view_mode != self.view_mode {
            self.view_mode = new_view_mode;
        }
        ui.add_space(2.0);
        if self.hits.is_empty() {
            let (title, hint, action) = if self.index.volumes.is_empty() && self.indexer.is_busy() {
                (
                    "Indexing…",
                    "Building the first index in the background.",
                    None,
                )
            } else if self.searching {
                ("Searching…", "Results update as you type.", None)
            } else if self.index.volumes.is_empty() {
                (
                    "Nothing indexed",
                    "Choose a drive or add a folder in Settings.",
                    Some("Open settings"),
                )
            } else if !self.query.trim().is_empty() || !self.type_filters.is_empty() {
                (
                    "No matches",
                    "Try a shorter term, another file type, or clear the search.",
                    Some("Clear search"),
                )
            } else {
                (
                    "No results",
                    "Start typing to search every indexed file and folder.",
                    None,
                )
            };
            let mut open_settings = false;
            let mut clear_search = false;
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.26).max(36.0));
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
                ui.painter()
                    .circle_filled(rect.center(), 28.0, theme::accent_dim());
                icons::paint(
                    ui.painter(),
                    rect.shrink(14.0),
                    Icon::Content,
                    theme::accent(),
                );
                ui.add_space(10.0);
                ui.label(RichText::new(title).heading().color(theme::text()));
                ui.label(RichText::new(hint).color(theme::muted()));
                if let Some(action) = action {
                    ui.add_space(10.0);
                    match action {
                        "Open settings" => {
                            if ui.button(action).clicked() {
                                open_settings = true;
                            }
                        }
                        _ => {
                            if ui.button(action).clicked() {
                                clear_search = true;
                            }
                        }
                    }
                }
            });
            if open_settings {
                self.show_settings = true;
            }
            if clear_search {
                self.query.clear();
                self.submit_search();
                self.focus_search = true;
            }
            return;
        }

        let columns = visible_columns(self.columns, &self.column_order);
        if self.view_mode == ViewMode::Thumbnail {
            self.results_grid(ui, ctx);
            return;
        }
        let row_height = ui.text_style_height(&egui::TextStyle::Body)
            + match self.view_mode {
                ViewMode::Detailed => 16.0,
                _ => 6.0,
            };
        self.visible_rows = ((ui.available_height() - 24.0) / row_height).max(1.0) as usize;
        let mut clicked: Option<(usize, Modifiers)> = None;
        let mut double_clicked: Option<usize> = None;
        let mut menu_action: Option<(usize, RowAction)> = None;
        let mut header_click: Option<SortKey> = None;
        // Read once, so a click anywhere in the row sees the same modifiers.
        let modifiers = ui.input(|i| i.modifiers);

        let weak = ui.visuals().weak_text_color();
        // The table fills the body it is given, so its columns are sized before it takes the UI.
        let widths = column_widths(&columns, ui.available_width());
        let mut dragging = self.dragging_column;
        let mut reorder: Option<(ColumnKind, ColumnKind)> = None;
        let mut table = TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .sense(egui::Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center))
            .min_scrolled_height(0.0);
        for (position, kind) in columns.iter().enumerate() {
            let least = kind.width().1;
            let column = Column::initial(widths[position]).at_least(least).clip(true);
            table = table.column(column);
        }
        if self.scroll_to_selected {
            if let Some(row) = self.selected_row {
                table = table.scroll_to_row(row, None);
            }
            self.scroll_to_selected = false;
        }

        let sort = self.sort;
        let need_checksum = columns.contains(&ColumnKind::Checksum);
        let needs_extras = columns.iter().any(|kind| {
            matches!(
                kind,
                ColumnKind::Owner
                    | ColumnKind::Tags
                    | ColumnKind::Checksum
                    | ColumnKind::Permissions
            )
        });
        table
            .header(
                if self.view_mode == ViewMode::Detailed {
                    28.0
                } else {
                    24.0
                },
                |mut header| {
                    for (position, kind) in columns.iter().enumerate() {
                        header.col(|ui| {
                            // A flat, ruled header band: the table reads as a grid rather than a
                            // floating list.
                            let cell = ui.max_rect();
                            ui.painter().rect_filled(cell, 0.0, theme::panel_2());
                            ui.painter().line_segment(
                                [cell.left_bottom(), cell.right_bottom()],
                                Stroke::new(1.0, theme::grid()),
                            );
                            if position + 1 < columns.len() {
                                ui.painter().line_segment(
                                    [cell.right_top(), cell.right_bottom()],
                                    Stroke::new(1.0, theme::grid()),
                                );
                            }
                            let key = kind.sort_key();
                            let hit = cell.shrink2(egui::vec2(3.0, 0.0));
                            let response = ui.interact(
                                hit,
                                ui.scope_id().with(("column_header", position)),
                                egui::Sense::click_and_drag(),
                            );
                            if ui.input(|i| i.pointer.any_released()) {
                                dragging = None;
                            }
                            if dragging == Some(*kind) {
                                ui.painter().rect_filled(hit, 2.0, theme::accent_dim());
                            } else if response.hovered() {
                                ui.painter().rect_filled(hit, 2.0, theme::widget_hover());
                            }
                            let text_color = if sort.key == key {
                                theme::accent()
                            } else {
                                theme::text()
                            };
                            ui.painter().text(
                                egui::pos2(hit.left() + 4.0, hit.center().y),
                                egui::Align2::LEFT_CENTER,
                                kind.label(),
                                egui::FontId::proportional(13.0),
                                text_color,
                            );
                            if sort.key == key {
                                let marker = egui::Rect::from_center_size(
                                    egui::pos2(hit.right() - 8.0, hit.center().y),
                                    egui::vec2(8.0, 8.0),
                                );
                                icons::paint_triangle(
                                    ui.painter(),
                                    marker,
                                    !sort.descending,
                                    theme::accent(),
                                );
                            }
                            if response.clicked() {
                                header_click = Some(key);
                            }
                            if response.drag_started() {
                                dragging = Some(*kind);
                            }
                            if response.drag_stopped() {
                                dragging = None;
                            }
                            if let Some(source) = dragging
                                && source != *kind
                                && ui.input(|i| {
                                    i.pointer.any_down()
                                        && i.pointer
                                            .interact_pos()
                                            .is_some_and(|pointer| hit.contains(pointer))
                                })
                            {
                                reorder = Some((source, *kind));
                            }
                            let cursor = if dragging.is_some() {
                                egui::CursorIcon::Grabbing
                            } else {
                                egui::CursorIcon::Grab
                            };
                            response
                                .on_hover_cursor(cursor)
                                .on_hover_text("Click to sort · drag to reorder");
                        });
                    }
                },
            )
            .body(|body| {
                body.rows(row_height, self.hits.len(), |mut row| {
                    let i = row.index();
                    let hit = self.hits[i];
                    let v = self.shown.volume(hit.vol);
                    let e = *v.entry(hit.idx);
                    let selected_row = self.is_selected(i);
                    row.set_selected(selected_row);
                    let dim = e.attrs & (ATTR_HIDDEN | ATTR_SYSTEM) != 0;
                    let row_text = if selected_row {
                        theme::on_selection()
                    } else if dim {
                        weak
                    } else {
                        theme::text()
                    };
                    let name = v.name(hit.idx);
                    let extra_info: Option<ExtraInfo> = if needs_extras {
                        let path = fs_path(&v.full_path(hit.idx));
                        self.extra_cache.request(&path, need_checksum);
                        self.extra_cache.get(&path).cloned()
                    } else {
                        None
                    };

                    for (position, kind) in columns.iter().enumerate() {
                        row.col(|ui| {
                            // Selected rows use an explicit high-contrast text colour, so the
                            // selection background never washes the text out.
                            ui.visuals_mut().override_text_color = Some(row_text);
                            // The same rule as the header's, so each column reads down the list
                            // as one grid line.
                            if position + 1 < columns.len() {
                                let cell = ui.max_rect();
                                ui.painter().line_segment(
                                    [cell.right_top(), cell.right_bottom()],
                                    Stroke::new(1.0, theme::grid()),
                                );
                            }
                            match kind {
                                ColumnKind::Name => {
                                    let (icon_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(16.0, 16.0),
                                        egui::Sense::hover(),
                                    );
                                    // Explorer's own icon, so a PDF looks like a PDF and a folder
                                    // looks like a folder; the vector mark is only a fallback.
                                    let icon_color = if selected_row {
                                        theme::on_selection()
                                    } else if dim {
                                        weak
                                    } else {
                                        theme::accent()
                                    };
                                    paint_shell_icon(
                                        ui,
                                        &mut self.shell_icons,
                                        icon_rect,
                                        name,
                                        e.is_dir(),
                                        icon_color,
                                    );
                                    ui.add_space(4.0);
                                    let mut text = RichText::new(name);
                                    if dim {
                                        text = text.color(weak);
                                    }
                                    ui.add(egui::Label::new(text).truncate().selectable(false));
                                }
                                ColumnKind::Folder => {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(v.parent_path(hit.idx)).color(
                                                if selected_row {
                                                    theme::on_selection()
                                                } else {
                                                    weak
                                                },
                                            ),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                }
                                ColumnKind::Size => {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.add(
                                            egui::Label::new(size_text(e.size, self.auto_unit))
                                                .selectable(false),
                                        );
                                    });
                                }
                                ColumnKind::Modified => {
                                    ui.add(
                                        egui::Label::new(time_text(
                                            e.mtime,
                                            self.tz_offset,
                                            self.time_format,
                                        ))
                                        .selectable(false),
                                    );
                                }
                                ColumnKind::Extension => {
                                    let extension = if e.is_dir() {
                                        "—".to_string()
                                    } else {
                                        match name.rsplit_once('.') {
                                            Some((stem, ext))
                                                if !stem.is_empty() && !ext.is_empty() =>
                                            {
                                                ext.to_lowercase()
                                            }
                                            _ => "—".to_string(),
                                        }
                                    };
                                    ui.add(egui::Label::new(extension).selectable(false));
                                }
                                ColumnKind::Attributes => {
                                    ui.add(
                                        egui::Label::new(attributes_text(e.attrs))
                                            .selectable(false),
                                    );
                                }
                                ColumnKind::Kind => {
                                    ui.add(
                                        egui::Label::new(kind_text(name, e.is_dir()))
                                            .selectable(false),
                                    );
                                }
                                ColumnKind::Accessed => {
                                    ui.add(
                                        egui::Label::new(time_or_dash(
                                            e.atime,
                                            self.tz_offset,
                                            self.time_format,
                                        ))
                                        .selectable(false),
                                    );
                                }
                                ColumnKind::Created => {
                                    ui.add(
                                        egui::Label::new(time_or_dash(
                                            e.ctime,
                                            self.tz_offset,
                                            self.time_format,
                                        ))
                                        .selectable(false),
                                    );
                                }
                                ColumnKind::Owner => {
                                    extra_cell(ui, extra_info.as_ref(), |i| i.owner.as_deref())
                                }
                                ColumnKind::Tags => {
                                    extra_cell(ui, extra_info.as_ref(), |i| i.tags.as_deref())
                                }
                                ColumnKind::Checksum => {
                                    extra_cell(ui, extra_info.as_ref(), |i| i.checksum.as_deref())
                                }
                                ColumnKind::Permissions => {
                                    extra_cell(ui, extra_info.as_ref(), |i| {
                                        i.permissions.as_deref()
                                    })
                                }
                            }
                        });
                    }

                    let response = row.response();
                    if response.clicked() || response.secondary_clicked() {
                        clicked = Some((i, modifiers));
                    }
                    if response.double_clicked() {
                        double_clicked = Some(i);
                    }
                    response.context_menu(|ui| {
                        let items = [
                            ("Open", RowAction::Open),
                            ("Show in folder", RowAction::Reveal),
                            ("Edit in preview pane", RowAction::EditInline),
                            ("Open in external editor", RowAction::EditExternal),
                            ("Copy full path", RowAction::CopyPath),
                            ("Copy name", RowAction::CopyName),
                            ("Properties", RowAction::Properties),
                            ("Bulk rename…", RowAction::Rename),
                            ("Delete", RowAction::Delete),
                            ("Skip folder in index", RowAction::ExcludeFolder),
                        ];
                        for (label, act) in items {
                            if matches!(act, RowAction::EditInline | RowAction::EditExternal)
                                && e.is_dir()
                                || matches!(act, RowAction::Properties) && !cfg!(windows)
                                || matches!(act, RowAction::ExcludeFolder) && !e.is_dir()
                            {
                                continue;
                            }
                            let button = if matches!(act, RowAction::ExcludeFolder) {
                                egui::Button::new(RichText::new(label).color(theme::error()))
                            } else {
                                egui::Button::new(label)
                            };
                            if ui.add(button).clicked() {
                                menu_action = Some((i, act));
                                ui.close();
                            }
                        }
                    });
                });
            });

        if let Some((from, to)) = reorder {
            move_column(&mut self.column_order, from, to);
        }
        self.dragging_column = dragging;
        if let Some(key) = header_click {
            self.sort = if self.sort.key == key {
                Sort {
                    key,
                    descending: !self.sort.descending,
                }
            } else {
                Sort {
                    key,
                    descending: matches!(key, SortKey::Size | SortKey::Modified),
                }
            };
            self.submit_search();
        }
        if let Some((row, modifiers)) = clicked {
            if modifiers.command {
                self.toggle_row(row);
            } else if modifiers.shift {
                self.select_range(row);
            } else {
                self.request_select(row);
            }
            self.scroll_to_selected = false;
        }
        if let Some(row) = double_clicked {
            if self.selected_row != Some(row) {
                self.request_select(row);
            }
            if self.selected_row == Some(row) && self.selected_count > 0 {
                self.run_action(RowAction::Open, ctx);
            }
        }
        if let Some((row, act)) = menu_action {
            if !self.is_selected(row) {
                self.request_select(row);
            }
            if self.is_selected(row) {
                self.run_action(act, ctx);
            }
        }
    }

    /// Whether one of the ribbon's dialogs is on screen.
    fn any_dialog_open(&self) -> bool {
        self.file_types.is_some()
            || self.export_dialog.is_some()
            || self.add_folder.is_some()
            || self.folder_edit.is_some()
            || self.delete_dialog.is_some()
            || self.rename_dialog.is_some()
            || self.content_settings.is_some()
            || self.save_search.is_some()
    }

    fn close_dialogs(&mut self) {
        self.file_types = None;
        self.export_dialog = None;
        self.add_folder = None;
        self.folder_edit = None;
        self.delete_dialog = None;
        self.rename_dialog = None;
        self.content_settings = None;
        self.save_search = None;
    }

    fn show_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(mut dialog) = self.file_types.take() {
            match dialog.show(ctx) {
                Outcome::Open => self.file_types = Some(dialog),
                Outcome::Applied(types) => {
                    let count = types.len();
                    self.type_filters = types;
                    if !self.show_settings {
                        self.submit_search();
                        self.set_status(if count == 0 {
                            "Showing every file type".to_string()
                        } else {
                            format!("Showing {count} file type(s)")
                        });
                    }
                }
                Outcome::Cancelled => {}
            }
        }
        if let Some(mut dialog) = self.export_dialog.take() {
            match dialog.show(ctx) {
                Outcome::Open => self.export_dialog = Some(dialog),
                Outcome::Applied(path) => {
                    self.export_results(PathBuf::from(path), false, ctx);
                }
                Outcome::Cancelled => {}
            }
        }
        if let Some(mut dialog) = self.add_folder.take() {
            match dialog.show(ctx) {
                Outcome::Open => self.add_folder = Some(dialog),
                Outcome::Applied(path) => {
                    let path = PathBuf::from(path);
                    if path.is_dir() {
                        if !self.folder_rules.iter().any(|rule| rule.path == path) {
                            self.folder_rules.push(FolderRule {
                                path: path.clone(),
                                action: FolderAction::Include,
                                priority: false,
                            });
                        }
                        if !self.show_settings {
                            let mut folders = self.extra_folders.clone();
                            folders.push(path);
                            self.set_extra_folders(folders);
                        }
                    } else {
                        self.set_status(format!("Not a folder: {}", path.display()));
                    }
                }
                Outcome::Cancelled => {}
            }
        }
        if let Some(edit) = self.folder_edit.take() {
            let FolderPathEdit {
                mut dialog,
                index,
                action,
            } = edit;
            match dialog.show(ctx) {
                Outcome::Open => {
                    self.folder_edit = Some(FolderPathEdit {
                        dialog,
                        index,
                        action,
                    });
                }
                Outcome::Applied(raw) => {
                    match apply_folder_path_edit(
                        &mut self.folder_rules,
                        index,
                        action,
                        PathBuf::from(raw.trim()),
                    ) {
                        Ok(saved_index) => {
                            let path = self
                                .folder_rules
                                .get(saved_index)
                                .map(|rule| rule.path.clone())
                                .unwrap_or_default();
                            if index.is_some() {
                                self.selected_folder_rule = Some(saved_index);
                                if self.show_settings {
                                    self.set_status(format!(
                                        "Folder path updated; click Confirm to apply: {}",
                                        path.display()
                                    ));
                                } else {
                                    self.apply_folder_rules();
                                    self.set_status(format!(
                                        "Saved folder path: {}",
                                        path.display()
                                    ));
                                }
                            } else {
                                // The result-list skip action mirrors the old immediate
                                // exclusion behavior: exclude just the saved path and
                                // re-index with fast NTFS indexing off while it is skipped.
                                let mut folders = self.excluded_folders.clone();
                                folders.push(path.clone());
                                self.set_excluded_folders(folders);
                                self.set_status(format!(
                                    "Skipped folder in index: {}",
                                    path.display()
                                ));
                            }
                            self.selected_folder_rule = Some(saved_index);
                        }
                        Err(error) => {
                            dialog.open = true;
                            dialog.error = Some(error);
                            self.folder_edit = Some(FolderPathEdit {
                                dialog,
                                index,
                                action,
                            });
                        }
                    }
                }
                Outcome::Cancelled => {}
            }
        }
        if let Some(mut dialog) = self.delete_dialog.take() {
            match dialog.show(ctx) {
                Outcome::Open => self.delete_dialog = Some(dialog),
                Outcome::Applied(()) => {
                    let paths = std::mem::take(&mut dialog.paths);
                    self.delete_paths(paths, ctx);
                }
                Outcome::Cancelled => {}
            }
        }
        if let Some(mut dialog) = self.rename_dialog.take() {
            match dialog.show(ctx) {
                Outcome::Open => self.rename_dialog = Some(dialog),
                Outcome::Applied(plan) => self.apply_rename(plan, ctx),
                Outcome::Cancelled => {}
            }
        }
        if let Some(mut dialog) = self.content_settings.take() {
            match dialog.show(ctx) {
                Outcome::Open => self.content_settings = Some(dialog),
                Outcome::Applied((megabytes, matches)) => {
                    self.content_options.max_file_bytes = megabytes.clamp(1, 64) * 1024 * 1024;
                    self.content_options.max_matches = matches.clamp(1, 50);
                    self.set_status(format!(
                        "Content search reads files up to {megabytes} MB, {matches} matches each"
                    ));
                    if !self.content_query.trim().is_empty() {
                        self.start_content_search();
                    }
                }
                Outcome::Cancelled => {}
            }
        }
        if let Some(mut dialog) = self.save_search.take() {
            match dialog.show(ctx) {
                Outcome::Open => self.save_search = Some(dialog),
                Outcome::Applied(name) => self.saved_search(&name),
                Outcome::Cancelled => {}
            }
        }
    }

    /// The Thumbnail display type: a virtualised grid of cards with a large shell icon and name.
    fn results_grid(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let modifiers = ui.input(|i| i.modifiers);
        let card = egui::vec2(158.0, 132.0);
        let spacing = 8.0;
        let cols =
            (((ui.available_width() + spacing) / (card.x + spacing)).floor() as usize).max(1);
        let rows = self.hits.len().div_ceil(cols);
        let mut clicked: Option<(usize, Modifiers)> = None;
        let mut double_clicked: Option<usize> = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .id_salt("results_thumbnails")
            .show_rows(ui, card.y + spacing, rows, |ui, row_range| {
                for row_index in row_range {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = spacing;
                        for col in 0..cols {
                            let i = row_index * cols + col;
                            if i >= self.hits.len() {
                                break;
                            }
                            let hit = self.hits[i];
                            let v = self.shown.volume(hit.vol);
                            let e = *v.entry(hit.idx);
                            let name = v.name(hit.idx);
                            let (rect, response) =
                                ui.allocate_exact_size(card, egui::Sense::click());
                            let selected = self.is_selected(i);
                            if selected {
                                ui.painter().rect_filled(rect, 4.0, theme::selection());
                                ui.painter().rect_stroke(
                                    rect,
                                    4.0,
                                    Stroke::new(1.0, theme::accent()),
                                    egui::StrokeKind::Inside,
                                );
                            } else if response.hovered() {
                                ui.painter().rect_filled(rect, 4.0, theme::widget_hover());
                            } else {
                                ui.painter().rect_filled(rect, 4.0, theme::panel_2());
                            }
                            let icon_rect = egui::Rect::from_center_size(
                                egui::pos2(rect.center().x, rect.top() + 38.0),
                                egui::vec2(48.0, 48.0),
                            );
                            paint_shell_icon(
                                ui,
                                &mut self.shell_icons,
                                icon_rect,
                                name,
                                e.is_dir(),
                                theme::accent(),
                            );
                            ui.painter().text(
                                egui::pos2(rect.center().x, icon_rect.bottom() + 8.0),
                                egui::Align2::CENTER_TOP,
                                elide_name(name, 21),
                                egui::FontId::proportional(12.0),
                                if selected {
                                    theme::on_selection()
                                } else if e.attrs & (ATTR_HIDDEN | ATTR_SYSTEM) != 0 {
                                    theme::muted()
                                } else {
                                    theme::text()
                                },
                            );
                            let caption = if e.is_dir() {
                                "File folder".to_string()
                            } else {
                                format!(
                                    "{}  ·  {}",
                                    kind_text(name, false),
                                    size_text(e.size, self.auto_unit)
                                )
                            };
                            ui.painter().text(
                                egui::pos2(rect.center().x, rect.bottom() - 8.0),
                                egui::Align2::CENTER_BOTTOM,
                                elide_name(&caption, 24),
                                egui::FontId::proportional(10.5),
                                if selected {
                                    theme::on_selection()
                                } else {
                                    theme::muted()
                                },
                            );
                            let response = response.on_hover_text(format!(
                                "{}\n{}",
                                name,
                                v.parent_path(hit.idx)
                            ));
                            if response.clicked() {
                                clicked = Some((i, modifiers));
                            }
                            if response.double_clicked() {
                                double_clicked = Some(i);
                            }
                        }
                    });
                    ui.add_space(spacing);
                }
            });
        if let Some((row, modifiers)) = clicked {
            if modifiers.command {
                self.toggle_row(row);
            } else if modifiers.shift {
                self.select_range(row);
            } else {
                self.request_select(row);
            }
            self.scroll_to_selected = false;
        }
        if let Some(row) = double_clicked {
            if self.selected_row != Some(row) {
                self.request_select(row);
            }
            if self.selected_row == Some(row) && self.selected_count > 0 {
                self.run_action(RowAction::Open, ctx);
            }
        }
    }

    /// The right pane: the file preview or the content-search matches.
    fn right_pane(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui
                .selectable_label(self.right_tab == RightTab::Preview, "Preview")
                .on_hover_text("The selected file (F2)")
                .clicked()
            {
                self.right_tab = RightTab::Preview;
                self.load_preview();
            }
            let content_label = if self.content.query.is_empty() {
                "Content".to_string()
            } else {
                format!("Content ({})", group_digits(self.content.files.len()))
            };
            if ui
                .selectable_label(self.right_tab == RightTab::Content, content_label)
                .on_hover_text("Files whose text matches the content search")
                .clicked()
            {
                self.right_tab = RightTab::Content;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.right_tab == RightTab::Content
                    && ui
                        .small_button("Limits…")
                        .on_hover_text("How much content search reads")
                        .clicked()
                {
                    self.content_settings = Some(ContentSettingsDialog::new(
                        self.content_options.max_file_bytes / (1024 * 1024),
                        self.content_options.max_matches,
                    ));
                }
            });
        });
        ui.separator();
        match self.right_tab {
            RightTab::Preview => self.preview_panel(ui, ctx),
            RightTab::Content => self.content_panel(ui, ctx),
        }
    }

    /// The content-search matches, with the matching text highlighted.
    fn content_panel(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        ui.add_space(4.0);
        if self.content_query.trim().is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.28).max(24.0));
                ui.label(RichText::new("Search inside files").heading());
                ui.label(
                    RichText::new(
                        "Type in “Search for file content”. The files of the current results are \
                         read, and every matching line is shown here.",
                    )
                    .color(theme::muted()),
                );
                ui.add_space(8.0);
                if ui.button("Start a content search").clicked() {
                    self.focus_content = true;
                }
            });
            return;
        }
        if let Some(error) = &self.content.error {
            ui.colored_label(theme::error(), format!("Error: {error}"));
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("“{}”", self.content.query));
            ui.weak(format!(
                "· {} files, {} lines",
                group_digits(self.content.matched_files),
                group_digits(self.content.matched_lines)
            ));
        });
        if self.content.running {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(format!(
                    "Reading {} of {} files…",
                    group_digits(self.content.scanned),
                    group_digits(self.content.total)
                ));
            });
            let ratio = if self.content.total == 0 {
                0.0
            } else {
                self.content.scanned as f32 / self.content.total as f32
            };
            ui.add(egui::ProgressBar::new(ratio).desired_height(4.0));
        } else if let Some(elapsed) = self.content.elapsed {
            let mut text = format!(
                "Read {} files in {:.1} s",
                group_digits(self.content.scanned),
                elapsed.as_secs_f64()
            );
            if self.content.files_truncated() {
                text.push_str(&format!(
                    " (the first {} results)",
                    group_digits(FILE_LIMIT)
                ));
            }
            ui.weak(text);
        }
        ui.add_space(4.0);
        if self.content.files.is_empty() {
            if !self.content.running {
                ui.weak("No file content matches.");
            }
            return;
        }
        let mut select = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .id_salt("content_matches")
            .show(ui, |ui| {
                for (index, file) in self.content.files.iter().enumerate() {
                    if index >= 300 {
                        break;
                    }
                    let display = display_path(&file.path);
                    let name = file
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| display.clone());
                    let selected = self
                        .selected_path
                        .as_ref()
                        .is_some_and(|(_, path)| path == &display);
                    let row = ui
                        .horizontal(|ui| {
                            let (icon_rect, _) = ui
                                .allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                            icons::paint(
                                ui.painter(),
                                icon_rect,
                                icons::for_file(&name, false),
                                theme::muted(),
                            );
                            ui.add_space(2.0);
                            ui.selectable_label(selected, RichText::new(&name).strong())
                        })
                        .inner;
                    if row.on_hover_text(&display).clicked() {
                        select = Some(file.path.clone());
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(folder_of(&display))
                                .small()
                                .color(theme::muted()),
                        )
                        .truncate(),
                    );
                    for m in &file.matches {
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [34.0, 16.0],
                                egui::Label::new(
                                    RichText::new(m.line.to_string())
                                        .small()
                                        .monospace()
                                        .color(theme::faint()),
                                ),
                            );
                            highlighted_snippet(ui, &m.snippet, m.start, m.len);
                        });
                    }
                    ui.separator();
                }
                let remaining = self.content.files.len().saturating_sub(300);
                if remaining > 0 {
                    ui.weak(format!("… and {remaining} more files"));
                }
            });
        if let Some(path) = select {
            self.select_path(&path);
        }
    }

    fn preview_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(hit) = self.selected else {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.30).max(24.0));
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());
                ui.painter()
                    .circle_filled(rect.center(), 22.0, theme::accent_dim());
                icons::paint(
                    ui.painter(),
                    rect.shrink(11.0),
                    Icon::Panel,
                    theme::accent(),
                );
                ui.add_space(8.0);
                ui.label(RichText::new("Nothing selected").heading());
                ui.label(
                    RichText::new("Pick a result to see a preview, or press F4 to edit.")
                        .color(theme::muted()),
                );
            });
            return;
        };
        self.load_preview();
        let v = self.shown.volume(hit.vol);
        let e = *v.entry(hit.idx);
        let name = v.name(hit.idx).to_string();
        let path = v.full_path(hit.idx);
        let source = v.source;

        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(&name).heading()).wrap());
        ui.add(egui::Label::new(RichText::new(&path).small().weak()).wrap());
        ui.weak(format!(
            "{} · {} · indexed by {}",
            format_size(e.size),
            format_filetime(e.mtime, self.tz_offset),
            source.label()
        ));
        ui.add_space(4.0);

        let mut action = None;
        let (mut begin_edit, mut save, mut force_save, mut cancel, mut reload) =
            (false, false, false, false, false);
        let media_path = fs_path(&path);
        let extension = name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .unwrap_or_default();
        let is_audio = !e.is_dir() && is_audio_extension(&extension);
        let is_video = !e.is_dir() && is_video_extension(&extension);
        let playing = self.playing_audio.as_ref() == Some(&media_path);
        let mut audio_toggle: Option<bool> = None;
        let mut play_video = false;
        let editing = self.preview.as_ref().is_some_and(|p| p.editing);
        let can_edit = self.preview.as_ref().is_some_and(|p| p.can_edit());
        let not_editable = self.preview.as_ref().and_then(|p| p.not_editable.clone());

        ui.horizontal_wrapped(|ui| {
            if ui.button("Open").clicked() {
                action = Some(RowAction::Open);
            }
            if ui.button("Show in folder").clicked() {
                action = Some(RowAction::Reveal);
            }
            if ui.button("Copy path").clicked() {
                action = Some(RowAction::CopyPath);
            }
            if is_audio {
                let label = if playing { "Stop audio" } else { "Play audio" };
                if ui
                    .button(label)
                    .on_hover_text("Play this audio file inside H-DesktopSearch")
                    .clicked()
                {
                    audio_toggle = Some(!playing);
                }
            }
            if is_video
                && ui
                    .button("Play video")
                    .on_hover_text("Open the video in the default media player")
                    .clicked()
            {
                play_video = true;
            }
            if !e.is_dir() {
                if !editing {
                    let resp = ui.add_enabled(can_edit, egui::Button::new("Edit"));
                    let resp = match &not_editable {
                        Some(reason) => {
                            resp.on_disabled_hover_text(format!("Cannot edit inline: {reason}"))
                        }
                        None => resp.on_hover_text("Edit this file here (F4)"),
                    };
                    if resp.clicked() {
                        begin_edit = true;
                    }
                }
                if ui
                    .button("External editor")
                    .on_hover_text(format!("{} (Ctrl+E)", self.editor))
                    .clicked()
                {
                    action = Some(RowAction::EditExternal);
                }
            }
            if cfg!(windows) && ui.button("Properties").clicked() {
                action = Some(RowAction::Properties);
            }
        });
        if let Some(play) = audio_toggle {
            if play {
                match crate::media::play_audio(&media_path) {
                    Ok(()) => {
                        self.playing_audio = Some(media_path.clone());
                        self.set_status(format!("Playing {}", name));
                    }
                    Err(error) => self.set_status(format!("Cannot play audio: {error}")),
                }
            } else {
                crate::media::stop_audio();
                self.playing_audio = None;
            }
        }
        if play_video {
            action = Some(RowAction::Open);
        }

        if editing {
            let (dirty, conflict) = self
                .preview
                .as_ref()
                .map_or((false, None), |p| (p.dirty, p.conflict));
            let saving = self.saving.is_some();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(dirty && !saving, egui::Button::new("Save"))
                    .on_hover_text("Ctrl+S")
                    .clicked()
                {
                    save = true;
                }
                if ui
                    .add_enabled(
                        !saving,
                        egui::Button::new(if dirty { "Discard changes" } else { "Done" }),
                    )
                    .clicked()
                {
                    cancel = true;
                }
                if saving {
                    ui.spinner();
                    ui.weak("Saving…");
                } else if dirty {
                    ui.colored_label(ui.visuals().warn_fg_color, "Unsaved changes");
                }
            });
            if let Some(style) = self
                .preview
                .as_ref()
                .and_then(|p| p.mixed_newlines_saved_as())
            {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("This file mixes CRLF and LF line endings. Saving uses {style} for every line."),
                );
            }
            if let Some(kind) = conflict {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ui.visuals().error_fg_color, kind.describe());
                    if ui
                        .add_enabled(!saving, egui::Button::new("Overwrite"))
                        .clicked()
                    {
                        force_save = true;
                    }
                    if ui
                        .add_enabled(!saving, egui::Button::new("Reload from disk"))
                        .clicked()
                    {
                        reload = true;
                    }
                });
            }
        }
        ui.separator();

        let mut page_request = None;
        if let Some(p) = self.preview.as_mut() {
            if p.editing {
                egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                    let resp = ui.add(
                        egui::TextEdit::multiline(&mut p.buffer)
                            .code_editor()
                            .desired_width(f32::INFINITY)
                            .desired_rows(40)
                            .lock_focus(true),
                    );
                    if resp.changed() {
                        p.dirty = true;
                    }
                });
            } else {
                page_request = show_content(ui, &mut p.content, &mut self.shell_icons);
            }
        } else if self.preview_request.is_some() {
            ui.weak("Loading preview…");
        }

        if let Some(page) = page_request {
            self.request_preview_page(fs_path(&path), e.is_dir(), page);
        }

        if begin_edit {
            self.start_edit();
        }
        if save {
            self.save_edit(false, None, ctx);
        }
        if force_save {
            self.save_edit(true, None, ctx);
        }
        if cancel && let Some(p) = self.preview.as_mut() {
            p.cancel_edit();
        }
        if reload {
            self.request_preview(fs_path(&path), e.is_dir());
        }
        if let Some(a) = action {
            self.run_action(a, ctx);
        }
    }

    fn unsaved_modal(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending else { return };
        let name = self
            .preview
            .as_ref()
            .and_then(|p| p.path.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let closing = matches!(pending, Pending::Close);
        let mut choice = None;
        let modal = egui::Modal::new(egui::Id::unique("unsaved-changes")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading("Unsaved changes");
            ui.label(format!("Save your changes to {name}?"));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    choice = Some(0);
                }
                if ui.button("Don't save").clicked() {
                    choice = Some(1);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(2);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(2);
        }
        let Some(choice) = choice else { return };
        let pending = self.pending.take();
        match choice {
            // Saving runs in the background; the pending step follows once it succeeds.
            0 => return self.save_edit(false, pending, ctx),
            1 => {
                if let Some(p) = self.preview.as_mut() {
                    p.cancel_edit();
                }
            }
            _ => {
                self.quitting = false;
                return;
            }
        }
        match pending {
            Some(Pending::Select { lower_name, path }) => {
                self.preview = None;
                self.select_pending(&lower_name, &path);
            }
            Some(Pending::Close) if closing => self.close_window(ctx),
            _ => {}
        }
    }

    /// Asks before an elevated instance runs the configured editor as administrator. The command
    /// comes from saved settings or the environment, both of which unelevated programs of the same
    /// user can change, so it is shown with the program it resolved to, and confirming runs exactly
    /// that program (FC-18).
    fn editor_confirm_modal(&mut self, ctx: &egui::Context) {
        let Some(confirm) = &self.editor_confirm else {
            return;
        };
        let mut choice = None;
        let modal = egui::Modal::new(egui::Id::unique("confirm-elevated-editor")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading("Run the editor as administrator?");
            ui.label(
                "H-DesktopSearch is running as administrator, so the external editor would too.",
            );
            ui.add_space(4.0);
            ui.label(RichText::new(&confirm.command).monospace());
            match &confirm.program {
                Ok(p) => ui.weak(format!("Program: {}", p.display())),
                Err(e) => ui.colored_label(Color32::RED, e),
            };
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        confirm.program.is_ok(),
                        egui::Button::new("Run as administrator"),
                    )
                    .clicked()
                {
                    choice = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(false);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(false);
        }
        let Some(run) = choice else { return };
        let Some(EditorConfirm {
            command,
            file,
            program: Ok(program),
        }) = self.editor_confirm.take()
        else {
            return;
        };
        if run {
            self.editor_confirmed = Some((command.clone(), program.clone()));
            if let Err(e) =
                self.shell_in_background(ctx, move || actions::edit_with(&program, &command, &file))
            {
                self.set_status(format!("Failed: {e}"));
            }
        }
    }

    fn snapshot_settings(&self) -> SettingsSnapshot {
        SettingsSnapshot {
            theme: self.theme,
            editor: self.editor.clone(),
            folder_rules: self.folder_rules.clone(),
            selected_folder_rule: self.selected_folder_rule,
            browser_flags: self.browser_flags,
            schedule_days: self.schedule_days,
            max_age_minutes: self.max_age_minutes,
            daily_index_time: self.daily_index_time.clone(),
            cloud_max_mb: self.cloud_max_mb,
            advanced_flags: self.advanced_flags,
            categories_to_display: self.categories_to_display,
            quick_search: self.quick_search,
            hotkey: self.hotkey,
            hotkey_text: self.hotkey_text.clone(),
            hotkey_text_error: self.hotkey_text_error.clone(),
            hotkey_error: self.hotkey_error.clone(),
            content_options: self.content_options,
            type_filters: self.type_filters.clone(),
        }
    }

    fn restore_settings(&mut self, snapshot: SettingsSnapshot) {
        self.theme = snapshot.theme;
        self.editor = snapshot.editor;
        self.folder_rules = snapshot.folder_rules;
        self.selected_folder_rule = snapshot.selected_folder_rule;
        self.browser_flags = snapshot.browser_flags;
        self.schedule_days = snapshot.schedule_days;
        self.max_age_minutes = snapshot.max_age_minutes;
        self.daily_index_time = snapshot.daily_index_time;
        self.cloud_max_mb = snapshot.cloud_max_mb;
        self.advanced_flags = snapshot.advanced_flags;
        self.categories_to_display = snapshot.categories_to_display;
        self.quick_search = snapshot.quick_search;
        self.hotkey = snapshot.hotkey;
        self.hotkey_text = snapshot.hotkey_text;
        self.hotkey_text_error = snapshot.hotkey_text_error;
        self.hotkey_error = snapshot.hotkey_error;
        self.content_options = snapshot.content_options;
        self.type_filters = snapshot.type_filters;
    }

    /// Discards everything edited since Options opened and closes it.
    fn cancel_settings(&mut self, ctx: &egui::Context) {
        if let Some(snapshot) = self.settings_snapshot.take() {
            self.restore_settings(snapshot);
            // In case a theme pick was previewed, put the old palette back.
            theme::set_mode(self.theme);
            theme::apply_visuals(ctx);
            ctx.request_repaint();
            self.close_dialogs();
        }
        self.show_settings = false;
        self.settings_shown = false;
    }

    /// Saves the Options edits, applies any deferred side effects and closes the window.
    /// Returns `false` when an action failed and the window must stay open for correction.
    fn confirm_settings(&mut self, ctx: &egui::Context) -> bool {
        let Some(mut snapshot) = self.settings_snapshot.clone() else {
            self.show_settings = false;
            self.settings_shown = false;
            return true;
        };
        let old_start_with_windows = snapshot.advanced_flags & 1 != 0;
        let new_start_with_windows = self.advanced_flags & 1 != 0;
        if old_start_with_windows != new_start_with_windows {
            if let Err(error) = set_start_with_windows(new_start_with_windows) {
                if new_start_with_windows {
                    self.advanced_flags &= !1;
                } else {
                    self.advanced_flags |= 1;
                }
                self.set_status(format!("Startup setting failed: {error}"));
                return false;
            }
            if new_start_with_windows {
                snapshot.advanced_flags |= 1;
            } else {
                snapshot.advanced_flags &= !1;
            }
            self.settings_snapshot = Some(snapshot.clone());
        }
        // A valid typed hotkey becomes active; an unfinished/invalid field falls back to the
        // hotkey in effect, as closing the old live Settings window did.
        let hotkey = hotkey_on_confirm(&self.hotkey_text, self.hotkey);
        self.hotkey = hotkey;
        self.hotkey_text = hotkey.to_string();
        self.hotkey_text_error = None;
        if !self.quick_search {
            self.background = None;
            self.hotkey_error = None;
        } else if self.background.is_none() {
            self.hotkey_error = None;
            self.start_background(ctx);
            if self.background.is_none() {
                let message = self
                    .hotkey_error
                    .clone()
                    .unwrap_or_else(|| "Quick search is not available".into());
                self.set_status(message);
                self.settings_snapshot = Some(snapshot);
                return false;
            }
        } else if self.hotkey != snapshot.hotkey {
            self.hotkey_error = None;
            if let Some(background) = &self.background {
                background.set_hotkey(self.hotkey);
            }
        }
        if self.theme != snapshot.theme {
            theme::set_mode(self.theme);
            theme::apply_visuals(ctx);
            ctx.request_repaint();
            self.set_status(format!("Theme: {}", self.theme.label()));
        }
        if self.folder_rules != snapshot.folder_rules {
            self.apply_folder_rules();
        }
        if self.type_filters != snapshot.type_filters {
            self.submit_search();
        }
        self.settings_snapshot = None;
        self.show_settings = false;
        self.settings_shown = false;
        true
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            if self.settings_snapshot.is_some() {
                self.cancel_settings(ctx);
            }
            self.settings_shown = false;
            return;
        }
        if self.settings_snapshot.is_none() {
            self.settings_snapshot = Some(self.snapshot_settings());
        }
        let mut open = self.show_settings;
        let mut action: Option<SettingsAction> = None;
        let mut clear_cache = false;
        let mut reindex_all = false;
        let mut apply_rules = false;
        let (mut _quick_toggled, mut hotkey_lost_focus) = (false, false);
        let mut page = self.settings_page;
        let screen = ctx.content_rect();
        let window_size = egui::vec2(
            (screen.width() - 60.0).clamp(980.0, 1320.0),
            (screen.height() - 50.0).clamp(640.0, 920.0),
        );
        egui::Window::new("Options")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(window_size)
            .min_size([920.0, 600.0])
            .show(ctx, |ui| {
                let footer_height = 42.0;
                ui.horizontal(|ui| {
                    // The Options sidebar, like the reference's settings window.
                    ui.allocate_ui_with_layout(
                        egui::vec2(200.0, (ui.available_height() - footer_height).max(360.0)),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.horizontal(|ui| {
                                app_mark(ui, &self.logo);
                                ui.vertical(|ui| {
                                    ui.label(RichText::new("H-DesktopSearch").strong());
                                    ui.weak("Options");
                                });
                            });
                            ui.add_space(4.0);
                            ui.separator();
                            ui.heading("Options");
                            ui.add_space(4.0);
                            for entry in SettingsPage::ALL {
                                let selected = page == entry;
                                let (row_rect, row_response) = ui.allocate_exact_size(
                                    egui::vec2(182.0, 28.0),
                                    egui::Sense::click(),
                                );
                                if selected {
                                    ui.painter().rect_filled(row_rect, 3.0, theme::accent_dim());
                                } else if row_response.hovered() {
                                    ui.painter()
                                        .rect_filled(row_rect, 3.0, theme::widget_hover());
                                }
                                ui.painter().text(
                                    egui::pos2(row_rect.left() + 16.0, row_rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    entry.label(),
                                    egui::FontId::proportional(13.5),
                                    if selected {
                                        theme::on_selection()
                                    } else {
                                        theme::text()
                                    },
                                );
                                if row_response
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    page = entry;
                                }
                            }
                        },
                    );
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.heading(page.label());
                        ui.separator();
                        match page {
                            SettingsPage::Files => {
                                self.settings_files_page(ui, &mut apply_rules);
                            }
                            SettingsPage::Browsers => self.settings_browsers_page(ui),
                            SettingsPage::Indexing => {
                                self.settings_indexing_page(ui, &mut clear_cache, &mut reindex_all);
                            }
                            SettingsPage::Advanced => {
                                self.settings_advanced_page(
                                    ui,
                                    &mut _quick_toggled,
                                    &mut hotkey_lost_focus,
                                );
                            }
                            SettingsPage::Appearance => {
                                if let Some(mode) = theme::picker(ui, self.theme) {
                                    self.theme = mode;
                                }
                                ui.add_space(10.0);
                                ui.strong("External editor");
                                ui.label(
                                    "Command used by \"External editor\" and Ctrl+E. The file \
                                     path is appended.",
                                );
                                ui.text_edit_singleline(&mut self.editor);
                            }
                            SettingsPage::Search => {
                                self.settings_search_page(
                                    ui,
                                    &mut _quick_toggled,
                                    &mut hotkey_lost_focus,
                                );
                            }
                        }
                    });
                });
                ui.add_space(6.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button("Confirm")
                            .on_hover_text("Save these settings and close")
                            .clicked()
                        {
                            action = Some(SettingsAction::Confirm);
                        }
                        if ui
                            .button("Cancel")
                            .on_hover_text("Discard changes and close")
                            .clicked()
                        {
                            action = Some(SettingsAction::Cancel);
                        }
                    });
                });
            });
        self.settings_page = page;
        let closed_by_x = !open;
        if action.is_none() && !closed_by_x {
            if hotkey_lost_focus {
                match Hotkey::parse(&self.hotkey_text) {
                    Ok(_) => self.hotkey_text_error = None,
                    Err(error) => self.hotkey_text_error = Some(error),
                }
            }
            if apply_rules {
                self.apply_folder_rules();
                if let Some(snapshot) = &mut self.settings_snapshot {
                    snapshot.folder_rules = self.folder_rules.clone();
                    snapshot.selected_folder_rule = self.selected_folder_rule;
                }
            }
            self.show_settings = true;
            self.settings_shown = true;
        } else {
            match action {
                Some(SettingsAction::Confirm) => {
                    if self.confirm_settings(ctx) {
                        self.show_settings = false;
                        self.settings_shown = false;
                    } else {
                        self.show_settings = true;
                        self.settings_shown = true;
                    }
                }
                _ => self.cancel_settings(ctx),
            }
        }
        if clear_cache {
            match std::fs::remove_dir_all(data_dir().join("index")) {
                Ok(()) => {
                    self.set_status("Deleted cached indexes; they are rebuilt on the next re-index")
                }
                Err(e) => self.set_status(format!("Could not delete cache: {e}")),
            }
        }
        if reindex_all {
            self.rescan();
        }
    }

    fn settings_files_page(&mut self, ui: &mut egui::Ui, apply_rules: &mut bool) {
        ui.strong("Folders to index");
        ui.weak(
            "Automatic defaults: drives and your Desktop, Documents, Downloads, Music, \
             Pictures and Videos are included; system folders are skipped.",
        );
        ui.add_space(4.0);
        let mut selected = self.selected_folder_rule;
        let mut remove = None;
        let mut edit_path = None;
        egui::Frame::new()
            .stroke(Stroke::new(1.0, theme::border()))
            .inner_margin(2)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("folder_rules_scroll")
                    .max_height(360.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        egui::Grid::new("folder_rules_grid")
                            .striped(true)
                            .num_columns(4)
                            .spacing([16.0, 4.0])
                            .show(ui, |ui| {
                                ui.strong("Path");
                                ui.strong("Category");
                                ui.strong("Index Action");
                                ui.strong("Index in priority");
                                ui.end_row();
                                for (index, rule) in self.folder_rules.iter_mut().enumerate() {
                                    let is_selected = selected == Some(index);
                                    let is_skip = rule.action == FolderAction::Skip;
                                    let path_text = rule.path.display().to_string();
                                    let (path_rect, path_response) = ui.allocate_exact_size(
                                        egui::vec2(330.0, 22.0),
                                        egui::Sense::click(),
                                    );
                                    if is_selected {
                                        ui.painter().rect_filled(
                                            path_rect,
                                            2.0,
                                            theme::selection(),
                                        );
                                    }
                                    let path_color = if is_selected {
                                        theme::on_selection()
                                    } else if is_skip {
                                        theme::error()
                                    } else {
                                        theme::text()
                                    };
                                    ui.painter().text(
                                        egui::pos2(path_rect.left() + 8.0, path_rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        path_text,
                                        egui::FontId::proportional(12.5),
                                        path_color,
                                    );
                                    if path_response.clicked() {
                                        selected = Some(index);
                                    }
                                    ui.horizontal(|ui| {
                                        let (rect, _) = ui.allocate_exact_size(
                                            egui::vec2(16.0, 16.0),
                                            egui::Sense::hover(),
                                        );
                                        if is_skip {
                                            ui.painter().circle_filled(
                                                rect.center(),
                                                5.0,
                                                theme::error(),
                                            );
                                        } else {
                                            icons::paint_colorful(
                                                ui.painter(),
                                                rect,
                                                Icon::FolderFile,
                                            );
                                        }
                                        ui.label(
                                            RichText::new(if is_skip {
                                                "Skipped"
                                            } else {
                                                "Files"
                                            })
                                            .size(12.0)
                                            .color(
                                                if is_skip {
                                                    theme::error()
                                                } else {
                                                    theme::text()
                                                },
                                            ),
                                        );
                                    });
                                    let action_text =
                                        RichText::new(rule.action.label()).color(if is_skip {
                                            theme::error()
                                        } else {
                                            theme::text()
                                        });
                                    egui::ComboBox::from_id_salt(("folder_action", index))
                                        .selected_text(action_text)
                                        .width(180.0)
                                        .show_ui(ui, |ui| {
                                            for choice in
                                                [FolderAction::Include, FolderAction::Skip]
                                            {
                                                ui.selectable_value(
                                                    &mut rule.action,
                                                    choice,
                                                    choice.label(),
                                                );
                                            }
                                        });
                                    ui.checkbox(&mut rule.priority, "")
                                        .on_hover_text("Prefer this folder's results");
                                    ui.end_row();
                                }
                            });
                    });
            });
        self.selected_folder_rule = selected;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Add").clicked() {
                self.add_folder = Some(TextDialog::new(
                    "Add folder to index",
                    "Folder path (and everything inside it):",
                    r"C:\Users\me\Documents\projects",
                    "",
                ));
            }
            let has_selection = selected.is_some();
            if ui
                .add_enabled(has_selection, egui::Button::new("Remove"))
                .clicked()
                && let Some(index) = selected
                && index < self.folder_rules.len()
            {
                remove = Some(index);
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Edit path"))
                .on_hover_text("Edit the selected folder path and save it")
                .clicked()
                && let Some(index) = selected
            {
                edit_path = Some(index);
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Modify"))
                .on_hover_text("Switch between Include and Skip for the selected folder")
                .clicked()
                && let Some(index) = selected
                && let Some(rule) = self.folder_rules.get_mut(index)
            {
                rule.action = match rule.action {
                    FolderAction::Include => FolderAction::Skip,
                    FolderAction::Skip => FolderAction::Include,
                };
            }
            if ui
                .button("Reset defaults")
                .on_hover_text("Restore the automatic folder list")
                .clicked()
            {
                self.folder_rules = default_folder_rules(&self.drives);
                self.selected_folder_rule = None;
            }
            if ui
                .button("Apply folders")
                .on_hover_text("Re-index using this folder table")
                .clicked()
            {
                *apply_rules = true;
            }
        });
        if let Some(index) = edit_path
            && let Some(rule) = self.folder_rules.get(index).cloned()
        {
            let title = if rule.action == FolderAction::Skip {
                "Edit skipped folder"
            } else {
                "Edit folder path"
            };
            self.folder_edit = Some(FolderPathEdit {
                dialog: TextDialog::new(
                    title,
                    "Folder path (edit it and save):",
                    r"C:\Users\me\Documents\projects",
                    rule.path.display().to_string(),
                )
                .with_confirm("Save"),
                index: Some(index),
                action: rule.action,
            });
        }
        if let Some(index) = remove
            && index < self.folder_rules.len()
        {
            self.folder_rules.remove(index);
            self.selected_folder_rule = None;
        }
        if self.indexer.has_exclusions()
            || self
                .folder_rules
                .iter()
                .any(|rule| rule.action == FolderAction::Skip)
        {
            ui.add_space(6.0);
            ui.weak(
                "Folders marked Skip all are left out of the index. Fast NTFS indexing is \
                 disabled while any folder is skipped.",
            );
        }
    }

    fn settings_browsers_page(&mut self, ui: &mut egui::Ui) {
        ui.weak(
            "Include favorites and browsing history from installed browsers in search results.",
        );
        ui.add_space(8.0);
        let mut flags = self.browser_flags;
        let mut toggle = |ui: &mut egui::Ui, bit: u8, label: &str| -> bool {
            let mut on = flags & bit != 0;
            if ui.checkbox(&mut on, label).changed() {
                if on {
                    flags |= bit;
                } else {
                    flags &= !bit;
                }
                true
            } else {
                false
            }
        };
        let rows = [
            ("Google Chrome", 1u8 << 0, 1u8 << 1),
            ("Microsoft Edge", 1u8 << 2, 1u8 << 3),
            ("Mozilla Firefox", 1u8 << 4, 1u8 << 5),
        ];
        for (browser, favorites, history) in rows {
            ui.horizontal(|ui| {
                ui.add_sized(
                    [150.0, 20.0],
                    egui::Label::new(RichText::new(browser).strong()),
                );
                ui.vertical(|ui| {
                    toggle(ui, favorites, "Index Favorites");
                    toggle(ui, history, "Index History");
                    ui.weak(
                        "Install the browser integration extension to index favorites and history.",
                    );
                });
            });
            ui.separator();
        }
        self.browser_flags = flags;
    }

    fn settings_indexing_page(
        &mut self,
        ui: &mut egui::Ui,
        clear_cache: &mut bool,
        reindex_all: &mut bool,
    ) {
        ui.strong("Schedule");
        ui.add_space(4.0);
        egui::Frame::new()
            .stroke(Stroke::new(1.0, theme::border()))
            .inner_margin(2)
            .show(ui, |ui| {
                egui::Grid::new("index_schedule")
                    .striped(true)
                    .num_columns(2)
                    .spacing([24.0, 5.0])
                    .show(ui, |ui| {
                        ui.strong("Category");
                        ui.strong("Refresh interval");
                        ui.end_row();
                        ui.label("Files, Pictures, Music, Videos");
                        ui.horizontal(|ui| {
                            let before = self.schedule_days;
                            ui.add(
                                egui::DragValue::new(&mut self.schedule_days)
                                    .range(1..=7)
                                    .suffix(" days"),
                            );
                            if self.schedule_days != before {
                                self.max_age_minutes =
                                    (self.schedule_days * 24 * 60).min(MAX_AGE_LIMIT_MINUTES);
                            }
                        });
                        ui.end_row();
                        for category in [
                            "Emails",
                            "Organizer",
                            "Contacts",
                            "Microsoft Teams",
                            "Favorites",
                            "History",
                        ] {
                            ui.label(category);
                            ui.label(if category == "Favorites" || category == "History" {
                                "Every day"
                            } else {
                                "Every 2 days"
                            });
                            ui.end_row();
                        }
                    });
            });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Perform daily indexing tasks at:");
            ui.add(egui::TextEdit::singleline(&mut self.daily_index_time).desired_width(60.0));
            ui.weak("(24 Hour Format)");
        });
        ui.add_space(12.0);
        ui.strong("Index");
        ui.horizontal(|ui| {
            ui.label("Location:");
            ui.monospace(data_dir().join("index").display().to_string());
        });
        ui.horizontal(|ui| {
            if ui
                .button("Open folder")
                .on_hover_text("Show the index cache folder")
                .clicked()
            {
                let folder = data_dir().join("index");
                let _ = std::fs::create_dir_all(&folder);
                let _ = crate::actions::open(&folder);
            }
            if ui
                .button("Clear index and reindex all")
                .on_hover_text("Delete cached indexes and scan every drive again")
                .clicked()
            {
                *clear_cache = true;
                *reindex_all = true;
            }
        });
        ui.add_space(12.0);
        ui.strong("Clouds");
        ui.horizontal(|ui| {
            ui.label("Maximum file size for content indexing");
            ui.add(
                egui::DragValue::new(&mut self.cloud_max_mb)
                    .range(1..=4096)
                    .suffix(" MB"),
            );
        });
        ui.weak(
            "* Files larger than this value are indexed as properties and are not downloaded from \
             the cloud.",
        );
    }

    fn settings_advanced_page(
        &mut self,
        ui: &mut egui::Ui,
        quick_toggled: &mut bool,
        hotkey_lost_focus: &mut bool,
    ) {
        ui.strong("File Types");
        ui.add_space(4.0);
        egui::Frame::new()
            .stroke(Stroke::new(1.0, theme::border()))
            .inner_margin(2)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("advanced_types_scroll")
                    .max_height(220.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        egui::Grid::new("advanced_types_grid")
                            .striped(true)
                            .num_columns(4)
                            .spacing([18.0, 3.0])
                            .show(ui, |ui| {
                                ui.strong("File Type");
                                ui.strong("Category");
                                ui.strong("Index Action");
                                ui.strong("Required Extension");
                                ui.end_row();
                                for (group, extensions) in dialogs::TYPE_GROUPS {
                                    for extension in *extensions {
                                        ui.monospace(format!(".{extension}"));
                                        ui.label(*group);
                                        ui.label(match *group {
                                            "Documents" | "Code" => "Document content",
                                            _ => "Properties only",
                                        });
                                        ui.monospace(*extension);
                                        ui.end_row();
                                    }
                                }
                            });
                    });
            });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Reset file types").clicked() {
                self.type_filters.clear();
            }
            if ui
                .button("Choose file types…")
                .on_hover_text("Pick which extensions the results keep")
                .clicked()
            {
                self.file_types = Some(FileTypesDialog::new(&self.type_filters));
            }
        });
        ui.add_space(10.0);
        ui.separator();
        ui.strong("Others");
        ui.add_space(4.0);
        let mut flags = self.advanced_flags;
        let mut start_with_windows = flags & (1 << 0) != 0;
        if ui
            .checkbox(
                &mut start_with_windows,
                "Starts application when Windows starts",
            )
            .changed()
        {
            if start_with_windows {
                flags |= 1 << 0;
            } else {
                flags &= !(1 << 0);
            }
        }
        if cfg!(windows) {
            *quick_toggled = ui
                .checkbox(
                    &mut self.quick_search,
                    "Enable keyboard shortcut (press hotkey from anywhere)",
                )
                .on_hover_text(
                    "Closing the window then keeps H-DesktopSearch running in the notification \
                     area; use Exit to quit.",
                )
                .changed();
            ui.add_enabled_ui(self.quick_search, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Hotkey");
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.hotkey_text).desired_width(140.0),
                    );
                    *hotkey_lost_focus = response.lost_focus();
                });
            });
            if let Some(err) = self
                .hotkey_text_error
                .as_ref()
                .or(self.hotkey_error.as_ref())
            {
                ui.colored_label(ui.visuals().error_fg_color, err);
            }
        }
        let mut history = flags & (1 << 1) != 0;
        if ui
            .checkbox(&mut history, "Save search terms history")
            .changed()
        {
            if history {
                flags |= 1 << 1;
            } else {
                flags &= !(1 << 1);
            }
        }
        let mut as_you_type = flags & (1 << 2) != 0;
        if ui
            .checkbox(&mut as_you_type, "Search as you type")
            .changed()
        {
            if as_you_type {
                flags |= 1 << 2;
            } else {
                flags &= !(1 << 2);
            }
        }
        self.advanced_flags = flags;
        ui.horizontal(|ui| {
            ui.label("Language:");
            egui::ComboBox::from_id_salt("settings_language")
                .selected_text("English")
                .show_ui(ui, |ui| {
                    let _ = ui.selectable_label(true, "English");
                });
        });
        ui.add_space(10.0);
        ui.separator();
        ui.strong("Categories to display");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for tab in CategoryTab::ALL.into_iter().skip(1) {
                let bit = tab.display_bit();
                let mut on = self.categories_to_display & bit != 0;
                if ui.checkbox(&mut on, tab.label()).changed() {
                    if on {
                        self.categories_to_display |= bit;
                    } else {
                        self.categories_to_display &= !bit;
                    }
                    if self.categories_to_display == 0 {
                        self.categories_to_display = bit;
                    }
                }
            }
        });
        ui.weak("* Indexed documents will be deleted from the index for disabled categories.");
    }

    fn settings_search_page(
        &mut self,
        ui: &mut egui::Ui,
        quick_toggled: &mut bool,
        hotkey_lost_focus: &mut bool,
    ) {
        if cfg!(windows) {
            ui.strong("Quick search");
            *quick_toggled = ui
                .checkbox(&mut self.quick_search, "Search from anywhere with a hotkey")
                .on_hover_text(
                    "Closing the window then keeps H-DesktopSearch running in the notification \
                     area; use Exit to quit.",
                )
                .changed();
            ui.add_enabled_ui(self.quick_search, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Hotkey");
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.hotkey_text).desired_width(140.0),
                    );
                    *hotkey_lost_focus = response.lost_focus();
                });
            });
            if let Some(err) = self
                .hotkey_text_error
                .as_ref()
                .or(self.hotkey_error.as_ref())
            {
                ui.colored_label(ui.visuals().error_fg_color, err);
            }
            ui.weak(
                "Double-tap Ctrl while H-DesktopSearch is running in the tray to bring the \
                 main window forward.",
            );
            ui.add_space(10.0);
        }
        ui.strong("Content search");
        ui.weak("Limits for the Search for file content box.");
        ui.horizontal(|ui| {
            let mut max_mb = (self.content_options.max_file_bytes / (1024 * 1024)).max(1);
            if ui
                .add(
                    egui::DragValue::new(&mut max_mb)
                        .range(1..=64)
                        .suffix(" MB"),
                )
                .changed()
            {
                self.content_options.max_file_bytes = max_mb * 1024 * 1024;
            }
            ui.label("maximum file size");
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::DragValue::new(&mut self.content_options.max_matches)
                    .range(1..=50)
                    .prefix("up to ")
                    .suffix(" matches per file"),
            );
        });
        ui.add_space(10.0);
        ui.strong("Index cache");
        ui.horizontal(|ui| {
            ui.label("Re-index on startup when older than");
            ui.add(
                egui::DragValue::new(&mut self.max_age_minutes)
                    .range(0..=MAX_AGE_LIMIT_MINUTES)
                    .suffix(" min"),
            );
        });
        ui.weak(format!("Cache: {}", data_dir().join("index").display()));
        ui.add_space(4.0);
        ui.weak(
            "With Fast NTFS indexing on, an idle window applies NTFS USN journal changes about \
             every minute instead of rereading the drives in full.",
        );
    }
    fn help_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_help;
        egui::Window::new("Search syntax & shortcuts")
            .open(&mut open)
            .default_width(520.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let rows: &[(&str, &str)] = &[
                        ("foo bar", "names containing foo and bar"),
                        ("\"foo bar\"", "names containing the exact text foo bar"),
                        ("!foo", "names not containing foo"),
                        ("foo|bar", "names containing foo or bar"),
                        ("*.rs   a?c", "wildcards, matched against the whole name"),
                        ("src\\main", "a term with \\ or / matches the full path"),
                        ("ext:pdf;docx", "file extension"),
                        (
                            "file:   folder:",
                            "only files / only folders (folder:src works too)",
                        ),
                        ("size:>100mb", "size; also >=, <, <=, 1mb..10mb, empty"),
                        ("dm:today", "modified: today, yesterday, 24h, 7d, 2w, 1y"),
                        (
                            "dm:2026-01-31",
                            "modified that day; also >date, <date, a..b",
                        ),
                        ("regex:^a.*z$", "regular expression on the name"),
                        ("path:foo", "match this term against the full path"),
                    ];
                    ui.strong("Search");
                    egui::Grid::new("syntax")
                        .striped(true)
                        .num_columns(2)
                        .show(ui, |ui| {
                            for (q, d) in rows {
                                ui.monospace(*q);
                                ui.label(*d);
                                ui.end_row();
                            }
                        });
                    ui.add_space(10.0);
                    ui.strong("Keyboard");
                    let keys: &[(&str, &str)] = &[
                        ("Up / Down  PgUp PgDn", "move the selection"),
                        ("Enter / double-click", "open"),
                        ("Ctrl+Enter", "show in folder"),
                        ("Alt+Enter", "properties"),
                        ("F4", "edit in the preview pane"),
                        ("Ctrl+S", "save the file being edited"),
                        ("Ctrl+E", "open in the external editor"),
                        ("Ctrl+Shift+C", "copy the full path of the selection"),
                        ("Ctrl+A", "select every result"),
                        ("Del", "delete the selected items (asks first)"),
                        ("Ctrl+F / Esc", "focus the name search / close or clear"),
                        ("Tab", "switch between the search box and the results"),
                        ("F2", "toggle the preview pane"),
                        ("F5", "Re-index everything"),
                        ("Ctrl+,", "open settings"),
                        ("? / Ctrl+/", "keyboard map"),
                        (
                            "Double Ctrl",
                            "bring the main window forward while running in the tray",
                        ),
                    ];
                    egui::Grid::new("keys")
                        .striped(true)
                        .num_columns(2)
                        .show(ui, |ui| {
                            for (k, d) in keys {
                                ui.monospace(*k);
                                ui.label(*d);
                                ui.end_row();
                            }
                        });
                    // The hotkey and the bar exist on Windows only.
                    if cfg!(windows) {
                        ui.add_space(10.0);
                        ui.strong("Quick search bar");
                        ui.label(format!(
                            "{} opens it from anywhere (File > Settings to change or turn off).",
                            self.hotkey
                        ));
                        let bar_keys: &[(&str, &str)] = &[
                            ("Up / Down", "move the selection"),
                            ("Enter", "open"),
                            ("Ctrl+Enter", "show in folder"),
                            ("Shift+Enter", "show all results in this window"),
                            ("Ctrl+Shift+C", "copy full path"),
                            ("Esc", "close the bar"),
                        ];
                        egui::Grid::new("bar-keys")
                            .striped(true)
                            .num_columns(2)
                            .show(ui, |ui| {
                                for (k, d) in bar_keys {
                                    ui.monospace(*k);
                                    ui.label(*d);
                                    ui.end_row();
                                }
                            });
                    }
                });
            });
        self.show_help = open;
    }

    fn keymap_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_keymap;
        egui::Window::new("Keyboard map")
            .open(&mut open)
            .default_width(680.0)
            .default_height(500.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("Keyboard map");
                    ui.weak("Press ? or Ctrl+/ to toggle it; Esc closes it.");
                });
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let groups: &[(&str, &[(&str, &str)])] = &[
                        (
                            "Search",
                            &[
                                ("Ctrl+F", "Focus the name search"),
                                (
                                    "Esc",
                                    "Close a dialog; clear content search, then the name search",
                                ),
                                ("Tab", "Move between search and results"),
                                ("Ctrl+,", "Open settings"),
                            ],
                        ),
                        (
                            "Content search",
                            &[
                                ("Type", "Search inside the files of the results"),
                                ("Esc", "Clear the content search"),
                                ("Click", "Select the matching file in the results"),
                            ],
                        ),
                        (
                            "Results",
                            &[
                                ("Up Down", "Move the selection"),
                                ("PgUp PgDn", "Move a page"),
                                ("Ctrl+Home End", "First or last result"),
                                ("Ctrl+A", "Select every result"),
                                ("Ctrl+click", "Add or remove one row"),
                                ("Shift+click", "Select a range"),
                                ("Enter", "Open"),
                                ("Ctrl+Enter", "Show in folder"),
                                ("Alt+Enter", "Properties"),
                                ("Ctrl+Shift+C", "Copy the full path of the selection"),
                                ("Delete", "Delete the selected items (asks first)"),
                            ],
                        ),
                        (
                            "Preview & edit",
                            &[
                                ("F2", "Toggle the preview pane"),
                                ("F4", "Edit in the preview pane"),
                                ("Ctrl+S", "Save the file being edited"),
                                ("Ctrl+E", "Open in the external editor"),
                            ],
                        ),
                        (
                            "View & help",
                            &[
                                ("F5", "Re-index everything"),
                                ("F1", "Search syntax & shortcuts"),
                                ("?", "Toggle this keyboard map"),
                                ("Ctrl+/", "Toggle this keyboard map"),
                            ],
                        ),
                        (
                            "Quick search (Windows)",
                            &[
                                ("Alt+Space", "Open the quick search bar"),
                                ("Up Down", "Move the selection"),
                                ("Enter", "Open"),
                                ("Ctrl+Enter", "Show in folder"),
                                ("Shift+Enter", "Show all results in this window"),
                                ("Esc", "Close the bar"),
                            ],
                        ),
                    ];
                    ui.columns(2, |columns| {
                        for (index, (title, rows)) in groups.iter().enumerate() {
                            let ui = &mut columns[index % 2];
                            ui.label(RichText::new(*title).strong().color(theme::accent()));
                            ui.add_space(2.0);
                            egui::Grid::new(format!("keymap-{index}"))
                                .num_columns(2)
                                .spacing([14.0, 7.0])
                                .show(ui, |ui| {
                                    for (keys, action) in *rows {
                                        shortcut_caps(ui, keys);
                                        ui.label(*action);
                                        ui.end_row();
                                    }
                                });
                            ui.add_space(12.0);
                        }
                    });
                });
            });
        self.show_keymap = open;
    }
}

fn shortcut_caps(ui: &mut egui::Ui, keys: &str) {
    ui.horizontal(|ui| {
        let mut first = true;
        for part in keys.split(['+', ' ']).filter(|part| !part.is_empty()) {
            if !first {
                ui.label(RichText::new("+").color(theme::faint()));
            }
            keycap(ui, part);
            first = false;
        }
    });
}

fn keycap(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(theme::widget())
        .stroke(Stroke::new(1.0_f32, theme::border_light()))
        .corner_radius(5)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .monospace()
                    .size(11.0)
                    .color(theme::text()),
            );
        });
}

/// Generated date filters offered by the ribbon.
const DATE_TERMS: &[(&str, &str)] = &[
    ("Modified today", "dm:today"),
    ("Modified in the last 7 days", "dm:7d"),
    ("Modified in the last 30 days", "dm:30d"),
    ("Modified in the last year", "dm:1y"),
];

/// Generated size filters offered by the ribbon.
const SIZE_TERMS: &[(&str, &str)] = &[
    ("Empty files", "size:empty"),
    ("Smaller than 1 MB", "size:<1mb"),
    ("Larger than 10 MB", "size:>10mb"),
    ("Larger than 100 MB", "size:>100mb"),
    ("Larger than 1 GB", "size:>1gb"),
];

fn sort_label(key: SortKey) -> &'static str {
    match key {
        SortKey::Name => "Name",
        SortKey::Path => "Folder path",
        SortKey::Size => "Size",
        SortKey::Modified => "Last modified",
        SortKey::Extension => "File extension",
        SortKey::Attributes => "Attributes",
        SortKey::Kind => "Type",
        SortKey::Owner => "Owner",
        SortKey::Accessed => "Last accessed",
        SortKey::Created => "Creation date",
        SortKey::Tags => "Tags",
        SortKey::Checksum => "MD5 checksum",
        SortKey::Permissions => "Permissions",
    }
}

/// The query sent to the search engine: the typed text plus the filter chips.
fn compose_query(
    query: &str,
    types: &[String],
    include_files: bool,
    include_folders: bool,
) -> String {
    let mut text = query.trim().to_string();
    if !types.is_empty() {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str("ext:");
        text.push_str(&types.join(";"));
    }
    match (include_files, include_folders) {
        (true, true) => {}
        (true, false) => text.push_str(" file:"),
        (false, true) => text.push_str(" folder:"),
        // Nothing is neither a file nor a folder: say so rather than ignoring the filters.
        (false, false) => text.push_str(" file: !file:"),
    }
    text
}

/// A path for display: the verbatim prefix the file-system calls need is not shown.
fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
}

/// The folder part of a displayed path.
fn folder_of(path: &str) -> String {
    path.rsplit_once(crate::util::SEP)
        .map_or_else(String::new, |(folder, _)| folder.to_string())
}

/// A removable filter chip; returns whether its × was clicked.
fn chip(ui: &mut egui::Ui, label: &str) -> bool {
    let mut remove = false;
    egui::Frame::new()
        .fill(theme::accent_dim())
        .corner_radius(egui::CornerRadius::same(9))
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(label).size(11.0).color(theme::text()));
                if ui
                    .add(egui::Button::new(RichText::new("×").size(9.0)).frame(false))
                    .on_hover_text("Remove this filter")
                    .clicked()
                {
                    remove = true;
                }
            });
        });
    remove
}

/// A size for the results table: either the automatic unit or the exact byte count.
fn size_text(bytes: u64, automatic: bool) -> String {
    if automatic {
        format_size(bytes)
    } else {
        format!("{} bytes", group_digits(bytes as usize))
    }
}

/// A date for the results table in the format chosen in the View tab.
/// Shows an extra-column value, "…" while the background worker has not answered yet and "—"
/// when the file has no value for that column.
fn extra_cell(
    ui: &mut egui::Ui,
    info: Option<&ExtraInfo>,
    pick: impl FnOnce(&ExtraInfo) -> Option<&str>,
) {
    let text = match info {
        None => "…".to_string(),
        Some(info) => pick(info).unwrap_or("—").to_string(),
    };
    let response = ui.add(egui::Label::new(text.clone()).truncate().selectable(false));
    if text.len() > 14 {
        response.on_hover_text(text);
    }
}

/// A timestamp column shows "—" when the index has no time for it.
fn time_or_dash(ft: i64, offset: i64, format: TimeFormat) -> String {
    if ft <= 0 {
        "—".to_string()
    } else {
        time_text(ft, offset, format)
    }
}

fn time_text(ft: i64, offset: i64, format: TimeFormat) -> String {
    match format {
        TimeFormat::DateTime => format_filetime(ft, offset),
        TimeFormat::DateOnly => {
            let text = format_filetime(ft, offset);
            text.get(..10).unwrap_or(&text).to_string()
        }
        TimeFormat::Relative => relative_time(ft, now_filetime()),
    }
}

/// "3 min ago" and friends; the index only keeps the last write time, so this is approximate.
fn relative_time(ft: i64, now: i64) -> String {
    if ft <= 0 {
        return String::new();
    }
    let seconds = (now - ft).max(0) / TICKS_PER_SEC;
    match seconds {
        0..=59 => "just now".to_string(),
        s if s < 3600 => format!("{} min ago", s / 60),
        s if s < 86_400 => format!("{} h ago", s / 3600),
        s if s < 30 * 86_400 => format!("{} d ago", s / 86_400),
        s if s < 365 * 86_400 => format!("{} mo ago", s / (30 * 86_400)),
        s => format!("{} y ago", s / (365 * 86_400)),
    }
}

fn attributes_text(attrs: u32) -> String {
    let mut parts = Vec::new();
    if attrs & ATTR_HIDDEN != 0 {
        parts.push("Hidden");
    }
    if attrs & ATTR_SYSTEM != 0 {
        parts.push("System");
    }
    if attrs & crate::index::ATTR_REPARSE_POINT != 0 {
        parts.push("Link");
    }
    if parts.is_empty() {
        "—".to_string()
    } else {
        parts.join(", ")
    }
}

/// The type shown in the "Type" column: "File folder" or "<EXT> File".
/// The visible columns in the user's order; never empty, so the table always has a column.
fn visible_columns(columns: Columns, order: &[ColumnKind]) -> Vec<ColumnKind> {
    let list: Vec<ColumnKind> = order
        .iter()
        .copied()
        .filter(|kind| columns.shows(*kind))
        .collect();
    if list.is_empty() {
        vec![ColumnKind::Name]
    } else {
        list
    }
}

/// Stores the column order as the same one-letter keys the visibility string uses.
fn encode_column_order(order: &[ColumnKind]) -> String {
    order.iter().map(|kind| kind.key_char()).collect()
}

/// Reads a stored column order, keeping every known column exactly once and appending any that
/// the saved value does not mention.
fn decode_column_order(text: &str) -> Vec<ColumnKind> {
    let mut order = Vec::with_capacity(ColumnKind::ALL.len());
    for c in text.chars() {
        if let Some(kind) = ColumnKind::from_key_char(c)
            && !order.contains(&kind)
        {
            order.push(kind);
        }
    }
    for kind in ColumnKind::ALL {
        if !order.contains(&kind) {
            order.push(kind);
        }
    }
    order
}

/// Moves `from` so it sits where `to` was. A rightward drag lands after the target and a
/// leftward one before it, which is what the pointer movement reads as.
fn move_column(order: &mut Vec<ColumnKind>, from: ColumnKind, to: ColumnKind) {
    let Some(from_at) = order.iter().position(|kind| *kind == from) else {
        return;
    };
    let Some(to_at) = order.iter().position(|kind| *kind == to) else {
        return;
    };
    if from_at == to_at {
        return;
    }
    let moved = order.remove(from_at);
    order.insert(to_at.min(order.len()), moved);
}

/// The default folder table: drives and the standard user folders are indexed, the usual
/// system folders are skipped.
fn default_folder_rules(drives: &[Drive]) -> Vec<FolderRule> {
    let mut rules: Vec<FolderRule> = Vec::new();
    let mut push_rule = |path: PathBuf, action: FolderAction| {
        if !rules.iter().any(|rule| rule.path == path) {
            rules.push(FolderRule {
                path,
                action,
                priority: false,
            });
        }
    };
    for drive in drives.iter().filter(|drive| !drive.is_extra()) {
        push_rule(
            PathBuf::from(format!("{}:\\", drive.letter)),
            FolderAction::Include,
        );
    }
    if let Some(profile) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let profile = PathBuf::from(profile);
        for name in [
            "Desktop",
            "Documents",
            "Downloads",
            "Music",
            "Pictures",
            "Videos",
        ] {
            let path = profile.join(name);
            if path.is_dir() {
                push_rule(path, FolderAction::Include);
            }
        }
    }
    for drive in drives.iter().filter(|drive| !drive.is_extra()) {
        let root = format!("{}:\\", drive.letter);
        for name in [
            "Config.Msi",
            "Program Files",
            "Program Files (x86)",
            "ProgramData",
            "Windows",
            "Windows.old",
        ] {
            let path = PathBuf::from(format!("{root}{name}"));
            if path.is_dir() {
                push_rule(path, FolderAction::Skip);
            }
        }
    }
    rules
}

fn encode_folder_rules(rules: &[FolderRule]) -> String {
    rules
        .iter()
        .map(|rule| {
            let action = match rule.action {
                FolderAction::Include => "include",
                FolderAction::Skip => "skip",
            };
            format!(
                "{action}\t{}\t{}",
                if rule.priority { "1" } else { "0" },
                rule.path.to_string_lossy().replace(['\t', '\n', '\r'], " ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn decode_folder_rules(text: &str) -> Vec<FolderRule> {
    let mut rules = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(3, '\t');
        let Some(action) = parts.next() else { continue };
        let Some(priority) = parts.next() else {
            continue;
        };
        let Some(path) = parts.next() else { continue };
        if path.is_empty() {
            continue;
        }
        let action = match action {
            "skip" => FolderAction::Skip,
            _ => FolderAction::Include,
        };
        rules.push(FolderRule {
            path: PathBuf::from(path),
            action,
            priority: priority == "1",
        });
    }
    rules
}

fn browser_flag_bit(byte: u8) -> u8 {
    match byte {
        b'a' => 1 << 0, // Chrome favorites
        b'b' => 1 << 1, // Chrome history
        b'c' => 1 << 2, // Edge favorites
        b'd' => 1 << 3, // Edge history
        b'e' => 1 << 4, // Firefox favorites
        b'f' => 1 << 5, // Firefox history
        _ => 0,
    }
}

fn encode_browser_flags(bits: u8) -> String {
    const CHARS: [(u8, char); 6] = [
        (1 << 0, 'a'),
        (1 << 1, 'b'),
        (1 << 2, 'c'),
        (1 << 3, 'd'),
        (1 << 4, 'e'),
        (1 << 5, 'f'),
    ];
    CHARS
        .iter()
        .filter(|(bit, _)| bits & bit != 0)
        .map(|(_, ch)| *ch)
        .collect()
}

fn advanced_flag_bit(byte: u8) -> u8 {
    match byte {
        b'w' => 1 << 0, // start with Windows
        b'h' => 1 << 1, // save search history
        b's' => 1 << 2, // search as you type
        _ => 0,
    }
}

fn encode_advanced_flags(bits: u8) -> String {
    const CHARS: [(u8, char); 3] = [(1 << 0, 'w'), (1 << 1, 'h'), (1 << 2, 's')];
    CHARS
        .iter()
        .filter(|(bit, _)| bits & bit != 0)
        .map(|(_, ch)| *ch)
        .collect()
}

/// Adds or removes H-DesktopSearch from the current user's Windows startup entries.
fn set_start_with_windows(enable: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::{
            HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
            RegSetValueExW,
        };
        let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() };
        let subkey = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let value = wide("H-DesktopSearch");
        let mut key = std::ptr::null_mut();
        // SAFETY: `subkey` is null-terminated and `key` is writable.
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut key,
            )
        };
        if opened != 0 {
            return Err(format!("cannot open the startup registry key ({opened})"));
        }
        let result = if enable {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let command = format!("\"{}\"", exe.display());
            let bytes = wide(&command);
            // SAFETY: `key` is open for writing and the value buffer outlives the call.
            unsafe {
                RegSetValueExW(
                    key,
                    value.as_ptr(),
                    0,
                    REG_SZ,
                    bytes.as_ptr().cast(),
                    (bytes.len() * 2) as u32,
                )
            }
        } else {
            // SAFETY: `key` is open for writing and `value` is null-terminated.
            unsafe { RegDeleteValueW(key, value.as_ptr()) }
        };
        // SAFETY: `key` came from RegOpenKeyExW and is closed once.
        unsafe { RegCloseKey(key) };
        if result == 0 || result == 2 {
            Ok(())
        } else {
            Err(format!("startup registry update failed ({result})"))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = enable;
        Err("starting with the system is only supported on Windows".into())
    }
}

/// The drive-root letter of a path like `C:\`, not of an ordinary folder.
fn drive_root_letter(path: &Path) -> Option<char> {
    let text = path.to_string_lossy();
    let chars: Vec<char> = text.chars().collect();
    if chars.len() == 3
        && chars[0].is_ascii_alphabetic()
        && chars[1] == ':'
        && std::path::is_separator(chars[2])
    {
        Some(chars[0].to_ascii_uppercase())
    } else {
        None
    }
}

/// Reads the displayed results into the category tab counts.
fn category_counts(index: &Index, hits: &[Hit]) -> [usize; 9] {
    let mut counts = [0usize; 9];
    let in_group = |ext: &str, group: &str| match group {
        "pictures" => matches!(
            ext,
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "bmp"
                | "webp"
                | "ico"
                | "svg"
                | "tif"
                | "tiff"
                | "heic"
        ),
        "music" => matches!(
            ext,
            "mp3" | "wav" | "flac" | "aac" | "ogg" | "wma" | "m4a" | "opus" | "mid" | "midi"
        ),
        "videos" => matches!(
            ext,
            "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "flv" | "mpg" | "mpeg" | "m4v"
        ),
        "documents" => matches!(
            ext,
            "pdf"
                | "doc"
                | "docx"
                | "odt"
                | "rtf"
                | "txt"
                | "md"
                | "xls"
                | "xlsx"
                | "ods"
                | "csv"
                | "tsv"
                | "ppt"
                | "pptx"
                | "odp"
        ),
        "archives" => matches!(
            ext,
            "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "iso" | "cab"
        ),
        "code" => matches!(
            ext,
            "rs" | "c"
                | "h"
                | "cpp"
                | "hpp"
                | "cs"
                | "java"
                | "js"
                | "ts"
                | "tsx"
                | "jsx"
                | "py"
                | "go"
                | "rb"
                | "php"
                | "swift"
                | "kt"
                | "kts"
                | "html"
                | "css"
                | "scss"
                | "json"
                | "xml"
                | "yml"
                | "yaml"
                | "toml"
                | "sql"
                | "sh"
                | "bat"
                | "cmd"
                | "ps1"
                | "lua"
                | "pl"
        ),
        _ => false,
    };
    for hit in hits {
        let v = index.volume(hit.vol);
        let e = v.entry(hit.idx);
        counts[0] += 1;
        if e.is_dir() {
            counts[2] += 1;
            continue;
        }
        counts[1] += 1;
        let name = v.lower_name(hit.idx);
        let ext = name
            .rsplit_once('.')
            .filter(|(stem, ext)| !stem.is_empty() && !ext.is_empty())
            .map_or("", |(_, ext)| ext);
        for (slot, group) in [
            (3, "pictures"),
            (4, "music"),
            (5, "videos"),
            (6, "documents"),
            (7, "archives"),
            (8, "code"),
        ] {
            if in_group(ext, group) {
                counts[slot] += 1;
            }
        }
    }
    counts
}

/// The index of the column that absorbs the table's free width.
///
/// The folder path flexes first: names keep a readable width of their own, and the fixed columns
/// to their right are never pushed off the edge. A table without a path column flexes its last
/// column, and an empty table has nothing to flex.
fn flex_column(columns: &[ColumnKind]) -> usize {
    columns
        .iter()
        .position(|kind| *kind == ColumnKind::Folder)
        .unwrap_or_else(|| columns.len().saturating_sub(1))
}

/// Whether a column grows and shrinks with the window instead of keeping its preferred width.
///
/// The name and the folder path are the two columns whose content has no useful fixed width, so
/// they share the surplus or the shortfall; every other column holds its own.
fn is_flexible(kind: ColumnKind) -> bool {
    matches!(kind, ColumnKind::Name | ColumnKind::Folder)
}

/// The width of every column, filling `available` as far as the preferred widths allow.
///
/// Each column starts at its preferred width. The flexible ones then share what is left, or give
/// up the shortfall, in proportion to those widths, so the table neither leaves a gap at the
/// right edge nor pushes a column out of sight. A flexible column stops at its minimum, and its
/// leftover share moves to the ones that still have room; only when every flexible column is at
/// its minimum does the table overflow, which the table clips.
fn column_widths(columns: &[ColumnKind], available: f32) -> Vec<f32> {
    let preferred: Vec<f32> = columns.iter().map(|kind| kind.width().0).collect();
    let least: Vec<f32> = columns.iter().map(|kind| kind.width().1).collect();
    let mut widths = preferred.clone();
    let mut open: Vec<usize> = (0..columns.len())
        .filter(|&i| is_flexible(columns[i]))
        .collect();
    if open.is_empty() && !columns.is_empty() {
        // A table with no flexible column grows from the one [`flex_column`] names.
        open.push(flex_column(columns));
    }
    let fixed: f32 = (0..columns.len())
        .filter(|i| !open.contains(i))
        .map(|i| preferred[i])
        .sum();
    let mut budget = (available - fixed).max(0.0);
    // A column clamped to its minimum leaves the rest of its share free for the others, so the
    // distribution repeats until nothing more clamps.
    while !open.is_empty() {
        let weight: f32 = open.iter().map(|&i| preferred[i]).sum();
        if weight <= 0.0 {
            break;
        }
        let clamped: Vec<usize> = open
            .iter()
            .copied()
            .filter(|&i| budget * preferred[i] / weight < least[i])
            .collect();
        if clamped.is_empty() {
            for &i in &open {
                widths[i] = budget * preferred[i] / weight;
            }
            break;
        }
        for i in clamped {
            widths[i] = least[i];
            budget = (budget - least[i]).max(0.0);
            open.retain(|&j| j != i);
        }
    }
    let total: f32 = widths.iter().sum();
    if total > available && available > 0.0 && !widths.is_empty() {
        // Too many columns for the pane: shrink every column proportionally down to a small floor
        // rather than letting the table draw under the preview pane. Columns stay inside the
        // result pane and are clipped there.
        let floor = 22.0_f32.min(available / widths.len() as f32);
        let mut excess = total - available;
        for _ in 0..widths.len() + 1 {
            if excess <= 0.01 {
                break;
            }
            let room: f32 = widths.iter().map(|width| (width - floor).max(0.0)).sum();
            if room <= 0.0 {
                break;
            }
            let take_total = excess.min(room);
            for width in &mut widths {
                let extra = (*width - floor).max(0.0);
                *width -= extra * take_total / room;
            }
            excess = widths.iter().sum::<f32>() - available;
        }
    }
    widths
}

/// Whether an extension is an audio format the preview can play.
fn is_audio_extension(ext: &str) -> bool {
    matches!(
        ext,
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "wma" | "m4a" | "opus" | "mid" | "midi"
    )
}

/// Whether an extension is a video format the preview can hand to the media player.
fn is_video_extension(ext: &str) -> bool {
    matches!(
        ext,
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "flv" | "mpg" | "mpeg" | "m4v"
    )
}

/// A short name for a thumbnail card, with an ellipsis when it does not fit.
fn elide_name(name: &str, limit: usize) -> String {
    if name.chars().count() <= limit {
        name.to_string()
    } else {
        let mut out: String = name.chars().take(limit.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn kind_text(name: &str, is_dir: bool) -> String {
    if is_dir {
        return "File folder".to_string();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.chars().count() <= 12 => {
            format!("{} File", ext.to_uppercase())
        }
        _ => "File".to_string(),
    }
}

/// Draws a matching line with the matched text highlighted.
fn highlighted_snippet(ui: &mut egui::Ui, snippet: &str, start: usize, len: usize) {
    let mut chars = snippet.chars();
    let before: String = chars.by_ref().take(start).collect();
    let hit: String = chars.by_ref().take(len).collect();
    let after: String = chars.collect();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if !before.is_empty() {
            ui.label(RichText::new(before).monospace().color(theme::muted()));
        }
        if !hit.is_empty() {
            ui.label(
                RichText::new(hit)
                    .monospace()
                    .color(theme::text())
                    .background_color(theme::accent_dim())
                    .strong(),
            );
        }
        if !after.is_empty() {
            ui.label(RichText::new(after).monospace().color(theme::muted()));
        }
    });
}

/// Draws the shell icon for `name` inside `rect`, falling back to the painted vector mark with
/// `fallback` when the shell has no icon to give.
///
/// Shell icons are bitmaps: on a half-pixel boundary they are resampled and go soft, so the box
/// is snapped to whole points before the texture is drawn into it.
fn paint_shell_icon(
    ui: &egui::Ui,
    shell_icons: &mut ShellIcons,
    rect: egui::Rect,
    name: &str,
    is_dir: bool,
    fallback: Color32,
) {
    let snapped = egui::Rect::from_min_size(rect.min.round(), rect.size());
    match shell_icons.get(ui.ctx(), name, is_dir) {
        Some(texture) => {
            ui.painter().image(
                texture.id(),
                snapped,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => icons::paint(
            ui.painter(),
            rect.shrink(1.0),
            icons::for_file(name, is_dir),
            fallback,
        ),
    }
}

/// Writes a rendered frame as a PNG (`HDS_SCREENSHOT`).
fn save_png(path: &str, image: &egui::ColorImage) -> std::io::Result<()> {
    let [width, height] = image.size;
    let mut bytes = Vec::with_capacity(width * height * 4);
    for pixel in &image.pixels {
        bytes.extend_from_slice(&pixel.to_array());
    }
    let rgba = image::RgbaImage::from_raw(width as u32, height as u32, bytes)
        .ok_or_else(|| std::io::Error::other("the frame's size does not match its pixels"))?;
    rgba.save(path)
        .map_err(|error| std::io::Error::other(error.to_string()))
}

/// Uploads a decoded preview image as a texture, once per preview.
fn upload_preview(ctx: &egui::Context, image: &mut ImagePreview) {
    if let Some(pixels) = image.pixels.take() {
        image.texture =
            Some(ctx.load_texture("preview-image", pixels, egui::TextureOptions::LINEAR));
    }
}

/// The ribbon mark that stands for a file kind on a card with no preview.
fn kind_icon(kind: &str) -> Icon {
    match kind {
        "PDF document" => Icon::Pdf,
        "Word document" => Icon::Word,
        "Spreadsheet" => Icon::Sheet,
        "Presentation" => Icon::Slides,
        "Archive" => Icon::Zip,
        "Program" => Icon::Exe,
        "Video" => Icon::Video,
        "Audio" => Icon::Audio,
        _ => Icon::Document,
    }
}

fn show_content(
    ui: &mut egui::Ui,
    content: &mut Content,
    shell_icons: &mut ShellIcons,
) -> Option<usize> {
    let mut page_request = None;
    // Uploaded once; the texture is freed when the preview is replaced.
    match content {
        Content::Image(image) => upload_preview(ui.ctx(), image),
        Content::Thumbnail { image, .. } => upload_preview(ui.ctx(), image),
        Content::PdfPage { image, .. } => upload_preview(ui.ctx(), image),
        Content::Audio {
            image: Some(image), ..
        } => upload_preview(ui.ctx(), image),
        _ => {}
    }
    match &*content {
        Content::Text { text, truncated } => {
            if *truncated {
                ui.weak("Showing the beginning of the file.");
            }
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                let mut view: &str = text;
                ui.add(
                    egui::TextEdit::multiline(&mut view)
                        .id(egui::Id::unique(PREVIEW_TEXT_ID))
                        .code_editor()
                        .desired_width(f32::INFINITY),
                );
            });
        }
        Content::Image(image) => {
            if let Some(texture) = &image.texture {
                egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                    ui.add(
                        egui::Image::new(texture)
                            .max_size(ui.available_size())
                            .maintain_aspect_ratio(true),
                    );
                });
            }
        }
        Content::PdfPage {
            kind,
            pages,
            page,
            image,
        } => {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(*page > 0, egui::Button::new("Previous"))
                    .on_hover_text("Previous page")
                    .clicked()
                {
                    page_request = Some(page.saturating_sub(1));
                }
                ui.label(
                    RichText::new(format!(
                        "Page {} of {}",
                        group_digits(*page + 1),
                        group_digits(*pages)
                    ))
                    .strong(),
                );
                if ui
                    .add_enabled(*page + 1 < *pages, egui::Button::new("Next"))
                    .on_hover_text("Next page")
                    .clicked()
                {
                    page_request = Some(*page + 1);
                }
            });
            ui.add_space(4.0);
            if let Some(texture) = &image.texture {
                let avail = ui.available_size();
                let max = egui::vec2((avail.x - 28.0).max(120.0), (avail.y - 72.0).max(120.0));
                egui::ScrollArea::both()
                    .auto_shrink(false)
                    .id_salt("preview_pdf")
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            egui::Frame::new()
                                .fill(Color32::WHITE)
                                .stroke(Stroke::new(1.0, theme::border_light()))
                                .corner_radius(2)
                                .inner_margin(4)
                                .shadow(egui::epaint::Shadow {
                                    offset: [0, 1],
                                    blur: 4,
                                    spread: 0,
                                    color: Color32::from_black_alpha(28),
                                })
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Image::new(texture)
                                            .max_size(max)
                                            .maintain_aspect_ratio(true),
                                    );
                                });
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!(
                                    "{}  ·  page {} of {}",
                                    kind,
                                    group_digits(*page + 1),
                                    group_digits(*pages)
                                ))
                                .small()
                                .color(theme::muted()),
                            );
                        });
                    });
            }
        }
        Content::Thumbnail { kind, image } => {
            if let Some(texture) = &image.texture {
                let avail = ui.available_size();
                let max = egui::vec2((avail.x - 24.0).max(96.0), (avail.y - 54.0).max(96.0));
                egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        egui::Frame::new()
                            .fill(theme::panel_2())
                            .stroke(Stroke::new(1.0, theme::border()))
                            .corner_radius(3)
                            .inner_margin(8)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Image::new(texture)
                                        .max_size(max)
                                        .maintain_aspect_ratio(true),
                                );
                            });
                        ui.add_space(8.0);
                        ui.label(RichText::new(*kind).color(theme::muted()));
                    });
                });
            }
        }
        Content::Document {
            kind,
            text,
            truncated,
            note,
        } => {
            ui.label(RichText::new(*kind).small().strong());
            ui.label(RichText::new(*note).small().color(theme::muted()));
            if *truncated {
                ui.weak("Showing the beginning of the document.");
            }
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .id_salt("preview_document")
                .show(ui, |ui| {
                    let mut view: &str = text;
                    ui.add(
                        egui::TextEdit::multiline(&mut view)
                            .id(egui::Id::unique(DOCUMENT_TEXT_ID))
                            .desired_width(f32::INFINITY),
                    );
                });
        }
        Content::Audio {
            title,
            artist,
            album,
            details,
            image,
        } => {
            ui.add_space(4.0);
            if let Some(texture) = image.as_ref().and_then(|image| image.texture.as_ref()) {
                ui.vertical_centered(|ui| {
                    egui::Frame::new()
                        .fill(theme::panel_2())
                        .stroke(Stroke::new(1.0, theme::border()))
                        .corner_radius(4)
                        .inner_margin(6)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Image::new(texture)
                                    .max_size(egui::vec2(
                                        (ui.available_width() - 16.0).max(120.0),
                                        260.0,
                                    ))
                                    .maintain_aspect_ratio(true)
                                    .corner_radius(2),
                            );
                        });
                });
                ui.add_space(10.0);
            } else {
                ui.vertical_centered(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(64.0, 64.0), egui::Sense::hover());
                    ui.painter()
                        .circle_filled(rect.center(), 32.0, theme::accent_dim());
                    icons::paint(
                        ui.painter(),
                        rect.shrink(16.0),
                        Icon::Audio,
                        theme::accent(),
                    );
                });
                ui.add_space(8.0);
            }
            if let Some(title) = title {
                ui.add(egui::Label::new(RichText::new(title).heading()).wrap());
            }
            if let Some(artist) = artist {
                ui.add(egui::Label::new(RichText::new(artist).size(14.0)).wrap());
            }
            if let Some(album) = album {
                ui.add(egui::Label::new(RichText::new(album).color(theme::muted())).wrap());
            }
            if title.is_none() && artist.is_none() && album.is_none() {
                ui.label(
                    RichText::new("No title, artist or album tags in this file.")
                        .color(theme::muted()),
                );
            }
            ui.add_space(6.0);
            ui.label(RichText::new(details).small().color(theme::muted()));
        }
        Content::Binary { kind, dump } => {
            ui.add_space(10.0);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(52.0, 52.0), egui::Sense::hover());
            ui.painter()
                .circle_filled(rect.center(), 26.0, theme::accent_dim());
            icons::paint(
                ui.painter(),
                rect.shrink(13.0),
                kind_icon(kind),
                theme::accent(),
            );
            ui.add_space(10.0);
            ui.label(RichText::new(*kind).strong().size(15.0));
            ui.label(
                RichText::new(
                    "No preview is available for this file. Open it in its own application to \
                     see it.",
                )
                .color(theme::muted()),
            );
            ui.add_space(8.0);
            // The bytes are still there for whoever needs them, but they are not the preview.
            egui::CollapsingHeader::new("Show the first bytes as a hex dump")
                .default_open(false)
                .show(ui, |ui| {
                    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(dump).monospace()).extend());
                    });
                });
        }
        Content::Directory { entries, total } => {
            ui.weak(format!("{} items", group_digits(*total)));
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    for (is_dir, name) in entries {
                        ui.horizontal(|ui| {
                            let (icon_rect, _) = ui
                                .allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                            paint_shell_icon(
                                ui,
                                shell_icons,
                                icon_rect,
                                name,
                                *is_dir,
                                theme::muted(),
                            );
                            ui.add_space(2.0);
                            ui.label(name);
                        });
                    }
                    if *total > entries.len() {
                        ui.weak(format!("… {} more", total - entries.len()));
                    }
                });
        }
        Content::Message(msg) => {
            ui.weak(msg);
        }
    }
    page_request
}

fn app_mark(ui: &mut egui::Ui, logo: &egui::TextureHandle) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
    let snapped = egui::Rect::from_min_size(rect.min.round(), rect.size());
    ui.painter().image(
        logo.id(),
        snapped,
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
}

fn drive_chip(ui: &mut egui::Ui, s: &crate::indexer::VolumeStatus) {
    use std::sync::atomic::Ordering;
    // Extra folders are shown by name; a drive by its letter.
    let (letter, full) = match &s.drive.root {
        Some(p) => {
            let full = p.display().to_string();
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| full.clone());
            (name, Some(full))
        }
        None => (volume_name(s.drive.letter), None),
    };
    let progress = s.progress.load(Ordering::Relaxed);
    let total = s.total.load(Ordering::Relaxed);
    let (text, color, mut tip) = match &s.phase {
        Phase::Waiting => (format!("{letter} …"), None, "Waiting".to_string()),
        Phase::Indexing(Source::Mft) => {
            let pct = (progress * 100).checked_div(total).unwrap_or(0);
            (
                format!("{letter} {pct}%"),
                None,
                "Reading the NTFS master file table".to_string(),
            )
        }
        Phase::Indexing(Source::Walk) => (
            format!("{letter} {}", group_digits(progress)),
            None,
            if cfg!(windows) {
                "Scanning folders (run as administrator for much faster indexing)"
            } else {
                "Scanning folders"
            }
            .to_string(),
        ),
        Phase::Ready => {
            let mut tip = format!("{} entries", group_digits(s.entries));
            if let Some(src) = s.source {
                tip.push_str(&format!(" · {}", src.label()));
            }
            if let Some(at) = s.built_at {
                tip.push_str(&format!(" · indexed {}", ago(at)));
            }
            if let Some(t) = s.build_time {
                tip.push_str(&format!(" in {:.1} s", t.as_secs_f64()));
            }
            if s.refreshing {
                tip.push_str(" · refreshing now");
            }
            if s.skipped > 0 {
                tip.push_str(&format!(
                    "\n{} items could not be read and are missing",
                    group_digits(s.skipped)
                ));
            }
            if s.not_followed > 0 {
                tip.push_str(&format!(
                    "\n{} folders (links, mounted drives, system folders, repeated paths) were not entered",
                    group_digits(s.not_followed)
                ));
            }
            if let Some(err) = &s.cache_error {
                tip.push_str(&format!("\nThe index could not be cached: {err}"));
            }
            let mark = if s.refreshing { "..." } else { "ok" };
            (format!("{letter} {mark}"), Some(theme::success()), tip)
        }
        Phase::Failed(err) => (
            format!("{letter} failed"),
            Some(ui.visuals().error_fg_color),
            format!("Indexing failed: {err}"),
        ),
    };
    if let Some(full) = full {
        tip = format!("{full}\n{tip}");
    }
    let mut rt = RichText::new(text).small();
    if let Some(c) = color {
        rt = rt.color(c);
    }
    ui.label(rt).on_hover_text(tip);
    if matches!(s.phase, Phase::Indexing(_)) || s.refreshing {
        ui.spinner();
    }
}

fn ago(t: SystemTime) -> String {
    let secs = t.elapsed().unwrap_or_default().as_secs();
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86_399 => format!("{} h ago", secs / 3600),
        _ => format!("{} days ago", secs / 86_400),
    }
}

fn encode_sort(s: Sort) -> String {
    let key = match s.key {
        SortKey::Name => "name",
        SortKey::Path => "path",
        SortKey::Size => "size",
        SortKey::Modified => "modified",
        SortKey::Extension => "extension",
        SortKey::Attributes => "attributes",
        SortKey::Kind => "type",
        SortKey::Owner => "owner",
        SortKey::Accessed => "accessed",
        SortKey::Created => "created",
        SortKey::Tags => "tags",
        SortKey::Checksum => "checksum",
        SortKey::Permissions => "permissions",
    };
    format!("{key}:{}", if s.descending { "desc" } else { "asc" })
}

fn decode_sort(s: &str) -> Sort {
    let (key, dir) = s.split_once(':').unwrap_or((s, "asc"));
    let key = match key {
        "path" => SortKey::Path,
        "size" => SortKey::Size,
        "modified" => SortKey::Modified,
        "extension" => SortKey::Extension,
        "attributes" => SortKey::Attributes,
        "type" => SortKey::Kind,
        "owner" => SortKey::Owner,
        "accessed" => SortKey::Accessed,
        "created" => SortKey::Created,
        "tags" => SortKey::Tags,
        "checksum" => SortKey::Checksum,
        "permissions" => SortKey::Permissions,
        _ => SortKey::Name,
    };
    Sort {
        key,
        descending: dir == "desc",
    }
}

impl eframe::App for HDesktopSearchApp {
    /// Also runs while the window is hidden, when `ui` does not: everything that has to keep going
    /// then (the tray icon, indexing for the bar, closing) belongs here.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_close_request(ctx);
        self.poll_background(ctx);
        self.poll();
        self.poll_save(ctx);
        self.poll_helper_start();
        self.poll_shell(ctx);
        self.poll_maintenance(ctx);
        self.poll_content();
        self.maybe_start_content();
        if !self.indexer.is_busy() {
            if Instant::now() >= self.next_incremental_refresh {
                self.next_incremental_refresh = Instant::now() + INCREMENTAL_REFRESH_INTERVAL;
                let drives = self.included_drives();
                self.indexer.refresh_incremental(drives);
            }
            ctx.request_repaint_after(INCREMENTAL_REFRESH_INTERVAL);
        }
        if self.content.running {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.extra_cache.poll();

        if self.background.is_some() {
            quick_bar::register(&ctx, &self.quick_bar);
        }
        if self.pending.is_none() && self.editor_confirm.is_none() && !self.close_notice {
            self.handle_keys(&ctx);
        }
        self.poll();
        if self.indexer.is_busy() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }

        egui::Panel::top("menu")
            .frame(egui::Frame::new().fill(theme::panel()))
            .show(ui, |ui| self.ribbon(ui, &ctx));
        egui::Panel::top("search")
            .frame(
                egui::Frame::new()
                    .fill(theme::bg())
                    .inner_margin(egui::Margin::symmetric(10, 2)),
            )
            .show(ui, |ui| self.search_bar(ui));
        egui::Panel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(theme::panel())
                    .inner_margin(egui::Margin::symmetric(10, 3)),
            )
            .show(ui, |ui| self.status_bar(ui, &ctx));
        if self.show_refine {
            egui::Panel::left("refine")
                .resizable(true)
                .default_size(230.0)
                .size_range(170.0..=340.0)
                .frame(
                    egui::Frame::new()
                        .fill(theme::panel())
                        .inner_margin(egui::Margin::symmetric(10, 8)),
                )
                .show(ui, |ui| self.refine_panel(ui));
        }
        if self.show_preview {
            // The results pane always keeps its share of the window: the preview can grow, but
            // never far enough to hide the list it is previewing.
            let (min, max, default) = right_pane_range(ui.available_width());
            egui::Panel::right("preview")
                .resizable(true)
                .size_range(min..=max)
                .default_size(default)
                .frame(
                    egui::Frame::new()
                        .fill(theme::bg())
                        .inner_margin(egui::Margin::symmetric(12, 8)),
                )
                .show(ui, |ui| self.right_pane(ui, &ctx));
        }
        egui::CentralPanel::default().show(ui, |ui| self.results_table(ui, &ctx));

        self.settings_window(&ctx);
        self.help_window(&ctx);
        self.keymap_window(&ctx);
        self.unsaved_modal(&ctx);
        self.editor_confirm_modal(&ctx);
        self.close_notice_modal(&ctx);
        self.show_dialogs(&ctx);

        // Developer aid: `HDS_SCREENSHOT=<path>` writes a rendered frame to that PNG every
        // `SCREENSHOT_EVERY` frames. It needs no desktop access, so it also works when the screen
        // is locked.
        self.frames = self.frames.saturating_add(1);
        if self.debug_screenshot.is_some() {
            // The aid asks for frames, so keep them coming even while the app sits idle.
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if self.frames >= SCREENSHOT_FRAME
            && self.frames.is_multiple_of(SCREENSHOT_EVERY)
            && let Some(path) = self.debug_screenshot.clone()
        {
            ctx.request_screenshot(move |image| {
                if let Err(error) = save_png(&path, &image) {
                    eprintln!("HDS_SCREENSHOT: {path}: {error}");
                }
            });
            ctx.request_repaint();
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(KEY_EDITOR, self.editor.clone());
        storage.set_string(KEY_EXCLUDED, self.excluded.iter().collect());
        storage.set_string(KEY_MAX_AGE, self.max_age_minutes.to_string());
        storage.set_string(
            KEY_PREVIEW,
            if self.show_preview { "1" } else { "0" }.into(),
        );
        let options = options_to_save(self.options, self.options_before_bar);
        let mut flags = String::new();
        if options.match_case {
            flags.push('c');
        }
        if options.match_path {
            flags.push('p');
        }
        if options.regex {
            flags.push('r');
        }
        storage.set_string(KEY_OPTIONS, flags);
        storage.set_string(KEY_SORT, encode_sort(self.sort));
        storage.set_string(KEY_THEME, self.theme.key().into());
        storage.set_string(KEY_SETTINGS_PAGE, self.settings_page.key().into());
        storage.set_string(KEY_FOLDER_RULES, encode_folder_rules(&self.folder_rules));
        storage.set_string(KEY_BROWSER_FLAGS, encode_browser_flags(self.browser_flags));
        storage.set_string(KEY_SCHEDULE_DAYS, self.schedule_days.to_string());
        storage.set_string(KEY_DAILY_TIME, self.daily_index_time.clone());
        storage.set_string(KEY_CLOUD_MAX_MB, self.cloud_max_mb.to_string());
        storage.set_string(
            KEY_ADVANCED_FLAGS,
            encode_advanced_flags(self.advanced_flags),
        );
        storage.set_string(KEY_CATEGORIES, self.categories_to_display.to_string());
        storage.set_string(KEY_VIEW_MODE, self.view_mode.key().into());
        storage.set_string(KEY_RECENT_SEARCHES, self.recent_searches.join("\n"));
        storage.set_string(KEY_REFINE, if self.show_refine { "1" } else { "0" }.into());
        storage.set_string(KEY_EXCLUDED_FOLDERS, join_paths(&self.excluded_folders));
        storage.set_string(KEY_EXTRA_FOLDERS, join_paths(&self.extra_folders));
        storage.set_string(
            KEY_QUICK_SEARCH,
            if self.quick_search { "1" } else { "0" }.into(),
        );
        // Not the field's text, which may be half-typed.
        storage.set_string(KEY_HOTKEY, self.hotkey.to_string());
        storage.set_string(
            KEY_CLOSE_NOTICE_SHOWN,
            if self.close_notice_shown { "1" } else { "0" }.into(),
        );
        storage.set_string(
            KEY_CONTENT_MAX_MB,
            (self.content_options.max_file_bytes / (1024 * 1024)).to_string(),
        );
        storage.set_string(
            KEY_CONTENT_MATCHES,
            self.content_options.max_matches.to_string(),
        );
        storage.set_string(KEY_COLUMNS, self.columns.encode());
        storage.set_string(KEY_COLUMN_ORDER, encode_column_order(&self.column_order));
        let mut kinds = String::new();
        if self.include_files {
            kinds.push('f');
        }
        if self.include_folders {
            kinds.push('d');
        }
        storage.set_string(KEY_KINDS, kinds);
        storage.set_string(KEY_TYPES, self.type_filters.join(","));
        storage.set_string(KEY_RIBBON_TAB, self.tab.label().into());
        storage.set_string(KEY_RIGHT_TAB, self.right_tab.key().into());
        storage.set_string(KEY_AUTO_UNIT, if self.auto_unit { "1" } else { "0" }.into());
        storage.set_string(KEY_TIME_FORMAT, self.time_format.key().into());
        storage.set_string(
            KEY_SAVED_SEARCHES,
            dialogs::encode_saved(&self.saved_searches),
        );
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Asks the background thread to remove the tray icon; main waits briefly for it to finish.
        crate::media::stop_audio();
        self.background = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_comes_once_before_the_first_hide() {
        assert_eq!(
            close_step(true, false, false, true),
            CloseStep::NoticeThenHide
        );
        assert_eq!(close_step(true, false, true, true), CloseStep::Hide);
    }

    #[test]
    fn exiting_never_stops_for_the_notice() {
        assert_eq!(close_step(true, true, false, true), CloseStep::Exit);
        assert_eq!(close_step(false, false, false, true), CloseStep::Exit);
    }

    /// An outside close of a hidden window must not use up the notice where nobody can see it.
    #[test]
    fn a_hidden_window_does_not_use_up_the_notice() {
        assert_eq!(close_step(true, false, false, false), CloseStep::Hide);
    }

    #[test]
    fn an_unchanged_working_hotkey_is_not_registered_again() {
        let alt_space = Hotkey::parse("Alt+Space").unwrap();
        assert_eq!(
            hotkey_edit("alt+space", alt_space, true, true, false),
            HotkeyEdit::Keep
        );
        assert_eq!(
            hotkey_edit("Alt+Space", alt_space, true, false, true),
            HotkeyEdit::Keep
        );
    }

    #[test]
    fn confirming_settings_applies_a_valid_hotkey_and_keeps_the_old_one_for_invalid_text() {
        let old = Hotkey::parse("Alt+Space").unwrap();
        let new = Hotkey::parse("Ctrl+K").unwrap();
        assert_eq!(hotkey_on_confirm("Ctrl+K", old), new);
        assert_eq!(hotkey_on_confirm("not-a-hotkey", old), old);
        assert_eq!(hotkey_on_confirm("Ctrl+", old), old);
    }

    #[test]
    fn a_hotkey_that_failed_is_registered_again() {
        let alt_space = Hotkey::parse("Alt+Space").unwrap();
        assert_eq!(
            hotkey_edit("Alt+Space", alt_space, false, true, false),
            HotkeyEdit::Apply(alt_space)
        );
        // Not each time Settings closes, though, only when the user leaves the field with it.
        assert_eq!(
            hotkey_edit("Alt+Space", alt_space, false, false, true),
            HotkeyEdit::Keep
        );
    }

    #[test]
    fn a_new_hotkey_is_registered_and_a_wrong_one_explained() {
        let alt_space = Hotkey::parse("Alt+Space").unwrap();
        let ctrl_k = Hotkey::parse("Ctrl+K").unwrap();
        assert_eq!(
            hotkey_edit("Ctrl+K", alt_space, true, true, false),
            HotkeyEdit::Apply(ctrl_k)
        );
        assert!(matches!(
            hotkey_edit("Ctrl+", alt_space, true, true, false),
            HotkeyEdit::Invalid(_)
        ));
    }

    #[test]
    fn the_hotkey_waits_while_it_is_typed() {
        let alt_space = Hotkey::parse("Alt+Space").unwrap();
        assert_eq!(
            hotkey_edit("Ctrl+K", alt_space, true, false, false),
            HotkeyEdit::Wait
        );
    }

    /// Closing Settings with the caret still in the field never produces a lost focus.
    #[test]
    fn closing_settings_registers_the_typed_hotkey() {
        let alt_space = Hotkey::parse("Alt+Space").unwrap();
        let ctrl_k = Hotkey::parse("Ctrl+K").unwrap();
        assert_eq!(
            hotkey_edit("Ctrl+K", alt_space, true, false, true),
            HotkeyEdit::Apply(ctrl_k)
        );
    }

    #[test]
    fn closing_settings_on_a_half_typed_hotkey_shows_the_one_in_effect() {
        let alt_space = Hotkey::parse("Alt+Space").unwrap();
        assert_eq!(
            hotkey_edit("Ctrl+", alt_space, true, false, true),
            HotkeyEdit::Keep
        );
        assert_eq!(
            hotkey_edit("Ctrl+", alt_space, false, false, true),
            HotkeyEdit::Keep
        );
    }

    /// `Shift+Enter` from the bar used to overwrite the saved options with the defaults.
    #[test]
    fn a_query_from_the_bar_does_not_replace_the_saved_options() {
        let own = SearchOptions {
            regex: true,
            match_case: true,
            ..Default::default()
        };
        assert_eq!(options_to_save(SearchOptions::default(), Some(own)), own);
        assert_eq!(options_to_save(own, None), own);
    }

    #[test]
    fn options_chosen_after_a_query_from_the_bar_are_saved() {
        let own = SearchOptions {
            regex: true,
            ..Default::default()
        };
        let chosen = SearchOptions {
            match_path: true,
            ..Default::default()
        };
        assert_eq!(options_to_save(chosen, Some(own)), chosen);
    }

    fn tab() -> egui::RawInput {
        egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        }
    }

    /// One frame of the search box, a button after it and another text field, with Tab taken as
    /// `handle_keys` takes it.
    fn frame(
        ctx: &egui::Context,
        input: egui::RawInput,
        query: &mut String,
        other: &mut String,
    ) -> Option<TabMove> {
        let mut moved = None;
        let mut output = ctx.run_ui(input, |ui| {
            moved = take_tab(ui.ctx());
            if moved == Some(TabMove::ToSearchBox) {
                select_all_text(ui.ctx(), egui::Id::unique(SEARCH_BOX_ID), query);
            }
            ui.add(egui::TextEdit::singleline(&mut *query).id(egui::Id::unique(SEARCH_BOX_ID)));
            let _ = ui.button("Next");
            ui.add(egui::TextEdit::singleline(&mut *other).id(egui::Id::unique("other")));
        });
        // No renderer takes the font texture here.
        output.textures_delta.clear();
        moved
    }

    fn focused(ctx: &egui::Context) -> Option<egui::Id> {
        ctx.memory(|m| m.focused())
    }

    /// Tab used to hand the focus from the search box to the next widget in egui's order.
    #[test]
    fn tab_moves_from_the_search_box_to_the_results() {
        let ctx = egui::Context::default();
        let (mut query, mut other) = ("report".to_string(), String::new());
        let _ = frame(&ctx, Default::default(), &mut query, &mut other);
        ctx.memory_mut(|m| m.request_focus(egui::Id::unique(SEARCH_BOX_ID)));
        let _ = frame(&ctx, Default::default(), &mut query, &mut other);

        assert_eq!(
            frame(&ctx, tab(), &mut query, &mut other),
            Some(TabMove::ToResults)
        );
        assert_eq!(focused(&ctx), None);
        let _ = frame(&ctx, Default::default(), &mut query, &mut other);
        assert_eq!(focused(&ctx), None);
    }

    #[test]
    fn tab_from_the_results_selects_the_whole_query() {
        let ctx = egui::Context::default();
        let (mut query, mut other) = ("report".to_string(), String::new());
        let _ = frame(&ctx, Default::default(), &mut query, &mut other);

        assert_eq!(
            frame(&ctx, tab(), &mut query, &mut other),
            Some(TabMove::ToSearchBox)
        );
        let _ = frame(&ctx, Default::default(), &mut query, &mut other);
        assert_eq!(focused(&ctx), Some(egui::Id::unique(SEARCH_BOX_ID)));
        let range = egui::TextEdit::load_state(&ctx, egui::Id::unique(SEARCH_BOX_ID))
            .and_then(|s| s.cursor.char_range());
        let all =
            egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(6));
        assert_eq!(
            range.map(|r| r.as_sorted_char_range()),
            Some(all.as_sorted_char_range())
        );
    }

    #[test]
    fn other_text_fields_keep_tab() {
        let ctx = egui::Context::default();
        let (mut query, mut other) = ("report".to_string(), String::new());
        let _ = frame(&ctx, Default::default(), &mut query, &mut other);
        ctx.memory_mut(|m| m.request_focus(egui::Id::unique("other")));
        let _ = frame(&ctx, Default::default(), &mut query, &mut other);

        assert_eq!(frame(&ctx, tab(), &mut query, &mut other), None);
    }

    #[test]
    fn folder_lists_are_normalized_and_deduplicated() {
        let paths = split_paths("  D:/Projects  \n\nD:\\Projects\\\nE:\\Data\\\\\n");
        let normalized = normalize_folder_list(paths);
        let text: Vec<String> = normalized
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        if cfg!(windows) {
            assert_eq!(text, ["D:\\Projects", "E:\\Data"]);
        } else {
            assert_eq!(text, ["D:/Projects", "D:\\Projects\\", "E:\\Data\\\\"]);
        }
    }

    #[test]
    fn editing_a_folder_path_updates_the_rule_and_rejects_duplicates() {
        let root = std::env::temp_dir().join(format!(
            "h-desktop-search-folder-edit-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let a = root.join("a");
        let b = root.join("b");
        let c = root.join("c");
        let d = root.join("d");
        for dir in [&a, &b, &c, &d] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let mut rules = vec![
            FolderRule {
                path: a.clone(),
                action: FolderAction::Skip,
                priority: false,
            },
            FolderRule {
                path: b.clone(),
                action: FolderAction::Include,
                priority: false,
            },
        ];
        // Editing the skipped row changes its saved path in place.
        let saved =
            apply_folder_path_edit(&mut rules, Some(0), FolderAction::Skip, c.clone()).unwrap();
        assert_eq!(saved, 0);
        assert_eq!(rules[0].path, c);
        assert_eq!(rules[0].action, FolderAction::Skip);
        // Another row's path is refused and the saved path stays intact.
        let err =
            apply_folder_path_edit(&mut rules, Some(0), FolderAction::Skip, b.clone()).unwrap_err();
        assert!(err.contains("already in the list"), "{err}");
        assert_eq!(rules[0].path, c);
        // A non-folder is refused.
        let err = apply_folder_path_edit(
            &mut rules,
            Some(0),
            FolderAction::Skip,
            root.join("missing"),
        )
        .unwrap_err();
        assert!(err.contains("Not a folder"), "{err}");
        assert_eq!(rules[0].path, c);
        // A skip action for an existing path merges instead of duplicating the row.
        let before = rules.len();
        let merged =
            apply_folder_path_edit(&mut rules, None, FolderAction::Skip, b.clone()).unwrap();
        assert_eq!(rules.len(), before);
        assert_eq!(rules[merged].path, b);
        assert_eq!(rules[merged].action, FolderAction::Skip);
        // A new skipped folder is added as a skipped row.
        let added =
            apply_folder_path_edit(&mut rules, None, FolderAction::Skip, d.clone()).unwrap();
        assert_eq!(rules.len(), before + 1);
        assert_eq!(rules[added].path, d);
        assert_eq!(rules[added].action, FolderAction::Skip);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn additional_folders_get_unique_volume_letters() {
        let folders: Vec<PathBuf> = (0..80)
            .map(|i| PathBuf::from(format!("D:\\f{i}")))
            .collect();
        let units = extra_drives(&folders);
        assert_eq!(units.len(), folders.len());
        let mut letters: Vec<char> = units.iter().map(|d| d.letter).collect();
        letters.sort_unstable();
        letters.dedup();
        assert_eq!(
            letters.len(),
            folders.len(),
            "volume letters must be unique"
        );
        // None of them can collide with the drive letters `fixed_drives` returns.
        assert!(units.iter().all(|d| !d.letter.is_ascii()));
        assert!(units.iter().all(|d| d.root.is_some() && !d.is_ntfs()));
    }

    #[test]
    fn columns_round_trip_and_never_vanish() {
        let default = Columns::default();
        assert!(default.shows(ColumnKind::Name));
        assert!(default.shows(ColumnKind::Folder));
        assert!(!default.shows(ColumnKind::Kind));
        assert_eq!(Columns::decode(&default.encode()), default);
        assert_eq!(Columns::decode(""), default);

        let mut columns = default;
        columns.set(ColumnKind::Extension, true);
        columns.set(ColumnKind::Name, false);
        assert_eq!(Columns::decode(&columns.encode()), columns);

        let empty = Columns(0);
        assert_eq!(
            visible_columns(empty, &ColumnKind::ALL),
            vec![ColumnKind::Name]
        );
    }

    #[test]
    fn sizes_and_dates_follow_the_view_options() {
        assert_eq!(size_text(1500, true), "1.5 KB");
        assert_eq!(size_text(1500, false), "1,500 bytes");
        // 2026-12-14 09:30 local, in FILETIME ticks (1601-based).
        let ft = 0;
        assert_eq!(time_text(ft, 0, TimeFormat::DateTime), "");
        assert_eq!(time_text(ft, 0, TimeFormat::DateOnly), "");
        assert_eq!(relative_time(ft, 0), "");
        let now = 132_000_000_000_000_000i64;
        assert_eq!(relative_time(now - 30 * TICKS_PER_SEC, now), "just now");
        assert_eq!(relative_time(now - 300 * TICKS_PER_SEC, now), "5 min ago");
        assert!(relative_time(now - 3 * 86_400 * TICKS_PER_SEC, now).ends_with("d ago"));
    }

    #[test]
    fn the_type_and_attribute_columns_read_like_windows() {
        assert_eq!(kind_text("report.PDF", false), "PDF File");
        assert_eq!(kind_text("README", false), "File");
        assert_eq!(kind_text("folder", true), "File folder");
        assert_eq!(attributes_text(0), "—");
        assert_eq!(attributes_text(ATTR_HIDDEN | ATTR_SYSTEM), "Hidden, System");
    }

    #[test]
    fn filters_become_query_terms() {
        let pdfs = vec!["pdf".to_string(), "txt".to_string()];
        assert_eq!(compose_query("invoice", &[], true, true), "invoice");
        assert_eq!(
            compose_query("invoice", &pdfs, true, true),
            "invoice ext:pdf;txt"
        );
        assert_eq!(compose_query("", &[], false, true), " folder:");
        assert_eq!(compose_query("report", &[], true, false), "report file:");
        assert_eq!(
            compose_query("x", &[], false, false),
            "x file: !file:",
            "with both switches off nothing can match"
        );
        assert_eq!(compose_query("  spaced  ", &[], true, true), "spaced");
        assert_eq!(sort_label(SortKey::Modified), "Last modified");
    }

    /// The header switches to its short labels well before the window's minimum width, so the
    /// theme, keyboard map and Settings buttons always fit.
    #[test]
    fn the_header_shortens_its_labels_when_narrow() {
        assert!(!header_compact(1200.0));
        assert!(!header_compact(COMPACT_HEADER_WIDTH));
        assert!(header_compact(COMPACT_HEADER_WIDTH - 1.0));
        assert!(header_compact(640.0), "the minimum window width is compact");
    }

    /// The folder path is what grows with the window, so the name keeps a workable width and
    /// the columns after the path are never pushed off the right edge.
    #[test]
    fn the_folder_path_column_absorbs_the_extra_width() {
        use ColumnKind::{Folder, Modified, Name, Size};
        assert_eq!(flex_column(&[Name, Folder, Size, Modified]), 1);
        // Without a path column the last one flexes, so the table still fills its width.
        assert_eq!(flex_column(&[Name, Size, Modified]), 2);
        // A single column is the flexible one, and an empty table has nothing to flex.
        assert_eq!(flex_column(&[Name]), 0);
        assert_eq!(flex_column(&[]), 0);
    }

    /// The columns always add up to the space the table has, and none is squeezed out of sight.
    #[test]
    fn the_columns_fill_the_space_they_are_given() {
        use ColumnKind::{Extension, Folder, Modified, Name, Size};
        let columns = [Name, Folder, Size, Modified];
        let total = |widths: &[f32]| widths.iter().sum::<f32>();

        // Room to spare: the surplus goes to the path, and the width is used exactly.
        let wide = column_widths(&columns, 1400.0);
        assert_eq!(wide.len(), 4);
        assert!((total(&wide) - 1400.0).abs() < 0.5, "{wide:?}");
        assert!(wide[1] > Folder.width().0, "the path grows: {wide:?}");
        assert_eq!(wide[2], Size.width().0, "the size keeps its width");

        // The preferred widths add up to less than a typical table: no change is needed.
        let comfortable = column_widths(&columns, 810.0);
        assert!((total(&comfortable) - 810.0).abs() < 0.5, "{comfortable:?}");
        for (width, kind) in comfortable.iter().zip(&columns) {
            assert!(*width >= kind.width().1, "{kind:?} is below its minimum");
        }

        // Crowded: every column is at least its minimum and the last one is still on screen.
        let crowded = column_widths(&[Name, Folder, Size, Modified, Extension], 700.0);
        assert_eq!(crowded.len(), 5);
        for (width, kind) in crowded
            .iter()
            .zip([Name, Folder, Size, Modified, Extension])
        {
            assert!(*width >= kind.width().1, "{kind:?} is below its minimum");
        }
        assert!(crowded[4] >= Extension.width().1, "{crowded:?}");
    }

    /// The preview pane can be widened, but never far enough to squeeze the results away.
    #[test]
    fn column_order_round_trips_and_can_be_rearranged() {
        let all = ColumnKind::ALL.to_vec();
        assert_eq!(decode_column_order(&encode_column_order(&all)), all);

        // Dropping a column onto a target moves it after a rightward drag and before a
        // leftward one.
        let mut order = all.clone();
        move_column(&mut order, ColumnKind::Name, ColumnKind::Size);
        assert_eq!(
            order[..4],
            [
                ColumnKind::Folder,
                ColumnKind::Size,
                ColumnKind::Name,
                ColumnKind::Attributes
            ]
        );
        let mut order = all.clone();
        move_column(&mut order, ColumnKind::Kind, ColumnKind::Name);
        assert_eq!(order[0], ColumnKind::Kind);
        assert_eq!(order[1], ColumnKind::Name);

        // A stored order missing columns appends them, so no column can be lost.
        assert_eq!(
            decode_column_order("nm"),
            [
                ColumnKind::Name,
                ColumnKind::Modified,
                ColumnKind::Folder,
                ColumnKind::Size,
                ColumnKind::Attributes,
                ColumnKind::Extension,
                ColumnKind::Owner,
                ColumnKind::Accessed,
                ColumnKind::Created,
                ColumnKind::Kind,
                ColumnKind::Tags,
                ColumnKind::Checksum,
                ColumnKind::Permissions
            ]
        );

        // Visibility follows the arranged order, never the fixed one.
        let visible = visible_columns(
            Columns::default(),
            &[ColumnKind::Size, ColumnKind::Name, ColumnKind::Kind],
        );
        assert_eq!(visible, vec![ColumnKind::Size, ColumnKind::Name]);
    }

    /// Every header can be clicked to sort, and the two extra sort keys survive a restart.
    #[test]
    fn every_column_has_a_sort_key() {
        for kind in ColumnKind::ALL {
            let key = kind.sort_key();
            assert_eq!(
                decode_sort(&encode_sort(Sort {
                    key,
                    descending: true,
                }))
                .key,
                key
            );
        }
        assert_eq!(sort_label(SortKey::Extension), "File extension");
        assert_eq!(sort_label(SortKey::Attributes), "Attributes");
        assert_eq!(sort_label(SortKey::Kind), "Type");
        assert_eq!(sort_label(SortKey::Accessed), "Last accessed");
        assert_eq!(sort_label(SortKey::Checksum), "MD5 checksum");
    }

    #[test]
    fn the_preview_pane_never_hides_the_results() {
        for width in [640.0_f32, 900.0, 1200.0, 1856.0, 3840.0] {
            let (min, max, default) = right_pane_range(width);
            assert!(
                min <= default && default <= max,
                "{width}: {min}/{default}/{max}"
            );
            assert!(max >= 200.0, "{width}: {max}");
            assert!(
                width - max >= RESULTS_MIN_WIDTH,
                "{width}: the results would be only {} wide",
                width - max
            );
        }
        // A remembered wider size is clamped by the panel's maximum, so it cannot hide the list.
        let (_, max, _) = right_pane_range(800.0);
        assert!(max < 800.0 - RESULTS_MIN_WIDTH + 1.0);
    }

    /// The header panel must size itself to its row, not to the window. A centred right-to-left
    /// layout placed directly in the panel once stretched it over the whole window, leaving the
    /// search box, the results and the preview with no room at all.
    #[test]
    fn the_header_panel_keeps_its_height() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };
        let mut header = 0.0;
        let mut rest = 0.0;
        let mut output = ctx.run_ui(input, |ui| {
            let top = egui::Panel::top("menu")
                .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 6)))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let left = (ui.available_width() - 300.0).max(200.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(left, HEADER_ROW_HEIGHT),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.label("H");
                                ui.menu_button("File", |_| {});
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let _ = ui.button("Settings");
                            let _ = ui.button("Shortcuts");
                            let _ = ui.button("Theme");
                        });
                    });
                });
            header = top.response.rect.height();
            rest = ui.available_rect_before_wrap().height();
        });
        // A frame run outside eframe leaves its texture deltas to the caller.
        output.textures_delta.clear();
        assert!(
            header <= 80.0,
            "the header took {header} px of an 800 px window"
        );
        assert!(
            rest >= 600.0,
            "only {rest} px were left for the results after the header"
        );
    }
}
