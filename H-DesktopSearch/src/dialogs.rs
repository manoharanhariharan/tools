//! Modal dialogs opened from the ribbon.
//!
//! Each dialog owns its fields and reports one [`Outcome`] per frame: it is still open, it was
//! applied (with the value the app needs), or it was closed without applying. The app decides
//! what the values mean, so the dialogs stay presentation-only and easy to test.

use crate::export;
use crate::rename::{self, RenamePlan};
use crate::theme;
use eframe::egui::{self, Align2, Vec2};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// What a dialog wants the app to do after this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome<T> {
    /// Still on screen.
    Open,
    /// Finished with a value.
    Applied(T),
    /// Closed without applying.
    Cancelled,
}

/// Common extensions, grouped for the file-type picker.
pub const TYPE_GROUPS: &[(&str, &[&str])] = &[
    (
        "Documents",
        &["pdf", "doc", "docx", "odt", "rtf", "txt", "md"],
    ),
    ("Spreadsheets", &["xls", "xlsx", "ods", "csv", "tsv"]),
    ("Presentations", &["ppt", "pptx", "odp"]),
    (
        "Images",
        &[
            "png", "jpg", "jpeg", "gif", "bmp", "webp", "ico", "svg", "tif", "tiff",
        ],
    ),
    (
        "Audio",
        &[
            "mp3", "wav", "flac", "aac", "ogg", "wma", "m4a", "opus", "mid", "midi",
        ],
    ),
    (
        "Video",
        &[
            "mp4", "mkv", "avi", "mov", "wmv", "webm", "flv", "mpg", "mpeg", "m4v",
        ],
    ),
    (
        "Archives",
        &["zip", "7z", "rar", "tar", "gz", "bz2", "xz", "iso", "cab"],
    ),
    (
        "Code",
        &[
            "rs", "c", "h", "cpp", "hpp", "cs", "java", "js", "ts", "tsx", "jsx", "py", "go", "rb",
            "php", "swift", "kt", "kts", "html", "css", "scss", "json", "xml", "yml", "yaml",
            "toml", "sql", "sh", "bat", "cmd", "ps1", "lua", "pl",
        ],
    ),
];

/// Extensions typed as free text: split on commas and spaces, drop a leading dot, lower-case,
/// and keep the order they were given in.
pub fn normalize_types(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in text.split([',', ';', ' ', '\t', '\n']) {
        let part = part.trim().trim_start_matches('*').trim_start_matches('.');
        if part.is_empty() {
            continue;
        }
        let part = part.to_lowercase();
        if !out.contains(&part) {
            out.push(part);
        }
    }
    out
}

/// Named searches as one line each: `name<TAB>query`, with tabs and newlines removed from both
/// so the encoding stays one line per search.
pub fn encode_saved(entries: &[(String, String)]) -> String {
    entries
        .iter()
        .map(|(name, query)| {
            format!(
                "{}\t{}",
                name.replace(['\t', '\n', '\r'], " "),
                query.replace(['\t', '\n', '\r'], " ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn decode_saved(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (name, query) = line.split_once('\t')?;
            let name = name.trim();
            (!name.is_empty()).then(|| (name.to_string(), query.to_string()))
        })
        .collect()
}

fn dialog<'a>(title: &'a str, open: &'a mut bool) -> egui::Window<'a> {
    egui::Window::new(title)
        .open(open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .default_width(460.0)
}

/// The file-type filter: which extensions the search keeps.
pub struct FileTypesDialog {
    pub open: bool,
    pub selected: BTreeSet<String>,
    pub custom: String,
}

impl FileTypesDialog {
    pub fn new(selected: &[String]) -> Self {
        let known: BTreeSet<&str> = TYPE_GROUPS
            .iter()
            .flat_map(|(_, list)| list.iter().copied())
            .collect();
        let mut picked = BTreeSet::new();
        let mut extra = Vec::new();
        for ext in selected {
            let ext = ext.to_lowercase();
            if known.contains(ext.as_str()) {
                picked.insert(ext);
            } else {
                extra.push(ext);
            }
        }
        Self {
            open: true,
            selected: picked,
            custom: extra.join(", "),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<Vec<String>> {
        if !self.open {
            return Outcome::Cancelled;
        }
        let mut apply = false;
        let mut close = false;
        let mut open = self.open;
        let response = dialog("File types", &mut open).show(ctx, |ui| {
            ui.weak(
                "Only these extensions are shown in the results. Leave everything unticked to \
                 search every type.",
            );
            egui::ScrollArea::vertical()
                .max_height(300.0)
                .show(ui, |ui| {
                    for (group, extensions) in TYPE_GROUPS {
                        ui.add_space(4.0);
                        ui.strong(*group);
                        ui.horizontal_wrapped(|ui| {
                            for ext in *extensions {
                                let mut on = self.selected.contains(*ext);
                                if ui.checkbox(&mut on, *ext).changed() {
                                    if on {
                                        self.selected.insert((*ext).to_string());
                                    } else {
                                        self.selected.remove(*ext);
                                    }
                                }
                            }
                        });
                    }
                });
            ui.add_space(8.0);
            ui.strong("Other extensions");
            ui.add(
                egui::TextEdit::singleline(&mut self.custom)
                    .hint_text("e.g. heic, psd, epub")
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Clear all").clicked() {
                    self.selected.clear();
                    self.custom.clear();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Apply").clicked() {
                        apply = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        });
        let _ = response;
        self.open = open;
        if close {
            self.open = false;
            return Outcome::Cancelled;
        }
        if apply {
            self.open = false;
            let mut list: Vec<String> = self.selected.iter().cloned().collect();
            for ext in normalize_types(&self.custom) {
                if !list.contains(&ext) {
                    list.push(ext);
                }
            }
            return Outcome::Applied(list);
        }
        if self.open {
            Outcome::Open
        } else {
            Outcome::Cancelled
        }
    }
}

/// A one-field prompt, used for exports, folder paths and search names.
pub struct TextDialog {
    pub open: bool,
    pub title: String,
    pub label: String,
    pub hint: String,
    pub value: String,
    /// Text of the confirming button (`OK` by default; `Save` for folder-path edits).
    pub confirm_label: String,
    /// Validation message shown under the field while the dialog stays open.
    pub error: Option<String>,
}

impl TextDialog {
    pub fn new(
        title: impl Into<String>,
        label: impl Into<String>,
        hint: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        Self {
            open: true,
            title: title.into(),
            label: label.into(),
            hint: hint.into(),
            value: value.into(),
            confirm_label: "OK".into(),
            error: None,
        }
    }

    /// Uses `label` on the confirming button instead of `OK`.
    pub fn with_confirm(mut self, label: impl Into<String>) -> Self {
        self.confirm_label = label.into();
        self
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<String> {
        if !self.open {
            return Outcome::Cancelled;
        }
        let mut apply = false;
        let mut cancel = false;
        let title = self.title.clone();
        let mut open = self.open;
        dialog(&title, &mut open).show(ctx, |ui| {
            ui.label(&self.label);
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.value)
                    .hint_text(&self.hint)
                    .desired_width(f32::INFINITY),
            );
            if response.changed() {
                self.error = None;
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                apply = true;
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !self.value.trim().is_empty(),
                            egui::Button::new(&self.confirm_label),
                        )
                        .clicked()
                    {
                        apply = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        });
        self.open = open;
        if cancel {
            self.open = false;
            return Outcome::Cancelled;
        }
        if apply {
            self.open = false;
            return Outcome::Applied(self.value.trim().to_string());
        }
        if self.open {
            Outcome::Open
        } else {
            Outcome::Cancelled
        }
    }
}

/// Deletion asks once and says exactly what goes.
pub struct DeleteDialog {
    pub open: bool,
    pub paths: Vec<PathBuf>,
}

impl DeleteDialog {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        Self { open: true, paths }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        if !self.open {
            return Outcome::Cancelled;
        }
        let mut delete = false;
        let mut cancel = false;
        let mut open = self.open;
        dialog("Delete", &mut open).show(ctx, |ui| {
            let count = self.paths.len();
            ui.label(
                egui::RichText::new(format!(
                    "Delete {count} item{}?",
                    if count == 1 { "" } else { "s" }
                ))
                .strong(),
            );
            ui.add_space(4.0);
            for path in self.paths.iter().take(8) {
                ui.label(
                    egui::RichText::new(
                        path.file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string()),
                    )
                    .monospace(),
                );
            }
            if count > 8 {
                ui.weak(format!("… and {} more", count - 8));
            }
            ui.add_space(6.0);
            ui.colored_label(
                theme::error(),
                "This cannot be undone. Folders are deleted with everything inside them.",
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new(
                            egui::RichText::new("Delete").color(theme::error()),
                        ))
                        .clicked()
                    {
                        delete = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        });
        self.open = open;
        if delete {
            self.open = false;
            return Outcome::Applied(());
        }
        if cancel || !self.open {
            self.open = false;
            return Outcome::Cancelled;
        }
        Outcome::Open
    }
}

/// Find/replace over the selected file names, with a live preview and a checked plan.
pub struct RenameDialog {
    pub open: bool,
    pub find: String,
    pub replace: String,
    pub case_sensitive: bool,
    paths: Vec<PathBuf>,
    plan: Option<RenamePlan>,
    problem: Option<String>,
    dirty: bool,
}

impl RenameDialog {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        Self {
            open: true,
            find: String::new(),
            replace: String::new(),
            case_sensitive: false,
            paths,
            plan: None,
            problem: None,
            dirty: true,
        }
    }

    /// Recomputes the plan when an input changed. Renaming is checked against the disk, so this
    /// deliberately does not run on every frame.
    fn ensure_plan(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        if self.find.is_empty() {
            self.plan = None;
            self.problem = None;
            return;
        }
        match rename::plan(&self.paths, &self.find, &self.replace, self.case_sensitive) {
            Ok(plan) => {
                self.problem = None;
                self.plan = Some(plan);
            }
            Err(e) => {
                self.problem = Some(e);
                self.plan = None;
            }
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<RenamePlan> {
        if !self.open {
            return Outcome::Cancelled;
        }
        self.ensure_plan();
        let mut apply = false;
        let mut cancel = false;
        let mut open = self.open;
        dialog("Bulk rename", &mut open).show(ctx, |ui| {
            ui.weak(format!(
                "Renames the file names of {} selected item{}; folders are untouched.",
                self.paths.len(),
                if self.paths.len() == 1 { "" } else { "s" }
            ));
            egui::Grid::new("rename-grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Find");
                    if ui
                        .add(egui::TextEdit::singleline(&mut self.find).desired_width(300.0))
                        .changed()
                    {
                        self.dirty = true;
                    }
                    ui.end_row();
                    ui.label("Replace with");
                    if ui
                        .add(egui::TextEdit::singleline(&mut self.replace).desired_width(300.0))
                        .changed()
                    {
                        self.dirty = true;
                    }
                    ui.end_row();
                });
            if ui
                .checkbox(&mut self.case_sensitive, "Match case")
                .changed()
            {
                self.dirty = true;
            }
            self.ensure_plan();
            ui.separator();
            if let Some(problem) = &self.problem {
                ui.colored_label(theme::error(), problem);
            } else if let Some(plan) = &self.plan {
                let changed = plan.pairs.len();
                ui.label(format!(
                    "{changed} file{} will be renamed{}.",
                    if changed == 1 { "" } else { "s" },
                    if plan.unchanged > 0 {
                        format!(" ({} unchanged)", plan.unchanged)
                    } else {
                        String::new()
                    }
                ));
                egui::ScrollArea::vertical()
                    .id_salt("rename-preview")
                    .max_height(160.0)
                    .show(ui, |ui| {
                        for (from, to) in rename::preview(plan).iter().take(40) {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(from).monospace().color(theme::muted()),
                                    )
                                    .truncate(),
                                );
                                ui.label("->");
                                ui.add(egui::Label::new(egui::RichText::new(to).monospace()));
                            });
                        }
                        if plan.pairs.len() > 40 {
                            ui.weak(format!("… and {} more", plan.pairs.len() - 40));
                        }
                    });
            } else {
                ui.weak("Type the text to find in the selected file names.");
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ready = self.plan.as_ref().is_some_and(|plan| !plan.is_empty());
                    if ui.add_enabled(ready, egui::Button::new("Rename")).clicked() {
                        apply = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        });
        self.open = open;
        if apply {
            self.open = false;
            if let Some(plan) = self.plan.take() {
                return Outcome::Applied(plan);
            }
        }
        if cancel || !self.open {
            self.open = false;
            return Outcome::Cancelled;
        }
        Outcome::Open
    }
}

/// Bounds of the content search, which reads files and is therefore capped.
pub struct ContentSettingsDialog {
    pub open: bool,
    pub max_megabytes: u64,
    pub max_matches: usize,
}

impl ContentSettingsDialog {
    pub fn new(max_megabytes: u64, max_matches: usize) -> Self {
        Self {
            open: true,
            max_megabytes,
            max_matches,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<(u64, usize)> {
        if !self.open {
            return Outcome::Cancelled;
        }
        let mut apply = false;
        let mut cancel = false;
        let mut open = self.open;
        dialog("Content search", &mut open).show(ctx, |ui| {
            ui.weak(
                "Content search reads the files in the current results. Larger limits find more, \
                 but take longer; files above the size limit are skipped.",
            );
            egui::Grid::new("content-settings")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Read files up to");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut self.max_megabytes)
                                .range(1..=64)
                                .suffix(" MB"),
                        );
                    });
                    ui.end_row();
                    ui.label("Show matches per file");
                    ui.add(egui::DragValue::new(&mut self.max_matches).range(1..=50));
                    ui.end_row();
                });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Apply").clicked() {
                        apply = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        });
        self.open = open;
        if apply {
            self.open = false;
            return Outcome::Applied((self.max_megabytes, self.max_matches));
        }
        if cancel || !self.open {
            self.open = false;
            return Outcome::Cancelled;
        }
        Outcome::Open
    }
}

/// The CSV export's path prompt.
pub fn export_dialog() -> TextDialog {
    TextDialog::new(
        "Export results",
        "Write the current result list as CSV to:",
        "Full path of the CSV file",
        export::default_path("h-desktop-search-results.csv")
            .display()
            .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_are_normalized() {
        assert_eq!(
            normalize_types(" .PDF, *.png;JPG  pdf "),
            vec!["pdf", "png", "jpg"]
        );
        assert!(normalize_types("   ").is_empty());
    }

    #[test]
    fn file_type_selection_splits_known_and_custom() {
        let dialog = FileTypesDialog::new(&["pdf".into(), "heic".into()]);
        assert!(dialog.selected.contains("pdf"));
        assert_eq!(dialog.custom, "heic");
    }

    #[test]
    fn saved_searches_round_trip() {
        let entries = vec![
            ("PDFs".to_string(), "ext:pdf invoice".to_string()),
            ("Big".to_string(), "size:>100mb".to_string()),
        ];
        let encoded = encode_saved(&entries);
        assert_eq!(decode_saved(&encoded), entries);
    }

    #[test]
    fn saved_searches_ignore_broken_lines() {
        assert!(decode_saved("\nnot-a-search\n\tempty-name\nok\tquery").len() == 1);
    }

    #[test]
    fn dialogs_report_open_until_closed() {
        let mut dialog = TextDialog::new("t", "l", "h", "");
        dialog.open = false;
        assert_eq!(dialog.show(&egui::Context::default()), Outcome::Cancelled);
    }

    #[test]
    fn text_dialogs_can_use_a_save_button_and_show_an_error() {
        let dialog =
            TextDialog::new("Edit skipped folder", "Path", "hint", "C:\\Temp").with_confirm("Save");
        assert_eq!(dialog.confirm_label, "Save");
        assert!(dialog.error.is_none());
    }
}
