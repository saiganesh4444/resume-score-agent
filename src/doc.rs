//! Document model: turn extracted text into lines, sections, roles and bullets.
//!
//! Raw text straight from a PDF has one problem that breaks every check: a
//! bullet that wraps onto a second line becomes two bullets. This module
//! re-joins those lines, finds section headings, and groups bullets under the
//! role they belong to. The scorer reads this model instead of raw lines.

use once_cell::sync::Lazy;
use regex::Regex;

// Symbol/Wingdings bullets and broken glyphs from PDF text extraction are
// included, because many PDFs render the bullet as U+FFFD or a private-use
// code point instead of "•".
static BULLET_MARKER: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^\s*[•·▪●‣◦∙*\-–—\u{fffd}\u{f0b7}\u{f0a7}\u{25aa}\u{25cf}\u{25a0}]\s+").unwrap()
});
static YEAR_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b(19|20)\d{2}\b").unwrap());
static MONTH_YEAR: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s+\d{4}\b").unwrap()
});
static DATE_RANGE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(19|20)\d{2}\s*[–—-]\s*((19|20)\d{2}|present|current|now)").unwrap()
});
static PAGE_NO: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^(page\s*)?\d{1,3}(\s*(of|/)\s*\d{1,3})?$").unwrap());
static EMAIL: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\w.+-]+@[\w-]+\.[\w.-]+").unwrap());

/// Section headings we recognise. A heading can also be detected without a
/// keyword: short, no ending punctuation, and followed by content.
pub const HEADINGS: &[&str] = &[
    "professional experience", "work experience", "employment history", "experience",
    "education", "academic background", "technical skills", "core skills", "skills",
    "projects", "personal projects", "certifications", "certificates", "achievements",
    "awards", "honors", "honours", "publications", "summary", "professional summary",
    "profile", "objective", "about", "about me", "interests", "languages", "volunteer",
    "volunteering", "training", "leadership", "activities", "coursework", "contact",
];

/// Words that cannot start a wrapped continuation line.
const CONNECTORS: &[&str] = &[
    "and", "with", "for", "to", "of", "in", "on", "by", "that", "which", "while",
    "including", "using", "via", "across", "from", "as", "or", "but", "at", "per",
];

#[derive(Clone)]
pub struct Section {
    pub name: String,
    /// Index of the heading line, if it was found.
    pub line: Option<usize>,
}

pub struct Document {
    /// Cleaned lines, with wrapped fragments joined. Bullet markers are kept.
    pub lines: Vec<String>,
    /// Bullet text without the marker and without wrapped fragments.
    pub bullets: Vec<String>,
    /// Bullets grouped under each dated role.
    pub roles: Vec<Vec<String>>,
    pub sections: Vec<Section>,
    pub warnings: Vec<String>,
}

impl Document {
    pub fn section_of(&self, name: &str) -> bool {
        self.sections.iter().any(|s| s.name == name)
    }
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

static DIGIT_GAP: Lazy<Regex> = Lazy::new(|| Regex::new(r"(\d)\s+(\d)").unwrap());
static LEAD_LETTER: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b([b-hj-z]) ([a-z]{2,})").unwrap());
static TAIL_LETTER: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b([A-Za-z]{2,}) ([a-z])\b").unwrap());

/// Repair the space that PDF text extraction inserts inside words and numbers.
///
/// `pdf-extract` reads glyph-by-glyph, so a resume can arrive as
/// `Nov 2 0 2 5` or `Ma y 2026`. Those breaks stop date, phone, metric and role
/// detection. Only safe merges are made: digits, a leading single letter and a
/// trailing single letter. Word fragments like `applic ations` are left alone,
/// because merging every short pair would also join real words such as
/// "data analysis".
fn repair_pdf_spacing(line: &str) -> String {
    let mut text = line.to_string();
    loop {
        let next = DIGIT_GAP.replace_all(&text, "$1$2").to_string();
        if next == text {
            break;
        }
        text = next;
    }
    let text = LEAD_LETTER.replace_all(&text, "$1$2").to_string();
    // "Ma y" -> "May", but never join a real word to the one-letter words
    // "a" or "i": "for a team" must stay two words.
    TAIL_LETTER
        .replace_all(&text, |caps: &regex::Captures| {
            let word = &caps[1];
            let letter = &caps[2];
            if letter == "a" || letter == "i" {
                format!("{word} {letter}")
            } else {
                format!("{word}{letter}")
            }
        })
        .to_string()
}

pub fn is_bullet_marker(line: &str) -> bool {
    BULLET_MARKER.is_match(line)
}

pub fn strip_marker(line: &str) -> String {
    BULLET_MARKER.replace(line, "").trim().to_string()
}

fn is_education(line: &str) -> bool {
    let l = line.to_lowercase();
    l.contains("bachelor")
        || l.contains("master")
        || l.contains("university")
        || l.contains("college")
        || l.contains("school")
        || l.contains("b.tech")
        || l.contains("b.e.")
        || l.contains("b.sc")
        || l.contains("m.sc")
        || l.contains("mba")
        || l.contains("ph.d")
        || l.contains("phd")
        || l.contains("gpa")
}

/// A role header carries a date: "Jan 2024 – Present", "2023 - 2025".
pub fn is_role_header(line: &str) -> bool {
    (DATE_RANGE.is_match(line) || MONTH_YEAR.is_match(line) || YEAR_RE.is_match(line))
        && !is_education(line)
        && !is_bullet_marker(line)
        && line.chars().count() <= 160
}

/// Heading: a known keyword, or a short capitalised label with no sentence
/// punctuation. "Where I worked" is not caught, but "EXPERIENCE" and
/// "Professional Experience" are.
pub fn is_heading(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() || t.chars().count() > 45 || is_bullet_marker(t) {
        return false;
    }
    let lower = t.to_lowercase();
    let key = lower.trim_end_matches(':').trim();
    if HEADINGS.contains(&key) {
        return true;
    }
    // "Technical Skills & Tools" — a known word plus a short tail.
    for h in HEADINGS {
        if key.starts_with(h) && key.len() - h.len() <= 18 {
            return true;
        }
    }
    // ALL CAPS short label with no sentence punctuation.
    let letters: Vec<char> = t.chars().filter(|c| c.is_alphabetic()).collect();
    let alpha = letters.len();
    if alpha >= 3
        && alpha <= 40
        && letters.iter().all(|c| c.is_uppercase())
        && !t.ends_with('.')
        && !t.ends_with(',')
        && !t.contains('@')
        && t.split_whitespace().count() <= 4
    {
        return true;
    }
    false
}

fn starts_lower(s: &str) -> bool {
    s.chars().next().map(|c| c.is_lowercase()).unwrap_or(false)
}

fn first_word(s: &str) -> String {
    s.split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(|c: char| !c.is_alphabetic())
        .to_lowercase()
}

/// Should `next` be appended to `prev` instead of starting a new line?
fn should_merge(prev: &str, next: &str) -> bool {
    if prev.is_empty() {
        return false;
    }
    if is_bullet_marker(next) || is_heading(next) || is_role_header(next) {
        return false;
    }
    if EMAIL.is_match(next) || next.contains('@') {
        return false;
    }
    // A wrapped word split with a hyphen: "cross-\nfunctional".
    if prev.ends_with('-') && !prev.ends_with(" -") {
        return true;
    }
    if starts_lower(next) {
        return true;
    }
    if CONNECTORS.contains(&first_word(next).as_str()) && prev.chars().count() >= 20 {
        return true;
    }
    // A wrapped line often starts with a number ("... across\n40 stores").
    // Do not merge on length alone: two bullets with no glyph look identical
    // to a wrapped bullet, and merging them loses bullets.
    let starts_numeric = next
        .chars()
        .next()
        .map(|c| c.is_ascii_digit() || c == '$' || c == '#')
        .unwrap_or(false);
    starts_numeric && prev.chars().count() >= 25
}

fn merge(prev: &mut String, next: &str) {
    if prev.ends_with('-') && !prev.ends_with(" -") {
        prev.pop();
        prev.push_str(next);
    } else {
        prev.push(' ');
        prev.push_str(next);
    }
}

fn section_for(line: &str) -> Option<&'static str> {
    let lower = line.to_lowercase();
    let key = lower.trim_end_matches(':').trim();
    for h in HEADINGS {
        if key == *h || (key.starts_with(h) && key.len() - h.len() <= 18) {
            return Some(match *h {
                "professional experience" | "work experience" | "employment history" | "experience" => "experience",
                "education" | "academic background" => "education",
                "technical skills" | "core skills" | "skills" => "skills",
                "projects" | "personal projects" => "projects",
                "summary" | "professional summary" | "profile" | "objective" | "about" | "about me" => "summary",
                other => other,
            });
        }
    }
    // ALL CAPS labels get mapped by their own text.
    if is_heading(line) {
        let l = line.to_lowercase();
        if l.contains("experience") {
            return Some("experience");
        }
        if l.contains("project") {
            return Some("projects");
        }
        if l.contains("skill") {
            return Some("skills");
        }
        if l.contains("education") {
            return Some("education");
        }
    }
    None
}

pub fn parse(text: &str, format: &str) -> Document {
    let mut lines: Vec<String> = Vec::new();

    for raw in text.lines() {
        let l = clean(raw);
        let l = if format == "pdf" { repair_pdf_spacing(&l) } else { l };
        if l.is_empty() || PAGE_NO.is_match(&l) {
            continue;
        }
        if let Some(prev) = lines.last_mut() {
            if should_merge(prev, &l) {
                merge(prev, &l);
                continue;
            }
        }
        lines.push(l);
    }

    let mut sections: Vec<Section> = Vec::new();
    let mut bullets: Vec<String> = Vec::new();
    let mut roles: Vec<Vec<String>> = Vec::new();
    let mut current_role: Option<Vec<String>> = None;
    let mut current_section: Option<String> = None;
    let mut bullet_lines = 0usize;

    for (i, line) in lines.iter().enumerate() {
        if is_heading(line) && !is_bullet_marker(line) {
            let name = section_for(line).unwrap_or("other").to_string();
            if sections.last().map(|s| s.name != name).unwrap_or(true) {
                sections.push(Section { name: name.clone(), line: Some(i) });
            }
            current_section = Some(name);
            continue;
        }
        if is_role_header(line) {
            if let Some(group) = current_role.take() {
                if !group.is_empty() {
                    roles.push(group);
                }
            }
            current_role = Some(Vec::new());
            continue;
        }

        let in_work = matches!(current_section.as_deref(), Some("experience") | Some("projects"));
        let bullet = if is_bullet_marker(line) {
            Some(clean(&strip_marker(line)))
        } else if in_work
            && line.chars().count() >= 45
            && !EMAIL.is_match(line)
            && !line.contains('@')
        {
            // PDFs often lose the glyph but keep the hanging paragraph.
            Some(line.clone())
        } else {
            None
        };

        if let Some(b) = bullet {
            if b.chars().count() < 20 {
                continue;
            }
            bullet_lines += 1;
            if let Some(role) = current_role.as_mut() {
                role.push(b.clone());
            }
            bullets.push(b);
        }
    }
    if let Some(group) = current_role {
        if !group.is_empty() {
            roles.push(group);
        }
    }

    let mut warnings: Vec<String> = Vec::new();
    if bullets.is_empty() {
        warnings.push(
            "no bullet points found — if the file is a scan or a two-column design, upload a DOCX or a text version"
                .to_string(),
        );
    } else if format == "pdf" && bullet_lines > 0 {
        let glyphs = lines.iter().filter(|l| is_bullet_marker(l)).count();
        if glyphs == 0 {
            warnings.push(
                "the PDF has no bullet characters, so the layout may be misread — a DOCX gives a more accurate score"
                    .to_string(),
            );
        }
    }
    if lines.len() < 8 {
        warnings.push("very little text was extracted — check that the file has selectable text".to_string());
    }

    Document { lines, bullets, roles, sections, warnings }
}
