//! Deterministic resume scoring engine.
//!
//! Every check earns partial credit (Resume Worded-style "n/10") instead of a
//! binary pass/fail, so the 0–100 score moves smoothly and the "what to fix"
//! list can be sorted by the points each fix is actually worth.
//! The same resume always gets the same score.

use once_cell::sync::Lazy;
use regex::Regex;
use serde::Serialize;
use std::collections::HashMap;

#[derive(Serialize, Clone)]
pub struct Check {
    pub id: &'static str,
    pub label: String,
    pub detail: String,
    pub earned: f64,
    pub max: u32,
    pub passed: bool,
}

#[derive(Serialize)]
pub struct Category {
    pub key: &'static str,
    pub label: &'static str,
    pub weight: u32,
    pub score: u32,
    pub checks: Vec<Check>,
}

#[derive(Serialize, Clone)]
pub struct LineItem {
    pub text: String,
    pub status: &'static str, // "strong" | "fix"
    pub reason: String,
    pub suggestion: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai_rewrite: Option<String>,
}

#[derive(Serialize)]
pub struct Summary {
    pub checks_total: usize,
    pub checks_passed: usize,
    pub strong_lines: usize,
    pub fix_lines: usize,
    pub word_count: usize,
    pub bullet_count: usize,
    pub level: String,
    pub words_range: String,
}

#[derive(Serialize)]
pub struct JobTarget {
    pub applied: bool,
    pub relevancy: u32,
    pub matched: Vec<String>,
    pub missing: Vec<String>,
}

#[derive(Serialize)]
pub struct ScoreResponse {
    pub score: u32,
    pub grade: String,
    pub summary: Summary,
    pub categories: Vec<Category>,
    pub lines: Vec<LineItem>,
    pub job_target: Option<JobTarget>,
    pub agent_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_note: Option<String>,
}

// ---------------------------------------------------------------- regexes

static EMAIL_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\w.+-]+@[\w-]+\.[\w.-]+").unwrap());
static PHONE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\+?\d[\d\s().-]{7,}\d").unwrap());
static LINKEDIN_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)linkedin\.com/in/[\w-]+").unwrap());
static URL_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)https?://|www\.\w+\.\w+").unwrap());
static YEAR_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b(19|20)\d{2}\b").unwrap());
static DATE_RANGE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\b(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s*(19|20)?\d{2}\s*[–—-]\s*((jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s*(19|20)?\d{2}|present|now)").unwrap());
static METRIC_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\d|\b(million|billion|k\b|hours?|days?|weeks?|months?|years?)").unwrap());
static PASSIVE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\b(was|were|been|being)\s+\w+ed\b").unwrap());
static FIRST_PERSON_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\b(i|my|me|our)\b").unwrap());
static DOUBLE_SPACE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[^\s]  +[^\s]").unwrap());
static WEIRD_CHAR_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[^\x00-\x7F€£¥•–—'%&]").unwrap());
static UNNECESSARY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?im)^\s*(references(\s+available(\s+upon\s+request)?)?|objective|hobbies|interests|personal\s+statement)\s*:?\s*$").unwrap()
});

const STRONG_VERBS: &[&str] = &[
    "led", "managed", "built", "designed", "launched", "created", "increased", "reduced",
    "improved", "delivered", "developed", "implemented", "drove", "achieved", "generated",
    "optimized", "negotiated", "scaled", "streamlined", "coordinated", "established",
    "spearheaded", "engineered", "analyzed", "authored", "owned", "executed", "mentored",
    "standardized", "consolidated", "accelerated", "expanded", "secured", "saved", "cut",
    "grew", "won", "shipped", "migrated", "automated", "restructured", "recruited", "trained",
    "resolved", "identified", "produced", "maintained", "integrated", "validated", "audited",
];

const WEAK_PHRASES: &[&str] = &[
    "responsible for", "helped", "worked on", "assisted", "assisting", "various", "duties",
    "etc.", "and so on", "in charge of", "participated", "involved in", "familiar with",
    "took care of", "handled", "worked with", "help with", "tasked with",
];

// Resume-Worded-style "buzzwords" check: filler branding that screeners discount.
const BUZZWORDS: &[&str] = &[
    "team player", "hard worker", "hard-working", "results-driven", "results oriented",
    "think outside the box", "synergy", "excellent communication", "excellent communicator",
    "detail-oriented", "detail oriented", "self-motivated", "self-starter", "go-getter",
    "cutting-edge", "world-class", "first-class", "proven track record", "thought leader",
    "passionate", "dynamic", "innovative", "strategic thinker", "creative thinker",
    "seasoned", "guru", "ninja", "rockstar", "hit the ground running", "value-add",
    "best of breed", "evangelist", "loyal", "dedicated", "hardworking",
];

const FILLERS: &[&str] = &[" very ", " really ", " quite ", " literally ", " basically ", " actually "];

const VAGUE_WORDS: &[&str] = &["multiple", "several", "many", "some", "stuff", "things", "etc"];

const STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "your", "their", "they", "them",
    "have", "has", "been", "were", "will", "would", "could", "about", "into", "over",
];

// ---------------------------------------------------------------- helpers

fn words(s: &str) -> Vec<&str> {
    s.split_whitespace().collect()
}

fn clamp01(r: f64) -> f64 {
    r.clamp(0.0, 1.0)
}

fn graded(id: &'static str, label: &str, detail: String, ratio: f64, max: u32) -> Check {
    let r = clamp01(ratio);
    Check {
        id,
        label: label.to_string(),
        detail,
        earned: r * max as f64,
        max,
        passed: r >= 0.999,
    }
}

fn binary(id: &'static str, label: &str, detail: String, passed: bool, max: u32) -> Check {
    graded(id, label, detail, if passed { 1.0 } else { 0.0 }, max)
}

fn category(key: &'static str, label: &'static str, weight: u32, checks: Vec<Check>) -> Category {
    let max: f64 = checks.iter().map(|c| c.max as f64).sum();
    let got: f64 = checks.iter().map(|c| c.earned).sum();
    let score = if max == 0.0 { 100 } else { (got / max * 100.0).round() as u32 };
    Category { key, label, weight, score, checks }
}

fn grade_label(score: u32) -> &'static str {
    match score {
        90..=100 => "Interview-ready",
        75..=89 => "Strong",
        60..=74 => "Good start",
        40..=59 => "Needs work",
        _ => "Rebuild needed",
    }
}

/// 1.0 inside [min,max], ramping down outside it.
fn range_ratio(value: usize, min: usize, max: usize) -> f64 {
    let v = value as f64;
    let lo = min as f64;
    let hi = max as f64;
    if v >= lo && v <= hi {
        1.0
    } else if v < lo {
        clamp01(v / lo)
    } else {
        clamp01(1.0 - (v - hi) / (hi * 0.5))
    }
}

fn find_header(lines: &[String], candidates: &[&str]) -> f64 {
    let mut best: f64 = 0.0;
    for l in lines {
        let t = l.trim().to_lowercase();
        if t.len() >= 40 {
            continue;
        }
        for c in candidates {
            if t == *c {
                return 1.0;
            }
            if t.starts_with(c) && t.len() - c.len() <= 4 {
                best = best.max(0.7);
            }
        }
    }
    best
}

fn extract_bullets(lines: &[String]) -> Vec<String> {
    let marker_re: Regex = Regex::new(r"^\s*[•·▪●‣*\-–—]\s+").unwrap();
    let marked: Vec<String> = lines
        .iter()
        .filter(|l| marker_re.is_match(l))
        .map(|l| marker_re.replace(l, "").trim().to_string())
        .filter(|l| l.chars().count() >= 25)
        .collect();

    if marked.len() >= 3 {
        return marked;
    }

    // Fallback: substantive non-header, non-date, non-contact lines.
    let header_re: Regex = Regex::new(r"(?i)^(experience|work experience|professional experience|employment history|education|skills|summary|objective|projects|certifications|contact|name|references)\s*:?$").unwrap();
    lines
        .iter()
        .map(|l| l.trim().to_string())
        .filter(|l| {
            let chars = l.chars().count();
            chars >= 45
                && !header_re.is_match(l)
                && !DATE_RANGE_RE.is_match(l)
                && !LINKEDIN_RE.is_match(l)
                && !EMAIL_RE.is_match(l)
                && !UNNECESSARY_RE.is_match(l)
        })
        .collect()
}

fn bullet_start_verb(bullet: &str) -> bool {
    let first = bullet
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(|c: char| !c.is_alphabetic())
        .to_lowercase();
    is_power_verb(&first)
}

/// Public so the rewrite agent can verify a line already opens with a power verb.
pub fn is_power_verb(word: &str) -> bool {
    STRONG_VERBS.contains(&word)
}

fn count_hits(hay: &str, needles: &[&str]) -> usize {
    needles.iter().filter(|n| hay.contains(**n)).count()
}

fn first_hit(hay: &str, needles: &[&str]) -> Option<String> {
    needles.iter().find(|n| hay.contains(**n)).map(|n| n.to_string())
}

// ---------------------------------------------------------------- level

struct Level {
    label: &'static str,
    min_words: usize,
    max_words: usize,
}

fn detect_level(text: &str) -> Level {
    let lower = text.to_lowercase();
    const ENTRY: &[&str] = &["junior", "intern", "entry-level", "entry level", "graduate", "new grad", "assistant"];
    const SENIOR: &[&str] = &["senior", "principal", "staff ", "head of", "director", "lead ", "manager", "chief"];

    let entry = ENTRY.iter().any(|w| lower.contains(w));
    let senior = SENIOR.iter().any(|w| lower.contains(w));

    let years: Vec<i32> = YEAR_RE
        .find_iter(text)
        .filter_map(|m| m.as_str().parse().ok())
        .filter(|y: &i32| (1975..=2030).contains(y))
        .collect();
    let span = if years.len() >= 2 {
        years.iter().max().copied().unwrap_or(0) - years.iter().min().copied().unwrap_or(0)
    } else {
        0
    };

    if entry && span <= 3 {
        Level { label: "junior", min_words: 350, max_words: 550 }
    } else if senior || span >= 8 {
        Level { label: "senior", min_words: 450, max_words: 750 }
    } else {
        Level { label: "mid-level", min_words: 400, max_words: 700 }
    }
}

// ---------------------------------------------------------------- checks

fn contact_checks(lines: &[String], body: &str) -> Vec<Check> {
    let has_name = lines
        .first()
        .map(|l| {
            let t = l.trim();
            t.chars().count() <= 60
                && !t.contains('@')
                && !YEAR_RE.is_match(t)
                && words(t).len() <= 6
                && t.chars().any(|c| c.is_uppercase())
        })
        .unwrap_or(false);
    let email = EMAIL_RE.find(body).map(|m| m.as_str().to_string());
    let has_phone = PHONE_RE.is_match(body);
    let has_linkedin = LINKEDIN_RE.is_match(body);

    vec![
        binary("name", "Name at the top", if has_name { "first line reads like a name".into() } else { "no clear name found on the first line".into() }, has_name, 10),
        binary("email", "Professional email", email.clone().unwrap_or_else(|| "no email address found".into()), email.is_some(), 10),
        binary("phone", "Phone number", if has_phone { "phone number present".into() } else { "no phone number found".into() }, has_phone, 10),
        binary("linkedin", "LinkedIn profile URL", if has_linkedin { "LinkedIn URL present".into() } else { "add linkedin.com/in/yourname — recruiters look you up".into() }, has_linkedin, 10),
    ]
}

fn length_checks(word_count: usize, bullets: &[String], level: &Level) -> Vec<Check> {
    let bullet_n = bullets.len();
    let avg_bullet = if bullet_n == 0 {
        0
    } else {
        bullets.iter().map(|b| words(b).len()).sum::<usize>() / bullet_n
    };
    let substance = if bullet_n == 0 {
        0.0
    } else {
        bullets.iter().filter(|b| words(b).len() >= 12).count() as f64 / bullet_n as f64
    };

    let range = format!("{}–{} words for a {} resume", level.min_words, level.max_words, level.label);
    let word_detail = if range_ratio(word_count, level.min_words, level.max_words) >= 0.999 {
        format!("{word_count} words — inside the {range}")
    } else if word_count < level.min_words {
        format!("{word_count} words — below the {range}")
    } else {
        format!("{word_count} words — above the {range}")
    };

    vec![
        graded("word-range", "Length & depth", word_detail, range_ratio(word_count, level.min_words, level.max_words), 12),
        graded("bullet-count", "8–30 bullet points", format!("{} bullets found", bullet_n), range_ratio(bullet_n, 8, 30), 8),
        graded("bullet-length", "Avg bullet ≤ 30 words", format!("average bullet is {avg_bullet} words"), if avg_bullet == 0 { 0.0 } else { range_ratio(avg_bullet, 10, 30) }, 7),
        graded("substance", "Bullets carry real detail", format!("{:.0}% of bullets are 12+ words", substance * 100.0), substance / 0.8, 7),
    ]
}

fn structure_checks(lines: &[String], text: &str) -> Vec<Check> {
    let experience = find_header(lines, &["experience", "work experience", "professional experience", "employment history"]);
    let education = find_header(lines, &["education"]);
    let skills = find_header(lines, &["skills"]);

    let joined = lines.join("\n");
    let date_ranges = DATE_RANGE_RE.find_iter(&joined).count();
    let years = YEAR_RE.find_iter(&joined).count();

    let header_like = lines
        .iter()
        .filter(|l| {
            let t = l.trim();
            t.chars().count() <= 35
                && t.chars().filter(|c| c.is_uppercase()).count() >= 2
                && !t.contains('@')
        })
        .count();

    let marker_re: Regex = Regex::new(r"^\s*[•·▪●‣*\-–—]\s+").unwrap();
    let marked_total: usize = lines.iter().filter(|l| marker_re.is_match(l)).count();

    // Unnecessary sections screeners skip (Resume Worded's "Unnecessary sections").
    let mut unnecessary: Vec<&str> = Vec::new();
    for cap in UNNECESSARY_RE.captures_iter(text) {
        unnecessary.push(cap.get(1).map(|m| m.as_str()).unwrap_or("section"));
    }
    let lower = text.to_lowercase();
    let has_degree = lower.contains("b.s") || lower.contains("b.a") || lower.contains("bachelor")
        || lower.contains("m.s") || lower.contains("m.b.a") || lower.contains("master")
        || lower.contains("ph.d") || lower.contains("university") || lower.contains("college");
    let has_high_school = lower.contains("high school");
    if has_degree && has_high_school {
        unnecessary.push("high school");
    }
    let unnecessary_ratio = clamp01(1.0 - unnecessary.len() as f64 * 0.25);
    let unnecessary_detail = if unnecessary.is_empty() {
        "no filler sections — clean".to_string()
    } else {
        format!("remove: {}", unnecessary.join(", "))
    };

    let dates_ok = clamp01((date_ranges.max(years.saturating_sub(1))) as f64 / 3.0);

    vec![
        binary("has-experience", "Experience section", if experience > 0.0 { "found".into() } else { "add an 'Experience' section — it's what recruiters scan first".into() }, experience > 0.0, 10),
        binary("has-education", "Education section", if education > 0.0 { "found".into() } else { "add an 'Education' section".into() }, education > 0.0, 8),
        binary("has-skills", "Skills section", if skills > 0.0 { "found".into() } else { "add a 'Skills' section — ATS keyword scanners look for it".into() }, skills > 0.0, 8),
        graded("dates", "Role dates present", format!("{date_ranges} date ranges, {years} year mentions"), dates_ok, 10),
        graded("section-count", "≥ 3 section headings", format!("{header_like} heading-like lines found"), clamp01(header_like as f64 / 4.0), 8),
        binary("bullets-marked", "Consistent bullet markers", if marked_total >= 3 { format!("{marked_total} marked bullets") } else { "no bullet markers — use • at the start of each achievement".into() }, marked_total >= 3, 6),
        graded("no-filler-sections", "No unnecessary sections", unnecessary_detail, unnecessary_ratio, 10),
    ]
}

fn impact_checks(bullets: &[String], body: &str) -> Vec<Check> {
    let total = bullets.len().max(1) as f64;
    let n = bullets.len();

    let with_metric = bullets.iter().filter(|b| METRIC_RE.is_match(&b.to_lowercase())).count();
    let verb_start = bullets.iter().filter(|b| bullet_start_verb(b)).count();
    let weak_hits = bullets.iter().filter(|b| first_hit(&b.to_lowercase(), WEAK_PHRASES).is_some()).count();
    let first_person = FIRST_PERSON_RE.find_iter(body).count();
    let vague = bullets.iter().filter(|b| first_hit(&b.to_lowercase(), VAGUE_WORDS).is_some()).count();
    let passive = bullets.iter().filter(|b| PASSIVE_RE.is_match(b)).count();
    let too_long = bullets.iter().filter(|b| words(b).len() > 34).count();

    let metric_pct = with_metric as f64 / total * 100.0;
    let verb_pct = verb_start as f64 / total * 100.0;
    let passive_ratio = passive as f64 / total;

    let quantify_detail = if metric_pct >= 50.0 {
        format!("{:.0}% of bullets quantify an outcome ({with_metric}/{n}) — recruiter-grade", metric_pct)
    } else {
        format!("{:.0}% of bullets quantify an outcome ({with_metric}/{n}) — aim for 50%+", metric_pct)
    };

    let passive_ratio_score = if passive_ratio <= 0.15 {
        1.0
    } else {
        clamp01(1.0 - (passive_ratio - 0.15) / 0.35)
    };

    vec![
        graded("quantify", "Quantify impact", quantify_detail, metric_pct / 50.0, 10),
        graded("verb-start", "Start with a power verb", format!("{:.0}% start with a power verb ({verb_start}/{n})", verb_pct), verb_pct / 70.0, 10),
        graded("no-weak-phrases", "No weak filler phrases", if weak_hits == 0 { "clean".into() } else { format!("{weak_hits} bullet(s) use 'responsible for', 'helped', 'various'…") }, 1.0 - weak_hits as f64 / 3.0, 10),
        graded("no-first-person", "No first-person pronouns", if first_person == 0 { "'I/my/our' never used — correct for resumes".into() } else { format!("{first_person} first-person pronoun(s) — drop them") }, 1.0 - first_person as f64 * 0.5, 8),
        graded("no-vague", "No vague scope words", if vague == 0 { "clean".into() } else { format!("{vague} bullet(s) use 'multiple/several/many' — name the real number") }, 1.0 - vague as f64 / 2.0, 8),
        graded("active-voice", "Active voice", format!("{passive} passive construction(s) detected"), passive_ratio_score, 8),
        graded("bullet-concise", "Bullets ≤ 34 words", if too_long == 0 { "all bullets concise".into() } else { format!("{too_long} bullet(s) too long — split them") }, 1.0 - too_long as f64 / total, 8),
    ]
}

fn wording_checks(bullets: &[String], body: &str) -> Vec<Check> {
    let lower = body.to_lowercase();
    let buzzword_hits = count_hits(&lower, BUZZWORDS);
    let filler_hits = FILLERS.iter().filter(|f| lower.contains(*f)).count();

    // Repetition: same bullet opener used 3+ times, near-duplicate bullets,
    // and repeated 3-word phrases.
    let openers: Vec<String> = bullets
        .iter()
        .filter_map(|b| b.split_whitespace().next().map(|w| w.to_lowercase().trim_matches(|c: char| !c.is_alphabetic()).to_string()))
        .filter(|w| w.len() > 2)
        .collect();
    let mut opener_counts: HashMap<&str, usize> = HashMap::new();
    for o in &openers {
        *opener_counts.entry(o.as_str()).or_insert(0) += 1;
    }
    let repeated_openers: Vec<String> = opener_counts
        .iter()
        .filter(|(_, c)| **c >= 3)
        .map(|(w, c)| format!("{w} ×{c}"))
        .collect();

    let mut seen: HashMap<String, usize> = HashMap::new();
    for b in bullets {
        let key = words(&b.to_lowercase()).iter().take(5).cloned().collect::<Vec<_>>().join(" ");
        *seen.entry(key).or_insert(0) += 1;
    }
    let near_dupes = seen.values().filter(|c| **c > 1).count();

    let mut phrase_counts: HashMap<String, usize> = HashMap::new();
    let lower_words: Vec<&str> = lower.split_whitespace().collect();
    for w in lower_words.windows(3) {
        if w.iter().any(|t| t.len() < 4 || STOPWORDS.contains(t)) {
            continue;
        }
        *phrase_counts.entry(w.join(" ")).or_insert(0) += 1;
    }
    let repeated_phrases: Vec<String> = phrase_counts
        .iter()
        .filter(|(_, c)| **c >= 3)
        .map(|(p, _)| p.clone())
        .take(3)
        .collect();

    let mut rep_penalty = 0.0;
    rep_penalty += repeated_openers.len() as f64 * 2.5;
    rep_penalty += near_dupes as f64 * 3.0;
    rep_penalty += repeated_phrases.len() as f64 * 2.0;
    let repetition_ratio = clamp01(1.0 - rep_penalty / 6.0);

    let repetition_detail = if rep_penalty == 0.0 {
        "no repeated openers or duplicate lines".to_string()
    } else {
        let mut parts = Vec::new();
        if !repeated_openers.is_empty() {
            parts.push(format!("repeated openers: {}", repeated_openers.join(", ")));
        }
        if near_dupes > 0 {
            parts.push(format!("{near_dupes} near-duplicate bullet(s)"));
        }
        if !repeated_phrases.is_empty() {
            parts.push(format!("repeated phrase(s): '{}'", repeated_phrases[0]));
        }
        parts.join(" · ")
    };

    vec![
        graded("buzzwords", "Buzzwords", if buzzword_hits == 0 { "clean — no screeners-discounted filler".into() } else { format!("{buzzword_hits} buzzword(s) found — replace with evidence") }, 1.0 - buzzword_hits as f64 * 0.2, 10),
        graded("repetition", "Repetition", repetition_detail, repetition_ratio, 10),
        graded("fillers", "No filler adverbs", if filler_hits == 0 { "clean".into() } else { format!("{filler_hits} filler word(s) like 'very/really/quite'") }, 1.0 - filler_hits as f64 * 0.3, 10),
    ]
}

fn ats_checks(text: &str, body: &str) -> Vec<Check> {
    let weird = WEIRD_CHAR_RE.find_iter(text).count();
    let double_space = DOUBLE_SPACE_RE.is_match(text);
    let word_list: Vec<&str> = body.split_whitespace().collect();
    let repeats = word_list.windows(2).filter(|w| w[0] == w[1]).count();
    let urls = URL_RE.find_iter(body).count();

    let sentences: Vec<&str> = body
        .split(|c| c == '.' || c == '!' || c == '?')
        .filter(|s| s.trim().chars().count() > 3)
        .collect();
    let avg_sentence = if sentences.is_empty() {
        0
    } else {
        sentences.iter().map(|s| words(s).len()).sum::<usize>() / sentences.len()
    };

    let weird_ratio = if weird <= 2 { 1.0 } else { clamp01(1.0 - (weird - 2) as f64 / 12.0) };
    let sentence_ratio = if avg_sentence == 0 {
        0.5
    } else if avg_sentence <= 28 {
        1.0
    } else {
        clamp01(1.0 - (avg_sentence - 28) as f64 / 17.0)
    };

    vec![
        graded("clean-chars", "Standard characters only", if weird <= 2 { "clean text".into() } else { format!("{weird} unusual characters that ATS parsers may mangle") }, weird_ratio, 10),
        binary("no-double-space", "No double spaces", if double_space { "double spaces found — tighten spacing".into() } else { "clean spacing".into() }, !double_space, 8),
        graded("no-repeat-words", "No repeated words", if repeats == 0 { "clean".into() } else { format!("{repeats} repeated word(s) like 'the the'") }, 1.0 - repeats as f64 / 3.0, 10),
        graded("sentence-length", "Readable sentence length", format!("average sentence is {avg_sentence} words"), sentence_ratio, 10),
        graded("no-trackers", "Lean contact block", if urls <= 2 { "contact block stays parseable".into() } else { format!("{urls} URLs — keep only LinkedIn + portfolio") }, if urls <= 2 { 1.0 } else { clamp01(1.0 - (urls - 2) as f64 / 3.0) }, 6),
    ]
}

// ---------------------------------------------------------------- scoring

pub fn score_resume(text: &str, job_description: &str) -> ScoreResponse {
    let lines: Vec<String> = text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    let body = text.to_lowercase();
    let word_count = words(text).len();
    let bullets = extract_bullets(&lines);
    let level = detect_level(text);

    let categories = vec![
        category("contact", "Contact details", 10, contact_checks(&lines, &body)),
        category("length", "Length & depth", 15, length_checks(word_count, &bullets, &level)),
        category("structure", "Structure & sections", 15, structure_checks(&lines, text)),
        category("impact", "Bullet impact", 25, impact_checks(&bullets, &body)),
        category("wording", "Wording & repetition", 15, wording_checks(&bullets, &body)),
        category("ats", "ATS & readability", 20, ats_checks(text, &body)),
    ];

    // Overall = weighted average of category scores (weights sum to 100).
    let score = categories
        .iter()
        .map(|c| c.score as f64 * c.weight as f64)
        .sum::<f64>()
        / 100.0;
    let score = score.round() as u32;

    let line_items: Vec<LineItem> = bullets.iter().map(|b| analyze_line(b)).collect();

    let checks_total: usize = categories.iter().map(|c| c.checks.len()).sum();
    let checks_passed: usize = categories.iter().flat_map(|c| &c.checks).filter(|c| c.passed).count();

    let job_target = if job_description.chars().count() >= 60 {
        Some(keyword_target(text, job_description))
    } else {
        None
    };

    ScoreResponse {
        score,
        grade: grade_label(score).to_string(),
        summary: Summary {
            checks_total,
            checks_passed,
            strong_lines: line_items.iter().filter(|l| l.status == "strong").count(),
            fix_lines: line_items.iter().filter(|l| l.status == "fix").count(),
            word_count,
            bullet_count: bullets.len(),
            level: level.label.to_string(),
            words_range: format!("{}–{}", level.min_words, level.max_words),
        },
        categories,
        lines: line_items,
        job_target,
        agent_available: crate::agent::agent_configured(),
        agent_note: None,
    }
}

// ---------------------------------------------------------------- line analysis

fn analyze_line(bullet: &str) -> LineItem {
    let lower = bullet.to_lowercase();
    let n_words = words(bullet).len();
    let mut reasons: Vec<String> = Vec::new();
    let mut suggestion = String::new();

    if let Some(p) = first_hit(&lower, WEAK_PHRASES) {
        reasons.push(format!("weak phrase '{p}'"));
        suggestion = format!(
            "Replace '{p}' with a power verb — e.g. {}.",
            if p == "responsible for" { "Led / Owned / Delivered" } else { "Built / Drove / Delivered" }
        );
    }
    if FIRST_PERSON_RE.is_match(bullet) {
        reasons.push("first-person pronoun".into());
        if suggestion.is_empty() {
            suggestion = "Drop 'I/my' — start directly with the action.".into();
        }
    }
    if let Some(b) = first_hit(&lower, BUZZWORDS) {
        reasons.push(format!("buzzword '{b}'"));
        if suggestion.is_empty() {
            suggestion = format!("Replace '{b}' with concrete proof of the skill.");
        }
    }
    let has_metric = METRIC_RE.is_match(&lower);
    if !has_metric {
        reasons.push("no measurable result".into());
        if suggestion.is_empty() {
            suggestion = "Add a number: %, $, headcount, or time saved (e.g. 'cut onboarding from 6 weeks to 4').".into();
        }
    }
    if !bullet_start_verb(bullet) && !reasons.iter().any(|r| r.contains("weak phrase")) {
        reasons.push("doesn't start with an action verb".into());
        if suggestion.is_empty() {
            suggestion = "Start the line with a strong verb: Led, Built, Launched, Reduced, Negotiated…".into();
        }
    }
    if let Some(v) = first_hit(&lower, VAGUE_WORDS) {
        reasons.push(format!("vague '{v}'"));
        if suggestion.is_empty() {
            suggestion = format!("Replace '{v}' with the exact number.");
        }
    }
    if n_words > 34 {
        reasons.push("too long".into());
        if suggestion.is_empty() {
            suggestion = "Split into two bullets — one outcome each.".into();
        }
    }

    let status = if reasons.is_empty() { "strong" } else { "fix" };
    let reason = if reasons.is_empty() {
        "Strong: action verb + measurable result".to_string()
    } else {
        reasons.join(" · ")
    };
    if suggestion.is_empty() {
        suggestion = "Keep as is.".into();
    }

    LineItem { text: bullet.to_string(), status, reason, suggestion, ai_rewrite: None }
}

// ---------------------------------------------------------------- job targeting

fn tokenize(s: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "you", "are", "with", "that", "this", "will", "have", "has",
        "from", "your", "our", "who", "what", "when", "where", "their", "they", "them",
        "about", "into", "more", "other", "work", "team", "role", "job", "can", "all", "any",
        "must", "would", "should", "years", "year", "including", "ability", "strong", "good",
        "well", "also", "within", "per", "via", "using", "etc", "like", "such", "required",
        "youll", "theyll", "weve", "youre", "theyre", "our", "ours", "their", "them",
        "will", "shall", "may", "each", "every", "both", "few", "more", "most", "other",
        "some", "such", "than", "too", "very", "just", "only", "own", "same", "so", "too",
        "because", "until", "while", "during", "above", "below", "between", "under", "again",
        "further", "once", "here", "there", "how", "why", "what", "which", "who", "whom",
        "these", "those", "its", "it's", "youll", "youve", "you'd", "we", "us", "our",
        "plus", "across", "along", "without", "within", "ensure", "help", "need", "want",
        "looking", "candidate", "ideal", "someone", "join", "exciting", "opportunity",
        "apply", "please", "send", "resume", "cv", "salary", "benefit", "office", "remote",
        "hybrid", "onsite", "full", "part", "time", "type", "equal", "employer", "diversity",
        "inclusion", "legal", "authorized", "sponsorship", "visa", "citizen", "perks",
    ];
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3 && !STOP.contains(w))
        .map(|w| w.trim_end_matches('s').to_string())
        .filter(|w| w.len() >= 3)
        .collect()
}

/// Broad skill/keyword vocabulary — a keyword the job mentions that lives here
/// counts more than generic prose, because these are what ATS filters scan for.
const SKILL_VOCAB: &[&str] = &[
    // engineering
    "python", "java", "javascript", "typescript", "c++", "c#", "golang", "rust", "kotlin",
    "swift", "ruby", "php", "scala", "perl", "sql", "nosql", "mysql", "postgres", "mongodb",
    "redis", "graphql", "rest", "api", "microservice", "react", "angular", "vue", "node",
    "django", "flask", "spring", "rails", "nextjs", "frontend", "backend", "fullstack",
    "html", "css", "sass", "webpack", "git", "github", "gitlab", "bitbucket", "docker",
    "kubernetes", "terraform", "ansible", "aws", "azure", "gcp", "linux", "unix", "bash",
    "ci/cd", "jenkins", "devops", "sre", "cloud", "serverless", "lambda", "microservice",
    "security", "penetration", "encryption", "oauth", "kubernetes", "helm", "redis",
    "kafka", "rabbitmq", "spark", "hadoop", "airflow", "etl", "datawarehouse", "snowflake",
    "redshift", "bigquery", "databricks", "elasticsearch", "kibana", "grafana", "prometheus",
    "testing", "jest", "pytest", "junit", "cypress", "playwright", "selenium", "tdd",
    "agile", "scrum", "kanban", "jira", "confluence", "figma", "sketch", "storybook",
    // data / ml
    "pandas", "numpy", "scikit", "tensorflow", "pytorch", "keras", "machine", "learning",
    "deep", "neural", "nlp", "computer", "vision", "regression", "classification", "clustering",
    "forecasting", "statistics", "statistical", "a/b", "experiment", "modeling", "algorithm",
    "data", "analysis", "analytical", "analytics", "visualization", "tableau", "power", "bi",
    "looker", "excel", "vba", "dashboard", "kpi", "metric", "pipeline", "feature", "embedding",
    "llm", "genai", "transformer", "prompt", "rag", "fine", "tuning", "mlops",
    // product
    "roadmap", "backlog", "prioritization", "stakeholder", "discovery", "user", "research",
    "wireframe", "prototype", "okr", "kpi", "prd", "requirement", "sprint", "launch",
    "adoption", "retention", "churn", "funnel", "conversion", "monetization", "pricing",
    "b2b", "b2c", "saas", "market", "competitive", "positioning", "segmentation",
    // business / ops
    "forecast", "budget", "p&l", "revenue", "margin", "procurement", "supply", "chain",
    "logistics", "inventory", "compliance", "audit", "risk", "stakeholder", "negotiation",
    "contract", "vendor", "onboarding", "retention", "recruiting", "performance", "review",
    "compensation", "payroll", "onboarding", "training", "policy", "procedure", "workflow",
    "optimization", "efficiency", "automation", "scalable", "architecture", "strategy",
    "communication", "presentation", "leadership", "mentor", "collaboration", "cross-functional",
    "writing", "editing", "seo", "sem", "content", "campaign", "brand", "social", "email",
    "marketing", "growth", "acquisition", "crm", "salesforce", "hubspot", "outbound",
    "pipeline", "quota", "account", "client", "customer", "support", "success", "escalation",
    "design", "typography", "layout", "accessibility", "responsive", "interaction", "research",
    "clinical", "patient", "diagnosis", "treatment", "emr", "hipaa", "nursing", "care",
    "curriculum", "lesson", "instruction", "assessment", "student", "classroom", "teaching",
    "accounting", "reconciliation", "gaap", "ifrs", "tax", "ledger", "invoice", "billing",
    "translation", "bilingual", "spanish", "french", "mandarin", "german", "japanese",
];

/// Role-specific keyword banks (Perplexity plan item: "role-specific keyword banks").
/// When the resume/job targets one of these roles, its vocabulary is weighted
/// heavier so relevancy reflects what the screener actually filters on.
const ROLE_BANKS: &[(&str, &[&str])] = &[
    ("software engineer", &[
        "python", "java", "javascript", "typescript", "c++", "golang", "rust", "react", "node",
        "django", "flask", "spring", "api", "rest", "graphql", "microservice", "docker",
        "kubernetes", "aws", "azure", "gcp", "terraform", "git", "ci/cd", "jenkins", "testing",
        "pytest", "jest", "junit", "agile", "scrum", "linux", "bash", "sql", "mongodb", "redis",
        "kafka", "system", "design", "algorithm", "debugging", "performance", "security",
    ]),
    ("data scientist", &[
        "python", "sql", "pandas", "numpy", "scikit", "tensorflow", "pytorch", "machine",
        "learning", "deep", "learning", "nlp", "regression", "classification", "clustering",
        "statistics", "statistical", "a/b", "experiment", "tableau", "power", "bi", "excel",
        "forecasting", "modeling", "algorithm", "feature", "pipeline", "airflow", "spark",
        "data", "analysis", "analytical", "visualization", "causal", "hypothesis", "dashboard",
    ]),
    ("product manager", &[
        "roadmap", "backlog", "prioritization", "stakeholder", "discovery", "user", "research",
        "wireframe", "prototype", "okr", "kpi", "prd", "requirement", "sprint", "launch",
        "adoption", "retention", "churn", "funnel", "conversion", "pricing", "b2b", "b2c",
        "saas", "competitive", "positioning", "strategy", "agile", "scrum", "figma", "analytics",
        "sql", "a/b", "testing", "roadmap", "cross-functional", "communication", "leadership",
    ]),
    ("marketing manager", &[
        "campaign", "brand", "seo", "sem", "content", "social", "email", "marketing", "growth",
        "acquisition", "conversion", "funnel", "crm", "salesforce", "hubspot", "budget",
        "analytics", "tableau", "copywriting", "market", "research", "segmentation", "positioning",
        "retention", "churn", "roi", "kpi", "dashboard", "strategy", "creative", "a/b", "testing",
    ]),
    ("sales manager", &[
        "quota", "pipeline", "outbound", "inbound", "account", "client", "crm", "salesforce",
        "hubspot", "negotiation", "contract", "forecast", "revenue", "growth", "b2b", "saas",
        "pipeline", "quota", "closing", "prospecting", "onboarding", "customer", "success",
        "relationship", "territory", "partnership", "channel", "presentation", "communication",
    ]),
    ("nurse", &[
        "clinical", "patient", "care", "nursing", "emr", "hipaa", "medication", "vital",
        "assessment", "diagnosis", "treatment", "triage", "documentation", "compliance",
        "bilingual", "certification", "bls", "acls", "cpr", "protocol", "safety", "charting",
    ]),
    ("teacher", &[
        "curriculum", "lesson", "instruction", "assessment", "student", "classroom", "teaching",
        "differentiated", "grading", "rubric", "behavior", "iep", "differentiation", "literacy",
        "numeracy", "professional", "development", "parent", "communication", "technology",
    ]),
    ("accountant", &[
        "accounting", "reconciliation", "gaap", "ifrs", "tax", "ledger", "invoice", "billing",
        "budget", "forecast", "audit", "compliance", "month", "close", "financial", "reporting",
        "excel", "sap", "quickbooks", "netsuite", "variance", "p&l", "balance", "sheet",
    ]),
    ("designer", &[
        "figma", "sketch", "adobe", "photoshop", "illustrator", "indesign", "typography",
        "layout", "responsive", "accessibility", "interaction", "wireframe", "prototype",
        "design", "system", "brand", "identity", "user", "research", "usability", "portfolio",
    ]),
    ("project manager", &[
        "pmp", "agile", "scrum", "kanban", "jira", "roadmap", "stakeholder", "scope", "risk",
        "budget", "schedule", "milestone", "deliverable", "cross-functional", "requirement",
        "budget", "forecast", "vendor", "status", "reporting", "leadership", "communication",
    ]),
];

/// Detect the target role from the resume + job description text.
fn detect_role(resume: &str, job: &str) -> Option<&'static str> {
    let hay = format!("{} {}", resume.to_lowercase(), job.to_lowercase());
    // Job title in the posting wins; fall back to resume wording.
    let mut best: Option<(&'static str, usize)> = None;
    for (role, _) in ROLE_BANKS {
        // match on the role name itself or its common aliases
        let aliases: Vec<&str> = match *role {
            "software engineer" => vec!["software engineer", "software developer", "backend engineer", "frontend engineer", "full stack", "fullstack engineer", "swe "],
            "data scientist" => vec!["data scientist", "data scientist", "machine learning engineer", "ml engineer", "data engineer", "analytics engineer"],
            "product manager" => vec!["product manager", "product owner", "program manager", "technical product"],
            "marketing manager" => vec!["marketing manager", "marketing lead", "growth manager", "brand manager", "content marketing"],
            "sales manager" => vec!["sales manager", "account executive", "sales lead", "business development", "account manager"],
            "nurse" => vec!["nurse", "rn ", "registered nurse", "nursing", "clinical"],
            "teacher" => vec!["teacher", "instructor", "educator", "professor", "teaching"],
            "accountant" => vec!["accountant", "accounting manager", "controller", "finance manager"],
            "designer" => vec!["designer", "ux designer", "ui designer", "product designer", "visual designer"],
            "project manager" => vec!["project manager", "program manager", "delivery manager", "scrum master"],
            _ => vec![*role],
        };
        for a in aliases {
            if let Some(idx) = hay.find(a) {
                // earlier mention (job title usually near the top) ranks higher
                let score = 10_000 - idx.min(9_999);
                if best.map(|(_, s)| score > s).unwrap_or(true) {
                    best = Some((*role, score));
                }
            }
        }
    }
    best.map(|(r, _)| r)
}

/// Weight a job keyword: role-bank terms 3x, general skill vocab 2x, prose 1x.
fn keyword_weight(token: &str, role: Option<&'static str>) -> u32 {
    if let Some(r) = role {
        if let Some((_, bank)) = ROLE_BANKS.iter().find(|(name, _)| *name == r) {
            if bank.contains(&token) {
                return 3;
            }
        }
    }
    if SKILL_VOCAB.contains(&token) {
        return 2;
    }
    1
}

fn keyword_target(resume: &str, job: &str) -> JobTarget {
    let resume_tokens: std::collections::HashSet<String> = tokenize(resume).into_iter().collect();
    let job_tokens = tokenize(job);
    let role = detect_role(resume, job);

    // Unique job keywords with their weights.
    let mut seen = std::collections::HashSet::new();
    let mut weighted: Vec<(String, u32)> = Vec::new();
    for t in job_tokens {
        if seen.insert(t.clone()) {
            let w = keyword_weight(&t, role);
            weighted.push((t, w));
        }
    }

    // Relevancy over ALL unique keywords with true match counts (no display cap),
    // weighted so skill/role terms dominate the number.
    let mut matched_w = 0u32;
    let mut total_w = 0u32;
    let mut matched_all: Vec<(String, u32)> = Vec::new();
    let mut missing_all: Vec<(String, u32)> = Vec::new();
    for (t, w) in &weighted {
        total_w += *w;
        if resume_tokens.contains(t) {
            matched_w += *w;
            matched_all.push((t.clone(), *w));
        } else {
            missing_all.push((t.clone(), *w));
        }
    }

    // Display lists: biggest-weight gaps first (what to add), capped for readability.
    missing_all.sort_by(|a, b| b.1.cmp(&a.1));
    matched_all.sort_by(|a, b| b.1.cmp(&a.1));
    let missing: Vec<String> = missing_all.into_iter().map(|(t, _)| t).take(10).collect();
    let matched: Vec<String> = matched_all.into_iter().map(|(t, _)| t).take(12).collect();

    let relevancy = if total_w == 0 {
        0u32
    } else {
        ((matched_w as f64 / total_w as f64) * 100.0).round() as u32
    };

    JobTarget { applied: true, relevancy, matched, missing }
}
