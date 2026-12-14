//! Exporting the result list as CSV and as a printable page.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The most rows one export writes; a guard against a stray unfiltered index turning a click into
/// a gigabyte file. The UI says when the list was shortened.
pub const MAX_ROWS: usize = 200_000;

/// One result, already formatted for display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub folder: String,
    pub size: u64,
    pub modified: String,
}

/// A file name for an export, under the desktop when there is one.
pub fn default_path(file_name: &str) -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    if let Some(home) = home {
        let desktop = PathBuf::from(home).join("Desktop");
        if desktop.is_dir() {
            return desktop.join(file_name);
        }
    }
    std::env::temp_dir().join(file_name)
}

/// CSV with a header row. Fields are quoted only when they contain a separator, a quote or a
/// line break, which keeps ordinary paths readable.
pub fn csv(rows: &[Row]) -> String {
    let mut out = String::with_capacity(rows.len() * 80 + 64);
    out.push_str("Name,Folder Path,Size (bytes),Last Modified\r\n");
    for row in rows {
        out.push_str(&quote(&row.name));
        out.push(',');
        out.push_str(&quote(&row.folder));
        out.push(',');
        out.push_str(&row.size.to_string());
        out.push(',');
        out.push_str(&quote(&row.modified));
        out.push_str("\r\n");
    }
    out
}

fn quote(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Writes the CSV with a UTF-8 BOM so spreadsheet programs detect the encoding.
pub fn write_csv(path: &Path, rows: &[Row]) -> io::Result<()> {
    let mut bytes = Vec::with_capacity(rows.len() * 80 + 128);
    bytes.extend_from_slice(b"\xEF\xBB\xBF");
    bytes.extend_from_slice(csv(rows).as_bytes());
    fs::write(path, bytes)
}

/// A stand-alone page for printing or saving as PDF.
pub fn html(rows: &[Row], query: &str) -> String {
    let title = if query.trim().is_empty() {
        "All files".to_string()
    } else {
        format!("Files matching “{}”", escape(query))
    };
    let mut out = String::with_capacity(rows.len() * 120 + 512);
    out.push_str(
        "<!doctype html><meta charset=\"utf-8\"><title>H-DesktopSearch results</title>\
         <style>body{font:13px system-ui,sans-serif;margin:24px;color:#1b1b1b}\
         h1{font-size:18px;margin:0 0 4px}p{color:#555;margin:0 0 16px}\
         table{border-collapse:collapse;width:100%}th,td{text-align:left;padding:4px 8px;\
         border-bottom:1px solid #ddd;vertical-align:top}th{background:#f3f4f6}\
         td.size{text-align:right;white-space:nowrap}td.date{white-space:nowrap}</style>",
    );
    out.push_str(&format!("<h1>{title}</h1>"));
    out.push_str(&format!(
        "<p>{}</p><table><thead><tr><th>Name</th><th>Folder Path</th><th>Size</th>\
         <th>Last Modified</th></tr></thead><tbody>",
        rows.len()
    ));
    for row in rows {
        out.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td class=\"size\">{}</td><td class=\"date\">{}</td></tr>",
            escape(&row.name),
            escape(&row.folder),
            crate::util::format_size(row.size),
            escape(&row.modified)
        ));
    }
    out.push_str("</tbody></table>");
    out
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, folder: &str) -> Row {
        Row {
            name: name.to_string(),
            folder: folder.to_string(),
            size: 1234,
            modified: "2026-12-14 09:30".to_string(),
        }
    }

    #[test]
    fn csv_quotes_only_what_it_has_to() {
        let text = csv(&[row("plain.txt", r"C:\Users\me"), row("a,b.txt", r"C:\a")]);
        assert!(text.starts_with("Name,Folder Path,Size (bytes),Last Modified\r\n"));
        assert!(text.contains("plain.txt,C:\\Users\\me,1234,"));
        assert!(text.contains("\"a,b.txt\""));
    }

    #[test]
    fn csv_escapes_quotes() {
        let text = csv(&[row("say \"hi\".txt", r"C:\x")]);
        assert!(text.contains("\"say \"\"hi\"\".txt\""));
    }

    #[test]
    fn html_escapes_markup_in_names() {
        let page = html(&[row("<b>&.txt", "<folder>")], "a&b");
        assert!(page.contains("&lt;b&gt;&amp;.txt"));
        assert!(page.contains("&lt;folder&gt;"));
        assert!(page.contains("a&amp;b"));
        assert!(!page.contains("<b>&.txt"));
    }

    #[test]
    fn the_default_path_ends_with_the_requested_name() {
        let path = default_path("h-desktop-search-results.csv");
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some("h-desktop-search-results.csv")
        );
    }
}
