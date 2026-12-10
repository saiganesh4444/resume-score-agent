use crate::score::DocMeta;
use regex::Regex;
use std::io::Read;
use std::path::Path;

/// Parsed upload: text plus what the ATS checks need to know about the
/// original file (format, tables, images, header/footer contact).
pub struct Extracted {
    pub text: String,
    pub meta: DocMeta,
}

/// Extract text + layout metadata from an uploaded file (PDF, DOCX, TXT, MD).
pub fn parse_document(file_name: &str, data: &[u8]) -> Result<Extracted, String> {
    let ext = Path::new(file_name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "pdf" => extract_pdf(data),
        "docx" => extract_docx(data),
        "txt" | "md" | "text" => Ok(Extracted {
            text: normalize(&String::from_utf8_lossy(data)),
            meta: DocMeta { format: "txt", ..DocMeta::default() },
        }),
        "" => Err("file has no extension — use PDF, DOCX or TXT".into()),
        other => Err(format!("unsupported file type '.{other}' — use PDF, DOCX or TXT")),
    }
}

fn extract_pdf(data: &[u8]) -> Result<Extracted, String> {
    // pdf-extract reads from a path; stage the upload in the temp dir first.
    let tmp = std::env::temp_dir().join(format!("resume-{}.pdf", std::process::id()));
    std::fs::write(&tmp, data).map_err(|e| format!("could not stage PDF: {e}"))?;
    let result = pdf_extract::extract_text(&tmp);
    let _ = std::fs::remove_file(&tmp);
    let text = result.map_err(|e| format!("could not read PDF text (is it a scanned image?): {e}"))?;
    Ok(Extracted {
        text: normalize(&text),
        meta: DocMeta { format: "pdf", ..DocMeta::default() },
    })
}

fn read_entry(archive: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, name: &str) -> Option<String> {
    let mut file = archive.by_name(name).ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    Some(text)
}

fn extract_docx(data: &[u8]) -> Result<Extracted, String> {
    let reader = std::io::Cursor::new(data);
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|e| format!("could not open DOCX: {e}"))?;

    let xml = read_entry(&mut archive, "word/document.xml")
        .ok_or_else(|| "DOCX has no word/document.xml".to_string())?;

    // Layout facts must be captured before the tags are stripped.
    let has_tables = xml.contains("<w:tbl");
    let has_images = xml.contains("<w:drawing") || xml.contains("<w:pict") || xml.contains("<w:object");
    let has_text_boxes = xml.contains("<w:txbxContent");

    // Contact details in a header/footer are skipped by some ATS parsers.
    let mut header_footer_contact = false;
    let hf_names: Vec<String> = (0..archive.len())
        .filter_map(|i| archive.by_index(i).ok().map(|f| f.name().to_string()))
        .filter(|n| n.starts_with("word/header") || n.starts_with("word/footer"))
        .collect();
    for name in hf_names {
        if let Some(hx) = read_entry(&mut archive, &name) {
            let plain = strip_tags(&hx);
            let lower = plain.to_lowercase();
            let digits = plain.chars().filter(|c| c.is_ascii_digit()).count();
            if plain.contains('@') || lower.contains("linkedin.com") || digits >= 9 {
                header_footer_contact = true;
                break;
            }
        }
    }

    // Work paragraph by paragraph so Word bullets and line breaks survive.
    let para_re = Regex::new(r"(?is)<w:p(?:\s[^>]*)?>.*?</w:p>").unwrap();
    let numbered_re = Regex::new(r"(?i)<w:numPr>|ListParagraph|ListBullet|ListNumber").unwrap();
    let mut out = String::new();
    for m in para_re.find_iter(&xml) {
        let para = m.as_str();
        let text = paragraph_text(para);
        if text.trim().is_empty() {
            continue;
        }
        if numbered_re.is_match(para) && !text.starts_with('•') {
            out.push_str("• ");
        }
        for (i, part) in text.split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(part.trim());
        }
        out.push('\n');
    }

    if out.trim().is_empty() {
        // Fallback for documents with no <w:p> (rare, but cheap to handle).
        out = strip_tags(&xml);
    }

    Ok(Extracted {
        text: normalize(&out),
        meta: DocMeta {
            format: "docx",
            has_tables,
            has_images,
            has_text_boxes,
            header_footer_contact,
        },
    })
}

/// Text of one `<w:p>` paragraph, with tabs and breaks kept.
fn paragraph_text(para: &str) -> String {
    let tab_re = Regex::new(r"(?i)<w:tab[^>]*/>").unwrap();
    let break_re = Regex::new(r"(?i)<w:(?:br|cr)[^>]*/?>").unwrap();
    let run_re = Regex::new(r"(?is)<w:t(?:\s[^>]*)?>(.*?)</w:t>").unwrap();

    let s = tab_re.replace_all(para, " ");
    let s = break_re.replace_all(&s, "\n");
    let mut text = String::new();
    for cap in run_re.captures_iter(&s) {
        text.push_str(cap.get(1).map(|m| m.as_str()).unwrap_or(""));
    }
    if text.trim().is_empty() {
        text = strip_tags(&s);
    }
    decode_entities(&text)
}

fn strip_tags(xml: &str) -> String {
    let re = Regex::new(r"<[^>]+>").unwrap();
    let s = re.replace_all(xml, " ");
    decode_entities(&s)
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#8217;", "'")
        .replace("&#8216;", "'")
        .replace("&#8220;", "\"")
        .replace("&#8221;", "\"")
        .replace("&#8211;", "–")
        .replace("&#8226;", "•")
        .replace("&nbsp;", " ")
}

/// Collapse exotic whitespace and trim line ends. Wrapped bullets are joined
/// later by `doc::parse`, which knows where a bullet starts.
fn normalize(text: &str) -> String {
    let re = Regex::new(r"[ \t\u{00a0}]+").unwrap();
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let line = line.replace('\u{000c}', "");
        let line = re.replace_all(&line, " ").trim().to_string();
        out.push_str(&line);
        out.push('\n');
    }
    out
}
