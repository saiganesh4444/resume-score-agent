use regex::Regex;
use std::path::Path;

/// Extract plain text from an uploaded file (PDF, DOCX, TXT, MD).
pub fn extract_text(file_name: &str, data: &[u8]) -> Result<String, String> {
    let ext = Path::new(file_name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "pdf" => extract_pdf(data),
        "docx" => extract_docx(data),
        "txt" | "md" | "text" => Ok(String::from_utf8_lossy(data).to_string()),
        "" => Err("file has no extension — use PDF, DOCX or TXT".into()),
        other => Err(format!("unsupported file type '.{other}' — use PDF, DOCX or TXT")),
    }
}

fn extract_pdf(data: &[u8]) -> Result<String, String> {
    // pdf-extract reads from a path; stage the upload in the temp dir first.
    let tmp = std::env::temp_dir().join(format!("rea-resume-{}.pdf", std::process::id()));
    std::fs::write(&tmp, data).map_err(|e| format!("could not stage PDF: {e}"))?;
    let result = pdf_extract::extract_text(&tmp);
    let _ = std::fs::remove_file(&tmp);
    let text = result.map_err(|e| format!("could not read PDF text (is it a scanned image?): {e}"))?;
    Ok(normalize(text))
}

fn extract_docx(data: &[u8]) -> Result<String, String> {
    let cursor = std::io::Cursor::new(data);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("invalid DOCX archive: {e}"))?;
    let mut entry = archive
        .by_name("word/document.xml")
        .map_err(|_| "not a valid DOCX (missing word/document.xml)".to_string())?;
    let mut xml = String::new();
    use std::io::Read;
    entry
        .read_to_string(&mut xml)
        .map_err(|e| format!("could not read DOCX content: {e}"))?;

    // Paragraph and line breaks -> newlines, then keep the text runs.
    let paragraph_re = Regex::new(r"(?i)</w:p>").unwrap();
    let run_re = Regex::new(r"(?i)<w:tab[^>]*/>").unwrap();
    let break_re = Regex::new(r"(?i)<w:br[^>]*/>").unwrap();
    let tag_re = Regex::new(r"<[^>]+>").unwrap();

    let xml = paragraph_re.replace_all(&xml, "\n").to_string();
    let xml = run_re.replace_all(&xml, "\t").to_string();
    let xml = break_re.replace_all(&xml, "\n").to_string();
    let plain = tag_re.replace_all(&xml, "").to_string();
    Ok(normalize(decode_entities(&plain)))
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
