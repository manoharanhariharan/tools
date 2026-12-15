//! Text previews for document formats that have no plain-text file.
//!
//! PDFs and OpenXML/ODF documents are read on the preview thread and reduced to their text, so
//! selecting one shows its content instead of a placeholder card. Rendering the original layout
//! would need a PDF/DOCX engine; the text layer is enough to recognise and read the document, and
//! the pane says that layout and images are not shown.
//!
//! Anything malformed returns `None`; the preview pane then falls back to its typed card.

use std::io::{Cursor, Read};

/// Largest document whose text is extracted. Both parsers read the file into memory.
pub const MAX_DOCUMENT_BYTES: u64 = 64 * 1024 * 1024;
/// Most characters kept from an extracted document, so a huge book cannot slow the pane down.
const MAX_TEXT_CHARS: usize = 250_000;
/// Width the first PDF page is rendered at, before it is scaled to the pane.
const PDF_PAGE_WIDTH: f32 = 900.0;
/// Height cap for very tall pages; the preview pane is never that tall.
const PDF_PAGE_MAX_HEIGHT: f32 = 1400.0;

/// Renders page `page` (0-based) of a PDF as an image.
///
/// Returns `(width, height, rgba, page_count)`. `pdf-render` is a pure-Rust rasterizer, so the
/// preview does not depend on a PDF viewer, a shell extension or a browser being installed.
pub fn pdf_page(bytes: &[u8], page: usize) -> Option<(usize, usize, Vec<u8>, usize)> {
    use pdf_interpret::InterpreterSettings;
    use pdf_interpret::pdf_syntax::Pdf;
    use pdf_render::{RenderSettings, render};
    use vello_cpu::color::palette::css::WHITE;

    let pdf = Pdf::new(bytes.to_vec()).ok()?;
    let pages = pdf.pages();
    let target = pages.get(page)?;
    let (width, height) = target.render_dimensions();
    if !(width.is_finite() && height.is_finite()) || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let scale = (PDF_PAGE_WIDTH / width)
        .min(PDF_PAGE_MAX_HEIGHT / height)
        .clamp(0.2, 3.0);
    let settings = RenderSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
        ..Default::default()
    };
    let pixmap = render(target, &InterpreterSettings::default(), &settings);
    let (pixel_width, pixel_height) = (pixmap.width() as usize, pixmap.height() as usize);
    if pixel_width == 0 || pixel_height == 0 {
        return None;
    }
    Some((
        pixel_width,
        pixel_height,
        pixmap.data_as_u8_slice().to_vec(),
        pages.len(),
    ))
}

/// Converts a `.docx` document to PDF bytes with `docxide-pdf`, so its pages can be rendered like
/// a PDF's instead of showing only the extracted text.
pub fn docx_pdf(bytes: &[u8]) -> Option<Vec<u8>> {
    let options = docxide_pdf::ConvertOptions::new();
    docxide_pdf::convert(bytes, &options)
        .ok()
        .map(|out| out.pdf)
}

/// Renders page `page` (0-based) of a `.docx` document as an image, or `None` when conversion or
/// rendering fails.
pub fn docx_page(bytes: &[u8], page: usize) -> Option<(usize, usize, Vec<u8>, usize)> {
    let pdf = docx_pdf(bytes)?;
    pdf_page(&pdf, page)
}

/// Extracts the text layer of a PDF.
///
/// `pdf-extract` is pure Rust and catches its own parser errors; a panic on a damaged file must
/// not take the preview thread with it, so it is treated as "no preview".
pub fn pdf_text(bytes: &[u8]) -> Option<(String, bool)> {
    let extracted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pdf_extract::extract_text_from_mem(bytes)
    }))
    .ok()?
    .ok()?;
    finish(extracted)
}

/// Extracts the text of a `.docx` file from `word/document.xml`.
///
/// Paragraphs become lines and table cells are tab-separated, the same reading as a plain-text
/// export of the document.
pub fn docx_text(bytes: &[u8]) -> Option<(String, bool)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let name = archive
        .file_names()
        .find(|name| name.replace('\\', "/") == "word/document.xml")?
        .to_owned();
    let mut document = archive.by_name(&name).ok()?;
    let mut xml = String::new();
    document.read_to_string(&mut xml).ok()?;
    let text = xml_to_text(&xml, b"w");
    finish(text)
}

/// Extracts the text of an `.odt` file from `content.xml`.
pub fn odt_text(bytes: &[u8]) -> Option<(String, bool)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut document = archive.by_name("content.xml").ok()?;
    let mut xml = String::new();
    document.read_to_string(&mut xml).ok()?;
    let text = xml_to_text(&xml, b"text");
    finish(text)
}

/// Extracts the text of an `.xlsx` workbook: one line per non-empty row, cells separated by
/// tabs, and a heading per sheet when there is more than one.
pub fn xlsx_text(bytes: &[u8]) -> Option<(String, bool)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let shared = {
        let mut strings = Vec::new();
        if let Ok(mut file) = archive.by_name("xl/sharedStrings.xml") {
            let mut xml = String::new();
            file.read_to_string(&mut xml).ok()?;
            strings = shared_strings(&xml);
        }
        strings
    };
    let mut worksheets: Vec<(u32, String)> = archive
        .file_names()
        .filter_map(|name| {
            let rest = name
                .strip_prefix("xl/worksheets/sheet")?
                .strip_suffix(".xml")?;
            let number = rest.parse::<u32>().ok()?;
            Some((number, name.to_owned()))
        })
        .collect();
    worksheets.sort_by_key(|(number, _)| *number);
    if worksheets.is_empty() {
        return None;
    }
    let mut out = String::new();
    for (index, (_, name)) in worksheets.iter().enumerate() {
        let mut file = archive.by_name(name).ok()?;
        let mut xml = String::new();
        file.read_to_string(&mut xml).ok()?;
        let sheet = worksheet_rows(&xml, &shared);
        if !sheet.trim().is_empty() {
            if worksheets.len() > 1 {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&format!("Sheet {}\n", index + 1));
            }
            out.push_str(&sheet);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    finish(out)
}

/// Text of each `<si>` entry in `xl/sharedStrings.xml`, in index order.
fn shared_strings(xml: &str) -> Vec<String> {
    use quick_xml::Reader;
    use quick_xml::events::Event;

    let mut reader = Reader::from_str(xml);
    let mut strings = Vec::new();
    let mut current = String::new();
    let mut in_si = false;
    let mut in_t = false;
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(event) => match event.name().as_ref() {
                b"si" => {
                    in_si = true;
                    current.clear();
                }
                b"t" if in_si => in_t = true,
                _ => {}
            },
            Event::Empty(event) if event.name().as_ref() == b"t" && in_si => {}
            Event::End(event) => match event.name().as_ref() {
                b"si" => {
                    in_si = false;
                    strings.push(std::mem::take(&mut current));
                }
                b"t" => in_t = false,
                _ => {}
            },
            Event::Text(event) if in_t => {
                if let Ok(value) = event.decode() {
                    current.push_str(&value);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    strings
}

/// Rows of one worksheet, with shared-string references resolved and trailing empty cells
/// dropped.
fn worksheet_rows(xml: &str, shared: &[String]) -> String {
    use quick_xml::Reader;
    use quick_xml::events::Event;

    let mut reader = Reader::from_str(xml);
    let mut out = String::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut cell_type = String::new();
    let mut in_cell = false;
    let mut in_value = false;
    let mut in_text = false;
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(event) => match event.name().as_ref() {
                b"row" => row.clear(),
                b"c" => {
                    in_cell = true;
                    cell.clear();
                    cell_type.clear();
                    for attribute in event.attributes().flatten() {
                        if attribute.key.as_ref() == b"t" {
                            cell_type = String::from_utf8_lossy(&attribute.value).into_owned();
                        }
                    }
                }
                b"v" if in_cell => in_value = true,
                b"t" if in_cell => in_text = true,
                _ => {}
            },
            Event::End(event) => match event.name().as_ref() {
                b"c" if in_cell => {
                    in_cell = false;
                    let value = if cell_type == "s" {
                        cell.parse::<usize>()
                            .ok()
                            .and_then(|index| shared.get(index))
                            .cloned()
                            .unwrap_or_default()
                    } else if cell_type == "b" {
                        if cell == "1" {
                            "TRUE".into()
                        } else {
                            "FALSE".into()
                        }
                    } else {
                        cell.clone()
                    };
                    row.push(value);
                }
                b"v" => in_value = false,
                b"t" => in_text = false,
                b"row" => {
                    while row.last().is_some_and(|last| last.trim().is_empty()) {
                        row.pop();
                    }
                    if row.iter().any(|value| !value.trim().is_empty()) {
                        out.push_str(&row.join("\t"));
                        out.push('\n');
                    }
                }
                _ => {}
            },
            Event::Text(event) if in_value || in_text => {
                if let Ok(value) = event.decode() {
                    cell.push_str(&value);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

/// Extracts the text of a `.pptx` presentation, one paragraph per line and a slide heading
/// before each slide.
pub fn pptx_text(bytes: &[u8]) -> Option<(String, bool)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut slides: Vec<(u32, String)> = archive
        .file_names()
        .filter_map(|name| {
            let rest = name
                .strip_prefix("ppt/slides/slide")?
                .strip_suffix(".xml")?;
            let number = rest.parse::<u32>().ok()?;
            Some((number, name.to_owned()))
        })
        .collect();
    slides.sort_by_key(|(number, _)| *number);
    if slides.is_empty() {
        return None;
    }
    let mut out = String::new();
    for (index, (_, name)) in slides.iter().enumerate() {
        let mut file = archive.by_name(name).ok()?;
        let mut xml = String::new();
        file.read_to_string(&mut xml).ok()?;
        let text = slide_paragraphs(&xml);
        if text.trim().is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("Slide {}\n{}\n", index + 1, text.trim_end()));
    }
    finish(out)
}

/// All text runs of a slide, one line per `<a:p>` paragraph.
fn slide_paragraphs(xml: &str) -> String {
    use quick_xml::Reader;
    use quick_xml::events::Event;

    let mut reader = Reader::from_str(xml);
    let mut out = String::new();
    let mut in_text = false;
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(event) => {
                if event.name().as_ref() == b"a:t" {
                    in_text = true;
                }
            }
            Event::End(event) => match event.name().as_ref() {
                b"a:t" => in_text = false,
                b"a:p" => out.push('\n'),
                _ => {}
            },
            Event::Text(event) if in_text => {
                if let Ok(value) = event.decode() {
                    out.push_str(&value);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

/// Walks a document XML file and collects its text with paragraph and table cell breaks.
///
/// `namespace` is the prefix of the elements that carry the text (`w` in WordprocessingML,
/// `text` in OpenDocument).
fn xml_to_text(xml: &str, namespace: &[u8]) -> String {
    use quick_xml::Reader;
    use quick_xml::events::Event;

    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut out = String::new();
    let mut in_text = false;
    let mut cell_depth = 0usize;
    // Word wraps every run in `<w:t>`, while OpenDocument puts text directly in `<text:p>`.
    let word = namespace == b"w";
    let text_tag = qualified(namespace, b"t");
    let p_tag = qualified(namespace, b"p");
    let tab_tag = qualified(namespace, b"tab");
    let br_tag = qualified(namespace, b"br");
    let cr_tag = qualified(namespace, b"cr");
    let tbl_tag = qualified(namespace, b"tbl");
    let tc_tag = qualified(namespace, b"tc");
    let tr_tag = qualified(namespace, b"tr");

    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(event) => {
                let name = event.name();
                if name.as_ref() == text_tag.as_slice() {
                    in_text = true;
                } else if name.as_ref() == p_tag.as_slice() {
                    in_text = !word;
                } else if name.as_ref() == tab_tag.as_slice() {
                    out.push('\t');
                } else if name.as_ref() == br_tag.as_slice() || name.as_ref() == cr_tag.as_slice() {
                    out.push('\n');
                } else if name.as_ref() == tbl_tag.as_slice() {
                    // A table breaks the paragraph around it.
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                } else if name.as_ref() == tc_tag.as_slice() {
                    cell_depth += 1;
                }
            }
            Event::Empty(event) => {
                let name = event.name();
                if name.as_ref() == tab_tag.as_slice() {
                    out.push('\t');
                } else if name.as_ref() == br_tag.as_slice() || name.as_ref() == cr_tag.as_slice() {
                    out.push('\n');
                }
            }
            Event::End(event) => {
                let name = event.name();
                if name.as_ref() == text_tag.as_slice() {
                    in_text = false;
                } else if name.as_ref() == p_tag.as_slice() {
                    in_text = false;
                    if cell_depth > 0 {
                        out.push(' ');
                    } else {
                        out.push('\n');
                    }
                } else if name.as_ref() == tc_tag.as_slice() {
                    cell_depth = cell_depth.saturating_sub(1);
                    while out.ends_with(' ') {
                        out.pop();
                    }
                    out.push('\t');
                } else if name.as_ref() == tr_tag.as_slice() {
                    if out.ends_with('\t') {
                        out.pop();
                    }
                    out.push('\n');
                } else if name.as_ref() == tbl_tag.as_slice() && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            Event::Text(event) if in_text => {
                if let Ok(value) = event.decode() {
                    out.push_str(&value);
                }
            }
            Event::CData(event) if in_text => {
                if let Ok(value) = event.decode() {
                    out.push_str(&value);
                }
            }
            Event::GeneralRef(event) if in_text => {
                if let Some(ch) = event.resolve_char_ref().ok().flatten() {
                    out.push(ch);
                } else if let Ok(name) = event.decode() {
                    match name.as_ref() {
                        "amp" => out.push('&'),
                        "lt" => out.push('<'),
                        "gt" => out.push('>'),
                        "quot" => out.push('"'),
                        "apos" => out.push('\''),
                        _ => {}
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

/// `prefix:local` as bytes, the expanded form quick-xml reports for namespaced elements.
fn qualified(prefix: &[u8], local: &[u8]) -> Vec<u8> {
    let mut name = Vec::with_capacity(prefix.len() + 1 + local.len());
    name.extend_from_slice(prefix);
    name.push(b':');
    name.extend_from_slice(local);
    name
}

/// Tidies extracted text and caps its length. Returns `None` for an empty document.
fn finish(text: String) -> Option<(String, bool)> {
    // Collapse runs of blank lines and trailing spaces left by the converters.
    let mut tidy = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        tidy.push_str(line);
        tidy.push('\n');
    }
    let text = tidy.trim_end().to_string();
    if text.is_empty() {
        return None;
    }
    let mut truncated = false;
    let text = if text.chars().count() > MAX_TEXT_CHARS {
        truncated = true;
        let end = text
            .char_indices()
            .nth(MAX_TEXT_CHARS)
            .map_or(text.len(), |(index, _)| index);
        text[..end].trim_end().to_string()
    } else {
        text
    };
    Some((text, truncated))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Builds a small valid PDF with one page and one text run.
    fn one_page_pdf(text: &str) -> Vec<u8> {
        let stream = format!("BT /F1 24 Tf 72 720 Td ({text}) Tj ET");
        let objects: Vec<String> = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>"
                .into(),
            format!(
                "<< /Length {} >>\nstream\n{stream}\nendstream",
                stream.len()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{}\nendobj\n", index + 1, object));
        }
        let xref_at = pdf.len();
        pdf.push_str(&format!(
            "xref\n0 {}\n0000000000 65535 f \n",
            objects.len() + 1
        ));
        for offset in offsets {
            pdf.push_str(&format!("{offset:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
            objects.len() + 1
        ));
        pdf.into_bytes()
    }

    #[test]
    fn pdf_text_reaches_the_page_text() {
        let pdf = one_page_pdf("Hello preview");
        let (text, truncated) = pdf_text(&pdf).expect("a text layer");
        assert!(text.contains("Hello preview"), "{text:?}");
        assert!(!truncated);
    }

    #[test]
    fn the_first_pdf_page_renders_to_rgba() {
        let pdf = one_page_pdf("Rendered page");
        let (width, height, rgba, pages) = pdf_page(&pdf, 0).expect("a rendered page");
        assert!(width > 100 && height > 100, "{width}x{height}");
        assert_eq!(rgba.len(), width * height * 4);
        assert_eq!(pages, 1);
        assert!(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] < 240 || p[1] < 240 || p[2] < 240),
            "the page has drawn content"
        );
        assert!(pdf_page(&pdf, 1).is_none(), "a missing page is declined");
    }

    #[test]
    fn docx_documents_convert_and_render_a_page() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Rendered Word page</w:t></w:r></w:p></w:body></w:document>"#;
        let docx = zip_doc("word/document.xml", xml);
        let (width, height, rgba, pages) = docx_page(&docx, 0).expect("a rendered Word page");
        assert!(width > 100 && height > 100, "{width}x{height}");
        assert_eq!(rgba.len(), width * height * 4);
        assert!(pages >= 1);
        assert!(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] < 240 || p[1] < 240 || p[2] < 240),
            "the Word page has drawn content"
        );
    }

    #[test]
    fn damaged_pdfs_are_declined() {
        assert!(pdf_text(b"not a pdf").is_none());
    }

    /// Writes a `.docx` (or `.odt` when `document` is `content.xml`) into memory.
    fn zip_doc(name: &str, xml: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let cursor = Cursor::new(&mut bytes);
            let mut writer = zip::ZipWriter::new(cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer.start_file(name, options).unwrap();
            writer.write_all(xml.as_bytes()).unwrap();
            writer.finish().unwrap();
        }
        bytes
    }

    #[test]
    fn docx_text_reads_paragraphs_and_table_cells() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
            <w:p><w:r><w:t>First</w:t></w:r><w:r><w:t> line</w:t></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            <w:p><w:r><w:t>Last</w:t></w:r></w:p>
        </w:body></w:document>"#;
        let docx = zip_doc("word/document.xml", xml);
        let (text, truncated) = docx_text(&docx).expect("docx text");
        assert_eq!(text, "First line\nA\tB\nLast");
        assert!(!truncated);
    }

    #[test]
    fn odt_text_reads_content_xml() {
        let xml = r#"<office:document-content xmlns:office="urn:oasis" xmlns:text="urn:oasis">
            <office:body><office:text><text:p>One</text:p><text:p>Two</text:p></office:text></office:body>
        </office:document-content>"#;
        let odt = zip_doc("content.xml", xml);
        let (text, _) = odt_text(&odt).expect("odt text");
        assert_eq!(text, "One\nTwo");
    }

    #[test]
    fn xlsx_text_reads_shared_and_inline_cells() {
        let mut bytes = Vec::new();
        {
            let cursor = Cursor::new(&mut bytes);
            let mut writer = zip::ZipWriter::new(cursor);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("xl/sharedStrings.xml", options).unwrap();
            writer
                .write_all(
                    br#"<sst><si><t>Name</t></si><si><t>Count</t></si><si><r><t>Ap</t></r><r><t>ples</t></r></si></sst>"#,
                )
                .unwrap();
            writer
                .start_file("xl/worksheets/sheet1.xml", options)
                .unwrap();
            writer
                .write_all(
                    br#"<worksheet><sheetData>
                        <row><c t="s"><v>0</v></c><c t="s"><v>1</v></c></row>
                        <row><c t="s"><v>2</v></c><c><v>42</v></c><c t="inlineStr"><is><t>ok</t></is></c><c/></row>
                        <row><c/><c/></row>
                    </sheetData></worksheet>"#,
                )
                .unwrap();
            writer.finish().unwrap();
        }
        let (text, truncated) = xlsx_text(&bytes).expect("xlsx text");
        assert_eq!(text, "Name\tCount\nApples\t42\tok");
        assert!(!truncated);
    }

    #[test]
    fn pptx_text_reads_slide_paragraphs() {
        let xml = r#"<p:sld xmlns:p="urn:p" xmlns:a="urn:a"><p:cSld><p:spTree><p:sp><p:txBody>
            <a:p><a:r><a:t>Title line</a:t></a:r></a:p>
            <a:p><a:r><a:t>Body</a:t></a:r></a:p>
        </p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#;
        let pptx = zip_doc("ppt/slides/slide1.xml", xml);
        let (text, _) = pptx_text(&pptx).expect("pptx text");
        assert_eq!(text, "Slide 1\nTitle line\nBody");
    }

    #[test]
    fn missing_document_parts_are_declined() {
        assert!(docx_text(&zip_doc("other.xml", "<x/>")).is_none());
        assert!(odt_text(&zip_doc("content.xml", "")).is_none());
        assert!(docx_text(b"not a zip").is_none());
        assert!(xlsx_text(b"not a zip").is_none());
        assert!(pptx_text(b"not a zip").is_none());
    }

    #[test]
    fn long_text_is_truncated_on_a_character_boundary() {
        let long = "é".repeat(MAX_TEXT_CHARS + 10);
        let (text, truncated) = finish(long).expect("text");
        assert!(truncated);
        assert_eq!(text.chars().count(), MAX_TEXT_CHARS);
    }
}
