//! Vector icons for the ribbon, toolbars and result list.
//!
//! egui's bundled fonts carry no emoji, so every pictorial glyph is drawn here with the painter
//! instead: the shapes scale to whatever rectangle they are given, stay crisp at any zoom and cost
//! no font glyph. Coordinates are fractions of `rect`, so an icon looks the same in a 14×14 row
//! and in a 20×20 ribbon button.

use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};

/// Width of every icon stroke, in points.
const WIDTH: f32 = 1.5;

/// A pictorial mark drawn by [`paint`].
///
/// This is the complete vocabulary the UI draws from: a few marks (a zip box, a blank page, a
/// plus) are kept for ribbon revisions, and the module's tests paint every variant.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Document,
    Folder,
    FolderFile,
    Filter,
    Content,
    Search,
    Refresh,
    Zip,
    NewFile,
    Calendar,
    Size,
    Panel,
    Sort,
    Star,
    Gear,
    Question,
    Open,
    Copy,
    Edit,
    Delete,
    Rename,
    Export,
    Print,
    SelectAll,
    SelectNone,
    Admin,
    Plus,
    NewInstance,
    Ascending,
    Descending,
    Image,
    Video,
    Audio,
    Pdf,
    Word,
    Sheet,
    Slides,
    Code,
    Archive,
    Exe,
    Text,
    Unknown,
}

/// The category icon for a file name, or [`Icon::Folder`] for a directory.
pub fn for_file(name: &str, is_dir: bool) -> Icon {
    if is_dir {
        return Icon::Folder;
    }
    let Some(ext) = extension(name) else {
        return Icon::Document;
    };
    match ext.as_str() {
        "pdf" => Icon::Pdf,
        "doc" | "docx" | "odt" | "rtf" => Icon::Word,
        "xls" | "xlsx" | "ods" | "csv" | "tsv" => Icon::Sheet,
        "ppt" | "pptx" | "odp" => Icon::Slides,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "heic" | "svg"
        | "ico" => Icon::Image,
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "mpg" | "mpeg" | "flv" => {
            Icon::Video
        }
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" | "mid" | "midi" => {
            Icon::Audio
        }
        "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "iso" | "cab" => Icon::Archive,
        // Executables before code, because `bat` and `cmd` are scripts too and read better as
        // programs in the result list.
        "exe" | "msi" | "dll" | "sys" | "com" | "bat" | "cmd" => Icon::Exe,
        "rs" | "py" | "js" | "ts" | "jsx" | "tsx" | "c" | "cpp" | "h" | "hpp" | "cs" | "java"
        | "go" | "rb" | "php" | "swift" | "kt" | "kts" | "sql" | "sh" | "ps1" | "lua" | "pl"
        | "html" | "css" | "scss" | "json" | "xml" | "yml" | "yaml" | "toml" | "ini" | "cfg" => {
            Icon::Code
        }
        "txt" | "md" | "log" | "nfo" | "readme" => Icon::Text,
        _ => Icon::Document,
    }
}

/// The lower-case extension of `name`, or `None` when there is none.
///
/// A leading dot does not start an extension (`.gitignore` is a name, not a `gitignore` file) and
/// neither does a trailing dot (`notes.`), so both fall back to [`Icon::Document`].
fn extension(name: &str) -> Option<String> {
    let dot = name.rfind('.')?;
    if dot == 0 || dot + 1 == name.len() {
        return None;
    }
    Some(name[dot + 1..].to_ascii_lowercase())
}

/// A saturated colour for each ribbon command, so the ribbon reads as a colourful row instead of
/// one accent-coloured set. The colours stay legible on both the light and dark presets.
fn ribbon_color(icon: Icon) -> Color32 {
    let rgb = Color32::from_rgb;
    match icon {
        Icon::Document
        | Icon::Text
        | Icon::Copy
        | Icon::NewFile
        | Icon::NewInstance
        | Icon::Exe => rgb(0x3B, 0x82, 0xF6),
        Icon::Folder | Icon::FolderFile | Icon::Archive | Icon::Zip => rgb(0xE8, 0xA3, 0x1F),
        Icon::Filter | Icon::Sort | Icon::Code => rgb(0x8E, 0x5C, 0xF0),
        Icon::Content | Icon::Search | Icon::Image | Icon::SelectAll | Icon::SelectNone => {
            rgb(0x2D, 0x9C, 0xDB)
        }
        Icon::Refresh | Icon::Export | Icon::Open | Icon::Plus => rgb(0x27, 0xAE, 0x60),
        Icon::Calendar => rgb(0x3B, 0x82, 0xF6),
        Icon::Size | Icon::Ascending | Icon::Descending | Icon::Edit | Icon::Rename => {
            rgb(0xF2, 0x99, 0x4A)
        }
        Icon::Panel => rgb(0x2F, 0x80, 0xED),
        Icon::Star | Icon::Slides => rgb(0xF2, 0xC9, 0x4C),
        Icon::Gear | Icon::Admin | Icon::Print => rgb(0x6B, 0x7A, 0x8C),
        Icon::Question => rgb(0x1F, 0xA8, 0x8A),
        Icon::Delete => rgb(0xEB, 0x57, 0x57),
        Icon::Video | Icon::Audio => rgb(0x9B, 0x51, 0xE0),
        Icon::Pdf => rgb(0xE0, 0x3B, 0x3B),
        Icon::Word => rgb(0x2F, 0x6F, 0xE0),
        Icon::Sheet => rgb(0x27, 0xAE, 0x60),
        Icon::Unknown => rgb(0x8A, 0x94, 0xA6),
    }
}

/// Paints an icon in its own ribbon colours, with a white page and filled accents where that
/// reads better than a single-colour line drawing.
pub fn paint_colorful(painter: &egui::Painter, rect: Rect, icon: Icon) {
    let base = ribbon_color(icon);
    match icon {
        Icon::Folder => colored_folder(painter, rect),
        Icon::FolderFile => colored_folder_file(painter, rect),
        Icon::Star => colored_star(painter, rect, base),
        Icon::Document | Icon::Pdf | Icon::Word | Icon::Sheet | Icon::Slides => {
            fill_page(painter, rect);
            paint(painter, rect, icon, base);
        }
        _ => paint(painter, rect, icon, base),
    }
}

/// The page shape used by [`page`], filled white so a document icon stands out from the ribbon.
fn fill_page(painter: &egui::Painter, rect: Rect) {
    filled(
        painter,
        rect,
        &[
            (0.28, 0.10),
            (0.60, 0.10),
            (0.74, 0.24),
            (0.74, 0.90),
            (0.28, 0.90),
        ],
        Color32::WHITE,
    );
}

fn colored_folder(painter: &egui::Painter, rect: Rect) {
    let shape = [
        (0.10, 0.30),
        (0.38, 0.30),
        (0.46, 0.40),
        (0.90, 0.40),
        (0.90, 0.78),
        (0.10, 0.78),
    ];
    filled(painter, rect, &shape, Color32::from_rgb(0xFF, 0xC8, 0x4B));
    outline(painter, rect, &shape, Color32::from_rgb(0xC9, 0x87, 0x0B));
}

fn colored_folder_file(painter: &egui::Painter, rect: Rect) {
    colored_folder(painter, rect);
    let sheet = egui::Rect::from_min_max(at(rect, 0.36, 0.44), at(rect, 0.64, 0.70));
    painter.rect_filled(sheet, 1.0, Color32::WHITE);
    boxed(
        painter,
        rect,
        0.36,
        0.44,
        0.64,
        0.70,
        Color32::from_rgb(0x3B, 0x82, 0xF6),
    );
    line(
        painter,
        rect,
        (0.42, 0.52),
        (0.58, 0.52),
        Color32::from_rgb(0x3B, 0x82, 0xF6),
    );
    line(
        painter,
        rect,
        (0.42, 0.61),
        (0.58, 0.61),
        Color32::from_rgb(0x3B, 0x82, 0xF6),
    );
}

fn colored_star(painter: &egui::Painter, rect: Rect, color: Color32) {
    let mut points = Vec::with_capacity(11);
    for i in 0..10 {
        let radius = if i % 2 == 0 { 0.42 } else { 0.18 };
        let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        points.push((0.5 + radius * angle.cos(), 0.52 + radius * angle.sin()));
    }
    filled(painter, rect, &points, color);
    points.push(points[0]);
    polyline(painter, rect, &points, Color32::from_rgb(0xC9, 0x8E, 0x0B));
}

/// Paints `icon` inside `rect`.
pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    match icon {
        Icon::Document => document(painter, rect, color),
        Icon::Folder => folder(painter, rect, color),
        Icon::FolderFile => folder_file(painter, rect, color),
        Icon::Filter => filter(painter, rect, color),
        Icon::Content => content(painter, rect, color),
        Icon::Search => search(painter, rect, color),
        Icon::Refresh => refresh(painter, rect, color),
        Icon::Zip => zip(painter, rect, color),
        Icon::NewFile => new_file(painter, rect, color),
        Icon::Calendar => calendar(painter, rect, color),
        Icon::Size => size(painter, rect, color),
        Icon::Panel => panel(painter, rect, color),
        Icon::Sort => sort(painter, rect, color),
        Icon::Star => star(painter, rect, color),
        Icon::Gear => gear(painter, rect, color),
        Icon::Question => question(painter, rect, color),
        Icon::Open => open(painter, rect, color),
        Icon::Copy => copy(painter, rect, color),
        Icon::Edit => edit(painter, rect, color),
        Icon::Delete => delete(painter, rect, color),
        Icon::Rename => rename(painter, rect, color),
        Icon::Export => export(painter, rect, color),
        Icon::Print => print(painter, rect, color),
        Icon::SelectAll => select_all(painter, rect, color),
        Icon::SelectNone => select_none(painter, rect, color),
        Icon::Admin => admin(painter, rect, color),
        Icon::Plus => plus(painter, rect, color),
        Icon::NewInstance => new_instance(painter, rect, color),
        Icon::Ascending => ascending(painter, rect, color),
        Icon::Descending => descending(painter, rect, color),
        Icon::Image => image(painter, rect, color),
        Icon::Video => video(painter, rect, color),
        Icon::Audio => audio(painter, rect, color),
        Icon::Pdf => pdf(painter, rect, color),
        Icon::Word => word(painter, rect, color),
        Icon::Sheet => sheet(painter, rect, color),
        Icon::Slides => slides(painter, rect, color),
        Icon::Code => code(painter, rect, color),
        Icon::Archive => archive(painter, rect, color),
        Icon::Exe => exe(painter, rect, color),
        Icon::Text => text(painter, rect, color),
        Icon::Unknown => unknown(painter, rect, color),
    }
}

/// A small filled triangle, used for sort direction and menu carets.
pub fn paint_triangle(painter: &egui::Painter, rect: Rect, up: bool, color: Color32) {
    let points = if up {
        [(0.5, 0.18), (0.9, 0.82), (0.1, 0.82)]
    } else {
        [(0.5, 0.82), (0.1, 0.18), (0.9, 0.18)]
    };
    filled(painter, rect, &points, color);
}

// ── Shared drawing helpers ───────────────────────────────────────────────────────────────────────

/// A fractional point inside `rect`.
fn at(rect: Rect, x: f32, y: f32) -> Pos2 {
    rect.min + Vec2::new(rect.width() * x, rect.height() * y)
}

/// The length used for radii: icons stay circular in non-square boxes.
fn unit(rect: Rect) -> f32 {
    rect.width().min(rect.height())
}

fn line(painter: &egui::Painter, rect: Rect, a: (f32, f32), b: (f32, f32), color: Color32) {
    painter.line_segment(
        [at(rect, a.0, a.1), at(rect, b.0, b.1)],
        Stroke::new(WIDTH, color),
    );
}

fn polyline(painter: &egui::Painter, rect: Rect, points: &[(f32, f32)], color: Color32) {
    for pair in points.windows(2) {
        line(painter, rect, pair[0], pair[1], color);
    }
}

fn outline(painter: &egui::Painter, rect: Rect, points: &[(f32, f32)], color: Color32) {
    polyline(painter, rect, points, color);
    if let (Some(first), Some(last)) = (points.first(), points.last()) {
        line(painter, rect, *last, *first, color);
    }
}

fn boxed(painter: &egui::Painter, rect: Rect, x0: f32, y0: f32, x1: f32, y1: f32, color: Color32) {
    painter.rect_stroke(
        Rect::from_min_max(at(rect, x0, y0), at(rect, x1, y1)),
        1.0,
        Stroke::new(WIDTH, color),
        egui::StrokeKind::Inside,
    );
}

fn filled(painter: &egui::Painter, rect: Rect, points: &[(f32, f32)], color: Color32) {
    let points = points.iter().map(|&(x, y)| at(rect, x, y)).collect();
    painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

fn block(painter: &egui::Painter, rect: Rect, x0: f32, y0: f32, x1: f32, y1: f32, color: Color32) {
    painter.rect_filled(
        Rect::from_min_max(at(rect, x0, y0), at(rect, x1, y1)),
        1.0,
        color,
    );
}

fn ring(painter: &egui::Painter, rect: Rect, cx: f32, cy: f32, r: f32, color: Color32) {
    painter.circle_stroke(at(rect, cx, cy), unit(rect) * r, Stroke::new(WIDTH, color));
}

fn dot(painter: &egui::Painter, rect: Rect, cx: f32, cy: f32, r: f32, color: Color32) {
    painter.circle_filled(at(rect, cx, cy), unit(rect) * r, color);
}

/// A page with a folded top-right corner and text lines.
fn page(painter: &egui::Painter, rect: Rect, color: Color32) {
    outline(
        painter,
        rect,
        &[
            (0.28, 0.10),
            (0.60, 0.10),
            (0.74, 0.24),
            (0.74, 0.90),
            (0.28, 0.90),
        ],
        color,
    );
    line(painter, rect, (0.60, 0.10), (0.60, 0.24), color);
    line(painter, rect, (0.60, 0.24), (0.74, 0.24), color);
}

// ── Individual icons ────────────────────────────────────────────────────────────────────────────

fn document(painter: &egui::Painter, rect: Rect, color: Color32) {
    page(painter, rect, color);
    for y in [0.42, 0.54, 0.66, 0.78] {
        line(painter, rect, (0.36, y), (0.64, y), color);
    }
}

fn folder(painter: &egui::Painter, rect: Rect, color: Color32) {
    polyline(
        painter,
        rect,
        &[
            (0.10, 0.30),
            (0.10, 0.78),
            (0.90, 0.78),
            (0.90, 0.40),
            (0.46, 0.40),
            (0.38, 0.30),
            (0.10, 0.30),
        ],
        color,
    );
}

fn folder_file(painter: &egui::Painter, rect: Rect, color: Color32) {
    folder(painter, rect, color);
    boxed(painter, rect, 0.36, 0.44, 0.64, 0.70, color);
    line(painter, rect, (0.42, 0.52), (0.58, 0.52), color);
    line(painter, rect, (0.42, 0.61), (0.58, 0.61), color);
}

fn filter(painter: &egui::Painter, rect: Rect, color: Color32) {
    polyline(
        painter,
        rect,
        &[
            (0.16, 0.24),
            (0.84, 0.24),
            (0.56, 0.56),
            (0.56, 0.74),
            (0.44, 0.82),
            (0.44, 0.56),
            (0.16, 0.24),
        ],
        color,
    );
}

/// A magnifying glass: the mark every search field carries.
fn search(painter: &egui::Painter, rect: Rect, color: Color32) {
    let centre = at(rect, 0.42, 0.40);
    let radius = unit(rect) * 0.26;
    painter.circle_stroke(centre, radius, Stroke::new(WIDTH, color));
    line(painter, rect, (0.61, 0.61), (0.85, 0.85), color);
}

fn content(painter: &egui::Painter, rect: Rect, color: Color32) {
    outline(
        painter,
        rect,
        &[
            (0.14, 0.10),
            (0.48, 0.10),
            (0.60, 0.22),
            (0.60, 0.52),
            (0.14, 0.52),
        ],
        color,
    );
    line(painter, rect, (0.48, 0.10), (0.48, 0.22), color);
    line(painter, rect, (0.48, 0.22), (0.60, 0.22), color);
    line(painter, rect, (0.22, 0.32), (0.52, 0.32), color);
    line(painter, rect, (0.22, 0.42), (0.52, 0.42), color);
    ring(painter, rect, 0.68, 0.66, 0.15, color);
    line(painter, rect, (0.79, 0.77), (0.90, 0.90), color);
}

fn refresh(painter: &egui::Painter, rect: Rect, color: Color32) {
    ring(painter, rect, 0.5, 0.5, 0.30, color);
    filled(
        painter,
        rect,
        &[(0.80, 0.12), (0.96, 0.36), (0.66, 0.38)],
        color,
    );
}

fn zip(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.22, 0.16, 0.78, 0.86, color);
    line(painter, rect, (0.5, 0.16), (0.5, 0.86), color);
    for y in [0.28, 0.42, 0.56, 0.70] {
        line(painter, rect, (0.42, y), (0.58, y), color);
    }
}

fn new_file(painter: &egui::Painter, rect: Rect, color: Color32) {
    outline(
        painter,
        rect,
        &[
            (0.16, 0.10),
            (0.46, 0.10),
            (0.58, 0.22),
            (0.58, 0.60),
            (0.16, 0.60),
        ],
        color,
    );
    line(painter, rect, (0.46, 0.10), (0.46, 0.22), color);
    line(painter, rect, (0.46, 0.22), (0.58, 0.22), color);
    line(painter, rect, (0.58, 0.76), (0.88, 0.76), color);
    line(painter, rect, (0.73, 0.61), (0.73, 0.91), color);
}

fn calendar(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.14, 0.22, 0.86, 0.84, color);
    line(painter, rect, (0.14, 0.38), (0.86, 0.38), color);
    line(painter, rect, (0.30, 0.12), (0.30, 0.30), color);
    line(painter, rect, (0.70, 0.12), (0.70, 0.30), color);
    for x in [0.30, 0.50, 0.70] {
        for y in [0.52, 0.66, 0.78] {
            dot(painter, rect, x, y, 0.025, color);
        }
    }
}

fn size(painter: &egui::Painter, rect: Rect, color: Color32) {
    line(painter, rect, (0.12, 0.50), (0.88, 0.50), color);
    filled(
        painter,
        rect,
        &[(0.10, 0.50), (0.30, 0.32), (0.30, 0.68)],
        color,
    );
    filled(
        painter,
        rect,
        &[(0.90, 0.50), (0.70, 0.32), (0.70, 0.68)],
        color,
    );
}

fn panel(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.10, 0.18, 0.90, 0.82, color);
    line(painter, rect, (0.58, 0.18), (0.58, 0.82), color);
    line(painter, rect, (0.66, 0.32), (0.82, 0.32), color);
    line(painter, rect, (0.66, 0.44), (0.82, 0.44), color);
    line(painter, rect, (0.66, 0.56), (0.82, 0.56), color);
}

fn sort(painter: &egui::Painter, rect: Rect, color: Color32) {
    line(painter, rect, (0.16, 0.28), (0.84, 0.28), color);
    line(painter, rect, (0.16, 0.50), (0.66, 0.50), color);
    line(painter, rect, (0.16, 0.72), (0.48, 0.72), color);
}

fn star(painter: &egui::Painter, rect: Rect, color: Color32) {
    let mut points = Vec::with_capacity(11);
    for i in 0..10 {
        let radius = if i % 2 == 0 { 0.40 } else { 0.17 };
        let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        points.push((0.5 + radius * angle.cos(), 0.52 + radius * angle.sin()));
    }
    points.push(points[0]);
    polyline(painter, rect, &points, color);
}

fn gear(painter: &egui::Painter, rect: Rect, color: Color32) {
    ring(painter, rect, 0.5, 0.5, 0.18, color);
    ring(painter, rect, 0.5, 0.5, 0.06, color);
    for i in 0..8 {
        let angle = i as f32 * std::f32::consts::FRAC_PI_4;
        let (sin, cos) = angle.sin_cos();
        line(
            painter,
            rect,
            (0.5 + 0.24 * cos, 0.5 + 0.24 * sin),
            (0.5 + 0.38 * cos, 0.5 + 0.38 * sin),
            color,
        );
    }
}

fn question(painter: &egui::Painter, rect: Rect, color: Color32) {
    ring(painter, rect, 0.5, 0.5, 0.36, color);
    polyline(
        painter,
        rect,
        &[
            (0.36, 0.38),
            (0.42, 0.28),
            (0.58, 0.28),
            (0.64, 0.38),
            (0.56, 0.50),
            (0.50, 0.58),
            (0.50, 0.64),
        ],
        color,
    );
    dot(painter, rect, 0.50, 0.76, 0.04, color);
}

fn open(painter: &egui::Painter, rect: Rect, color: Color32) {
    polyline(
        painter,
        rect,
        &[(0.52, 0.18), (0.18, 0.18), (0.18, 0.82), (0.52, 0.82)],
        color,
    );
    line(painter, rect, (0.42, 0.50), (0.84, 0.50), color);
    filled(
        painter,
        rect,
        &[(0.88, 0.50), (0.68, 0.34), (0.68, 0.66)],
        color,
    );
}

fn copy(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.14, 0.14, 0.60, 0.68, color);
    boxed(painter, rect, 0.38, 0.30, 0.86, 0.86, color);
}

fn edit(painter: &egui::Painter, rect: Rect, color: Color32) {
    filled(
        painter,
        rect,
        &[(0.16, 0.84), (0.30, 0.88), (0.86, 0.30), (0.74, 0.18)],
        color,
    );
    line(painter, rect, (0.66, 0.22), (0.78, 0.34), color);
}

fn delete(painter: &egui::Painter, rect: Rect, color: Color32) {
    line(painter, rect, (0.18, 0.26), (0.82, 0.26), color);
    polyline(
        painter,
        rect,
        &[(0.38, 0.26), (0.40, 0.16), (0.60, 0.16), (0.62, 0.26)],
        color,
    );
    polyline(
        painter,
        rect,
        &[(0.26, 0.26), (0.30, 0.86), (0.70, 0.86), (0.74, 0.26)],
        color,
    );
    for x in [0.42, 0.50, 0.58] {
        line(painter, rect, (x, 0.38), (x, 0.74), color);
    }
}

fn rename(painter: &egui::Painter, rect: Rect, color: Color32) {
    line(painter, rect, (0.12, 0.28), (0.48, 0.28), color);
    line(painter, rect, (0.12, 0.46), (0.48, 0.46), color);
    line(painter, rect, (0.12, 0.64), (0.38, 0.64), color);
    filled(
        painter,
        rect,
        &[(0.44, 0.86), (0.56, 0.90), (0.90, 0.44), (0.80, 0.34)],
        color,
    );
}

fn export(painter: &egui::Painter, rect: Rect, color: Color32) {
    polyline(
        painter,
        rect,
        &[(0.18, 0.60), (0.18, 0.86), (0.82, 0.86), (0.82, 0.60)],
        color,
    );
    line(painter, rect, (0.50, 0.74), (0.50, 0.22), color);
    filled(
        painter,
        rect,
        &[(0.50, 0.10), (0.68, 0.34), (0.32, 0.34)],
        color,
    );
}

fn print(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.30, 0.10, 0.70, 0.28, color);
    boxed(painter, rect, 0.12, 0.36, 0.88, 0.66, color);
    boxed(painter, rect, 0.30, 0.52, 0.70, 0.90, color);
    dot(painter, rect, 0.76, 0.46, 0.03, color);
    line(painter, rect, (0.38, 0.64), (0.62, 0.64), color);
}

fn select_all(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.12, 0.16, 0.88, 0.84, color);
    polyline(
        painter,
        rect,
        &[(0.28, 0.50), (0.44, 0.66), (0.72, 0.34)],
        color,
    );
}

fn select_none(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.12, 0.16, 0.88, 0.84, color);
    line(painter, rect, (0.30, 0.50), (0.70, 0.50), color);
}

fn admin(painter: &egui::Painter, rect: Rect, color: Color32) {
    outline(
        painter,
        rect,
        &[
            (0.50, 0.10),
            (0.84, 0.24),
            (0.80, 0.58),
            (0.50, 0.90),
            (0.20, 0.58),
            (0.16, 0.24),
        ],
        color,
    );
    ring(painter, rect, 0.50, 0.42, 0.09, color);
    line(painter, rect, (0.50, 0.51), (0.50, 0.64), color);
}

fn plus(painter: &egui::Painter, rect: Rect, color: Color32) {
    line(painter, rect, (0.50, 0.12), (0.50, 0.88), color);
    line(painter, rect, (0.12, 0.50), (0.88, 0.50), color);
}

fn new_instance(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.10, 0.16, 0.60, 0.68, color);
    boxed(painter, rect, 0.32, 0.32, 0.90, 0.86, color);
    line(painter, rect, (0.46, 0.54), (0.76, 0.54), color);
    line(painter, rect, (0.61, 0.39), (0.61, 0.69), color);
}

fn ascending(painter: &egui::Painter, rect: Rect, color: Color32) {
    block(painter, rect, 0.16, 0.58, 0.34, 0.86, color);
    block(painter, rect, 0.41, 0.38, 0.59, 0.86, color);
    block(painter, rect, 0.66, 0.14, 0.84, 0.86, color);
}

fn descending(painter: &egui::Painter, rect: Rect, color: Color32) {
    block(painter, rect, 0.16, 0.14, 0.34, 0.86, color);
    block(painter, rect, 0.41, 0.38, 0.59, 0.86, color);
    block(painter, rect, 0.66, 0.58, 0.84, 0.86, color);
}

fn image(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.12, 0.18, 0.88, 0.82, color);
    dot(painter, rect, 0.32, 0.36, 0.06, color);
    polyline(
        painter,
        rect,
        &[
            (0.18, 0.74),
            (0.40, 0.46),
            (0.54, 0.62),
            (0.64, 0.52),
            (0.82, 0.74),
        ],
        color,
    );
}

fn video(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.10, 0.26, 0.62, 0.74, color);
    filled(
        painter,
        rect,
        &[(0.64, 0.50), (0.90, 0.28), (0.90, 0.72)],
        color,
    );
}

fn audio(painter: &egui::Painter, rect: Rect, color: Color32) {
    dot(painter, rect, 0.32, 0.74, 0.11, color);
    line(painter, rect, (0.43, 0.74), (0.43, 0.20), color);
    line(painter, rect, (0.43, 0.20), (0.74, 0.28), color);
    line(painter, rect, (0.74, 0.28), (0.74, 0.60), color);
    dot(painter, rect, 0.63, 0.60, 0.08, color);
}

fn pdf(painter: &egui::Painter, rect: Rect, color: Color32) {
    page(painter, rect, color);
    block(painter, rect, 0.34, 0.60, 0.66, 0.72, color);
    line(painter, rect, (0.36, 0.82), (0.64, 0.82), color);
}

fn word(painter: &egui::Painter, rect: Rect, color: Color32) {
    page(painter, rect, color);
    polyline(
        painter,
        rect,
        &[
            (0.34, 0.36),
            (0.40, 0.76),
            (0.50, 0.50),
            (0.60, 0.76),
            (0.66, 0.36),
        ],
        color,
    );
}

fn sheet(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.12, 0.16, 0.88, 0.84, color);
    line(painter, rect, (0.12, 0.38), (0.88, 0.38), color);
    line(painter, rect, (0.12, 0.60), (0.88, 0.60), color);
    line(painter, rect, (0.38, 0.16), (0.38, 0.84), color);
    line(painter, rect, (0.64, 0.16), (0.64, 0.84), color);
}

fn slides(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.10, 0.14, 0.90, 0.72, color);
    filled(
        painter,
        rect,
        &[(0.42, 0.30), (0.42, 0.56), (0.64, 0.43)],
        color,
    );
    line(painter, rect, (0.50, 0.72), (0.50, 0.84), color);
    line(painter, rect, (0.32, 0.88), (0.68, 0.88), color);
}

fn code(painter: &egui::Painter, rect: Rect, color: Color32) {
    polyline(
        painter,
        rect,
        &[(0.42, 0.26), (0.18, 0.50), (0.42, 0.74)],
        color,
    );
    polyline(
        painter,
        rect,
        &[(0.58, 0.26), (0.82, 0.50), (0.58, 0.74)],
        color,
    );
    line(painter, rect, (0.56, 0.22), (0.44, 0.78), color);
}

fn archive(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.14, 0.22, 0.86, 0.86, color);
    line(painter, rect, (0.14, 0.38), (0.86, 0.38), color);
    block(painter, rect, 0.44, 0.38, 0.56, 0.54, color);
}

fn exe(painter: &egui::Painter, rect: Rect, color: Color32) {
    boxed(painter, rect, 0.08, 0.18, 0.92, 0.82, color);
    line(painter, rect, (0.08, 0.34), (0.92, 0.34), color);
    dot(painter, rect, 0.20, 0.26, 0.035, color);
    filled(
        painter,
        rect,
        &[(0.40, 0.46), (0.40, 0.72), (0.66, 0.59)],
        color,
    );
}

fn text(painter: &egui::Painter, rect: Rect, color: Color32) {
    line(painter, rect, (0.16, 0.26), (0.84, 0.26), color);
    line(painter, rect, (0.16, 0.44), (0.84, 0.44), color);
    line(painter, rect, (0.16, 0.62), (0.62, 0.62), color);
    line(painter, rect, (0.16, 0.80), (0.72, 0.80), color);
}

fn unknown(painter: &egui::Painter, rect: Rect, color: Color32) {
    page(painter, rect, color);
    polyline(
        painter,
        rect,
        &[
            (0.40, 0.40),
            (0.46, 0.32),
            (0.58, 0.32),
            (0.64, 0.42),
            (0.52, 0.52),
            (0.52, 0.58),
        ],
        color,
    );
    dot(painter, rect, 0.52, 0.70, 0.035, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Pos2, vec2};

    #[test]
    fn extensions_map_to_categories() {
        assert_eq!(for_file("Report.PDF", false), Icon::Pdf);
        assert_eq!(for_file("notes.TXT", false), Icon::Text);
        assert_eq!(for_file("data.xlsx", false), Icon::Sheet);
        assert_eq!(for_file("budget.csv", false), Icon::Sheet);
        assert_eq!(for_file("deck.pptx", false), Icon::Slides);
        assert_eq!(for_file("song.Mp3", false), Icon::Audio);
        assert_eq!(for_file("clip.MP4", false), Icon::Video);
        assert_eq!(for_file("photo.JPEG", false), Icon::Image);
        assert_eq!(for_file("bundle.zip", false), Icon::Archive);
        assert_eq!(for_file("main.rs", false), Icon::Code);
        assert_eq!(for_file("setup.msi", false), Icon::Exe);
        assert_eq!(for_file("script.bat", false), Icon::Exe);
        assert_eq!(for_file("README", false), Icon::Document);
        assert_eq!(for_file("noext.", false), Icon::Document);
        assert_eq!(for_file(".gitignore", false), Icon::Document);
        assert_eq!(for_file("archive.tar.gz", false), Icon::Archive);
        assert_eq!(for_file("folder.pdf", true), Icon::Folder);
    }

    #[test]
    fn every_icon_paints_without_panicking() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            ..Default::default()
        };
        let icons = [
            Icon::Document,
            Icon::Folder,
            Icon::FolderFile,
            Icon::Filter,
            Icon::Content,
            Icon::Refresh,
            Icon::Zip,
            Icon::NewFile,
            Icon::Calendar,
            Icon::Size,
            Icon::Panel,
            Icon::Sort,
            Icon::Star,
            Icon::Gear,
            Icon::Question,
            Icon::Open,
            Icon::Copy,
            Icon::Edit,
            Icon::Delete,
            Icon::Rename,
            Icon::Export,
            Icon::Print,
            Icon::SelectAll,
            Icon::SelectNone,
            Icon::Admin,
            Icon::Plus,
            Icon::NewInstance,
            Icon::Ascending,
            Icon::Descending,
            Icon::Image,
            Icon::Video,
            Icon::Audio,
            Icon::Pdf,
            Icon::Word,
            Icon::Sheet,
            Icon::Slides,
            Icon::Code,
            Icon::Archive,
            Icon::Exe,
            Icon::Text,
            Icon::Unknown,
        ];
        let mut output = ctx.run_ui(input, |ui| {
            let rect = Rect::from_min_size(Pos2::new(8.0, 8.0), vec2(40.0, 40.0));
            for icon in icons {
                paint(ui.painter(), rect, icon, Color32::WHITE);
                paint_colorful(ui.painter(), rect, icon);
            }
            paint_triangle(ui.painter(), rect, true, Color32::WHITE);
            paint_triangle(ui.painter(), rect, false, Color32::WHITE);
        });
        // epaint asserts on dropped texture deltas that no renderer consumed.
        output.textures_delta.clear();
    }
}
