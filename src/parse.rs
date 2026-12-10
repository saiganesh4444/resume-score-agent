use crate::score::DocMeta;
use regex::Regex;
use std::path::Path;

/// Parsed upload: plain text plus what the ATS checks need to know about the
/// original file (format, tables, images).
pub struct Extracted {
    pub text: String,
    pub meta: DocMeta,
}

/// Extract plain text + layout metadata from an uploaded file (PDF, DOCX, TXT, MD).
pub fn parse_document(file_name: &str, data: &[u8]) -> Result<Extracted, String> {
    let ext = Path::new(file_name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "pdf" => extract_pdf(data),
        "docx" => extract_docx(data),
        "txt" | "md" | "text" => Ok(Extracted {
            text: String::from_utf8_lossy(data).to_string(),
            meta: DocMeta {
                format: "txt",
                has_tables: false,
                has_images: false,
                has_text_boxes: false,
                header_footer_contact: false,
            },
        }),
        "" => Err("file has no extension — use PDF, DOCX or TXT".into()),
        other => Err(format!("unsupported file type '.{other}' — use PDF, DOCX or TXT")),
    }
}

fn extract_pdf(data: &[u8]) -> Result<Extracted, String> {
    // pdf-extract reads from a path; stage the upload in the temp dir first.
    let tmp = std::env::temp_dir().join(format!("rea-resume-{}.pdf", std::process::id()));
    std::fs::write(&tmp, data).map_err(|e| format!("could not stage PDF: {e}"))?;
    let result = pdf_extract::extract_text(&tmp);
    let _ = std::fs::remove_file(&tmp);
    let text = result.map_err(|e| format!("could not read PDF text (is it a scanned image?): {e}"))?;
    Ok(Extracted {
        text: normalize(text),
        meta: DocMeta {
            format: "pdf",
            // PDF tables/images are not reliably detectable from raw bytes
            // (compressed object streams cause false positives), so report
            // text-only unless extraction itself fails on a scanned PDF.
            has_tables: false,
            has_images: false,
            has_text_boxes: false,
            header_footer_contact: false,
        },
    })
}

fn extract_docx(data: &[u8]) -> Result<Extracted, String> {
    use std::io::Read;

    let cursor = std::io::Cursor::new(data);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("invalid DOCX archive: {e}"))?;
    let mut xml = String::new();
    {
        let mut entry = archive
            .by_name("word/document.xml")
            .map_err(|_| "not a valid DOCX (missing word/document.xml)".to_string())?;
        entry
            .read_to_string(&mut xml)
            .map_err(|e| format!("could not read DOCX content: {e}"))?;
    }

    // Layout facts must be captured before the tags are stripped.
    let has_tables = xml.contains("<w:tbl") || xml.contains("<w:tbl>");
    let has_images = xml.contains("<w:drawing") || xml.contains("<w:pict") || xml.contains("<w:object");
    let has_text_boxes = xml.contains("<w:txbxContent");

    let tag_re = Regex::new(r"<[^>]+>").unwrap();

    // Contact details in a header/footer are often skipped by ATS parsers.
    // Read the header/footer parts and look for an email, phone or LinkedIn.
    let mut header_footer_contact = false;
    let hf_names: Vec<String> = (0..archive.len())
        .filter_map(|i| archive.by_index(i).ok().map(|f| f.name().to_string()))
        .filter(|n| n.starts_with("word/header") || n.starts_with("word/footer"))
        .collect();
    for name in hf_names {
        if let Ok(mut f) = archive.by_name(&name) {
            let mut hx = String::new();
            if f.read_to_string(&mut hx).is_ok() {
                let plain = tag_re.replace_all(&hx, " ");
                let plain = decode_entities(plain.as_ref());
                let lower = plain.to_lowercase();
                let digits = plain.chars().filter(|c| c.is_ascii_digit()).count();
                if plain.contains('@') || lower.contains("linkedin.com") || digits >= 9 {
                    header_footer_contact = true;
                    break;
                }
            }
        }
    }

    // Paragraph and line breaks -> newlines, then keep the text runs.
    let paragraph_re = Regex::new(r"(?i)</w:p>").unwrap();
    let run_re = Regex::new(r"(?i)<w:tab[^>]*/>").unwrap();
    let break_re = Regex::new(r"(?i)<w:br[^>]*/>").unwrap();

    let xml = paragraph_re.replace_all(&xml, "\n").to_string();
    let xml = run_re.replace_all(&xml, "\t").to_string();
    let xml = break_re.replace_all(&xml, "\n").to_string();
    let plain = tag_re.replace_all(&xml, "").to_string();
    Ok(Extracted {
        text: normalize(decode_entities(&plain)),
        meta: DocMeta { format: "docx", has_tables, has_images, has_text_boxes, header_footer_contact },
    })
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#8217;", "'")
        .replace("&#8220;", "\"")
        .replace("&#8221;", "\"")
        .replace("&#8226;", "•")
        .replace("&nbsp;", " ")
}

fn normalize(text: String) -> String {
    // Collapse exotic whitespace, de-hyphenate line-broken words, trim line ends.
    let re = Regex::new(r"[ \t]+").unwrap();
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let line = re.replace_all(line, " ").trim().to_string();
        out.push_str(&line);
        out.push('\n');
    }
    out.replace("-\n", "")
}
