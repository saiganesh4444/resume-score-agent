//! Deterministic resume scoring engine.
//!
//! Five groups, matching the public ATS/resume-scoring guidance:
//!
//! | Group                     | Weight | Source of the weight |
//! |---------------------------|--------|----------------------|
//! | Impact                    | 30     | Resume Worded / career offices |
//! | Job match                 | 25     | ATS scoring guides (must-have skills = biggest slice) |
//! | ATS readability           | 20     | ATS software constraints |
//! | Brevity and style         | 15     | one-page norms, bullet length |
//! | Competency and progression| 10     | Resume Worded competency reporting |
//!
//! Without a job description the 25 job-match points are redistributed across
//! the other groups proportionally (40 / 27 / 20 / 13).
//!
//! Every check is its own function returning graded points (partial credit)
//! plus one issue message, so the "what to fix" list can be sorted by the
//! points each fix is actually worth. The same resume always scores the same.

use once_cell::sync::Lazy;
use regex::Regex;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

// ---------------------------------------------------------------- models

#[derive(Serialize, Clone)]
pub struct Check {
    pub id: &'static str,
    pub label: String,
    pub detail: String,
    pub earned: f64,
    pub max: u32,
    /// This check's score on the 0–10 scale, with partial credit.
    pub score: f64,
    /// Importance of the check. The overall score is the weighted mean of the
    /// checks, so this is the only thing that decides how much a check counts.
    pub weight: u32,
    pub passed: bool,
}

#[derive(Serialize)]
pub struct Category {
    pub key: &'static str,
    pub label: &'static str,
    /// Display weight of the group. The score itself is a weighted mean of the
    /// individual checks, not of these group weights.
    pub weight: u32,
    /// Group score on the same 0–10 scale as each check.
    pub score: f64,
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
    pub mode: String, // "regular" | "job"
    pub checks_total: usize,
    pub checks_passed: usize,
    pub strong_lines: usize,
    pub fix_lines: usize,
    pub word_count: usize,
    pub bullet_count: usize,
    pub level: String,
    pub words_range: String,
    pub years_experience: usize,
    pub job_description_applied: bool,
}

#[derive(Serialize)]
pub struct JobTarget {
    pub applied: bool,
    pub relevancy: u32,
    pub matched: Vec<String>,
    pub missing: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_match: Option<String>,
}

#[derive(Serialize)]
pub struct ScoreResponse {
    pub score: u32,
    pub grade: String,
    pub summary: Summary,
    pub categories: Vec<Category>,
    pub lines: Vec<LineItem>,
    pub job_target: Option<JobTarget>,
    /// Parse warnings, for example "upload a DOCX for a more accurate score".
    pub warnings: Vec<String>,
    /// Mean AI impact score (0–10) when the AI judge ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai_impact: Option<f64>,
    pub agent_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_note: Option<String>,
}

/// What the upload parser could see about the original file. Used by the
/// ATS checks that depend on layout/format rather than plain text.
#[derive(Clone, Copy)]
pub struct DocMeta {
    pub format: &'static str, // "pdf" | "docx" | "txt"
    pub has_tables: bool,
    pub has_images: bool,
    /// DOCX text boxes: their text can be skipped or reordered by an ATS.
    pub has_text_boxes: bool,
    /// DOCX only: contact details found in word/header*.xml or word/footer*.xml.
    pub header_footer_contact: bool,
}

impl Default for DocMeta {
    fn default() -> Self {
        DocMeta {
            format: "txt",
            has_tables: false,
            has_images: false,
            has_text_boxes: false,
            header_footer_contact: false,
        }
    }
}

// ---------------------------------------------------------------- regexes

static EMAIL_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\w.+-]+@[\w-]+\.[\w.-]+").unwrap());
static PHONE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\+?\d[\d\s().-]{7,}\d").unwrap());
#[allow(dead_code)]
static LINKEDIN_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)linkedin\.com/in/[\w-]+").unwrap());
static YEAR_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b(19|20)\d{2}\b").unwrap());
static DATE_RANGE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s*(19|20)?\d{2}\s*[–—-]\s*((jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s*(19|20)?\d{2}|present|now)").unwrap()
});
static METRIC_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\d|(?i)\b(million|billion|thousand|k\b|hours?|days?|weeks?|months?|years?|%|\$)").unwrap()
});
static MONEY_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\$\s?\d|\d\s?(k|m|bn|million|billion)\b").unwrap());
static FIRST_PERSON_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\b(i|my|me|we|our|us)\b").unwrap());
#[allow(dead_code)]
static UNNECESSARY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?im)^\s*(references(\s+available(\s+upon\s+request)?)?|objective|hobbies|interests|personal\s+statement)\s*:?\s*$").unwrap()
});
#[allow(dead_code)]
static BULLET_MARKER_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\s*[•·▪●‣*\-–—]\s+").unwrap());
static YEARS_REQ_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)(\d{1,2})\s*\+?\s*(?:-|to|–)?\s*(\d{1,2})?\s*years?").unwrap());

// Resume Worded-style consistency checks.
static NUMERIC_DATE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b\d{1,2}/\d{2,4}\b").unwrap());
static MONTH_YEAR_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s+\d{4}\b").unwrap()
});
static YEAR_RANGE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(19|20)\d{2}\s*[–—-]\s*((19|20)\d{2}|present|now|current)\b").unwrap()
});
static PASSIVE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:was|were|been|being|is|are|am|be)\s+(?:\w+ed|\w+en|built|made|done|given|taken|written|shown|held|sent|found|kept|left|set)\b").unwrap()
});
static SPECIAL_CHAR_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"[\u{1F000}-\u{1FAFF}\u{2600}-\u{27BF}\u{2B00}-\u{2BFF}\u{FE0F}\u{200B}-\u{200D}\u{2060}]").unwrap()
});
static PERSONAL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(date of birth|dob|marital status|married|divorced|nationality|citizenship|religion|ethnicity)\b|\b(gender|race|sex)\s*[:：]").unwrap()
});
static AGE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\bage\s*[:：]?\s*\d{1,2}\b").unwrap());
static STREET_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b\d{1,5}\s+[A-Za-z0-9.\s]{3,40}\b(street|st\.?|avenue|ave\.?|road|rd\.?|boulevard|blvd\.?|lane|ln\.?|drive|dr\.?|court|ct\.?)\b").unwrap()
});

// ---------------------------------------------------------------- vocab

const STRONG_VERBS: &[&str] = &[
    "led", "managed", "built", "designed", "launched", "created", "increased", "reduced",
    "improved", "delivered", "developed", "implemented", "drove", "achieved", "generated",
    "optimized", "negotiated", "scaled", "streamlined", "coordinated", "established",
    "spearheaded", "engineered", "analyzed", "authored", "owned", "executed", "mentored",
    "standardized", "consolidated", "accelerated", "expanded", "secured", "saved", "cut",
    "grew", "won", "shipped", "migrated", "automated", "restructured", "recruited", "trained",
    "resolved", "identified", "produced", "maintained", "integrated", "validated", "audited",
    "directed", "headed", "drove", "supported", "partnered", "collaborated", "shaped",
];

/// Irregular past-tense verbs that don't end in "ed".
const PAST_IRREGULAR: &[&str] = &[
    "led", "built", "drove", "grew", "won", "cut", "made", "ran", "wrote", "spoke", "took",
    "gave", "found", "brought", "taught", "sold", "bought", "held", "set", "began", "broke",
    "chose", "spent", "sent", "kept", "met", "paid", "read", "saw", "thought", "understood",
];

/// Present-tense forms allowed for the current role.
const PRESENT_VERBS: &[&str] = &[
    "lead", "manage", "build", "design", "launch", "create", "increase", "reduce", "improve",
    "deliver", "develop", "implement", "drive", "achieve", "generate", "optimize", "negotiate",
    "scale", "streamline", "coordinate", "establish", "spearhead", "engineer", "analyze",
    "author", "own", "execute", "mentor", "standardize", "consolidate", "accelerate", "expand",
    "secure", "save", "cut", "grow", "win", "ship", "migrate", "automate", "restructure",
    "recruit", "train", "resolve", "identify", "produce", "maintain", "integrate", "validate",
    "audit", "direct", "head", "support", "partner", "collaborate", "shape", "oversee", "run",
];

const WEAK_PHRASES: &[&str] = &[
    "responsible for", "helped", "worked on", "assisted", "assisting", "various", "duties",
    "duties included", "etc.", "and so on", "in charge of", "participated", "involved in",
    "familiar with", "took care of", "handled", "worked with", "help with", "tasked with",
    "responsible", "assisted with",
];

/// Filler that Resume Worded-style screeners discount.
const BUZZWORDS: &[&str] = &[
    "team player", "hard worker", "hard-working", "hardworking", "results-driven",
    "results oriented", "results-oriented", "think outside the box", "synergy",
    "excellent communication", "excellent communicator", "detail-oriented", "detail oriented",
    "self-motivated", "self-starter", "go-getter", "cutting-edge", "world-class", "first-class",
    "proven track record", "thought leader", "passionate", "dynamic", "innovative",
    "strategic thinker", "creative thinker", "seasoned", "guru", "ninja", "rockstar",
    "hit the ground running", "value-add", "best of breed", "evangelist", "loyal", "dedicated",
];

const VAGUE_WORDS: &[&str] = &["multiple", "several", "many", "some", "stuff", "things", "etc"];

/// Leadership / teamwork / analytical competency signals.
const LEADERSHIP_SIGNALS: &[&str] = &[
    "led", "managed", "mentored", "directed", "owned", "spearheaded", "headed", "supervised",
    "coached", "hired", "onboarded", "built a team", "grew the team", "led a team",
];
const TEAMWORK_SIGNALS: &[&str] = &[
    "cross-functional", "collaborated", "partnered", "team", "stakeholder", "coordinated",
    "worked closely", "alongside", "jointly",
];
const ANALYTICAL_SIGNALS: &[&str] = &[
    "analyzed", "analysis", "data", "metric", "dashboard", "sql", "modeled", "insights",
    "reporting", "kpi", "quantified", "forecast", "experiment", "a/b",
];
const COMMUNICATION_SIGNALS: &[&str] = &[
    "communicated", "communication", "presented", "presentation", "documented", "documentation",
    "wrote", "written", "published", "briefed", "facilitated", "trained", "reported",
    "stakeholder", "cross-functional", "liaised", "translated", "storytelling",
];
const INITIATIVE_SIGNALS: &[&str] = &[
    "initiated", "proposed", "founded", "established", "launched", "spearheaded", "independently",
    "proactively", "drove", "owned", "created", "introduced", "pioneered", "self-started",
    "led", "built", "managed", "grew", "shipped", "delivered", "improved", "reduced", "designed",
];

/// Passive constructions that are achievements or stative and should not be
/// penalized ("was promoted", "is based in").
const PASSIVE_ALLOW: &[&str] = &[
    "was promoted", "were promoted", "was recognized", "was recognised", "was awarded",
    "was selected", "was hired", "was appointed", "was named", "is based", "was based",
    "are based", "is located", "was located", "is committed", "is dedicated", "is focused",
    "is experienced", "is skilled", "is responsible", "is eligible", "is required",
];

/// Words that repeat legitimately on a resume and should not count as
/// careless repetition.
const REPEAT_STOP: &[&str] = &[
    "experience", "management", "manager", "team", "teams", "business", "company", "client",
    "clients", "project", "projects", "product", "products", "work", "working", "role",
    "year", "years", "month", "months", "week", "weeks", "day", "days", "using", "across",
    "including", "within", "responsible", "results", "skills", "education", "professional",
    "development", "support", "services", "solutions", "strong", "excellent", "successful",
    "delivered", "deliver", "helped", "help", "various", "multiple", "several",
];

/// US/UK spelling pairs: mixing both styles looks careless to a recruiter.
const SPELLING_PAIRS: &[(&str, &str)] = &[
    ("organize", "organise"), ("optimize", "optimise"), ("analyze", "analyse"),
    ("behavior", "behaviour"), ("center", "centre"), ("color", "colour"),
    ("favor", "favour"), ("license", "licence"), ("defense", "defence"),
    ("fulfill", "fulfil"), ("modeling", "modelling"), ("canceled", "cancelled"),
    ("traveling", "travelling"), ("program", "programme"),
];

/// Common resume misspellings — a compact dictionary check without a 10 MB word list.
const MISSPELLINGS: &[(&str, &str)] = &[
    ("managment", "management"), ("recieve", "receive"), ("seperate", "separate"),
    ("occured", "occurred"), ("acheive", "achieve"), ("acheived", "achieved"),
    ("responsable", "responsible"), ("enviroment", "environment"), ("buisness", "business"),
    ("proffesional", "professional"), ("excellant", "excellent"), ("strenght", "strength"),
    ("developement", "development"), ("impliment", "implement"), ("implimented", "implemented"),
    ("experiance", "experience"), ("sucessful", "successful"), ("successfull", "successful"),
    ("occurence", "occurrence"), ("commited", "committed"), ("begining", "beginning"),
    ("calender", "calendar"), ("collegue", "colleague"), ("definately", "definitely"),
    ("independant", "independent"), ("knowlege", "knowledge"), ("liason", "liaison"),
    ("maintainance", "maintenance"), ("neccessary", "necessary"), ("occassion", "occasion"),
    ("persue", "pursue"), ("priviledge", "privilege"), ("recomend", "recommend"),
    ("refered", "referred"), ("relevent", "relevant"), ("resourses", "resources"),
    ("responsibilites", "responsibilities"), ("supervisior", "supervisor"),
    ("tommorow", "tomorrow"), ("truely", "truly"), ("untill", "until"), ("wierd", "weird"),
];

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
        earned: (r * max as f64 * 10.0).round() / 10.0,
        max,
        score: (r * 10.0 * 10.0).round() / 10.0,
        weight: 0,
        passed: r >= 0.999,
    }
}

fn binary(id: &'static str, label: &str, detail: String, passed: bool, max: u32) -> Check {
    graded(id, label, detail, if passed { 1.0 } else { 0.0 }, max)
}

/// Importance of each check, on one table so it is easy to tune and test.
/// Resume Worded weights checks by importance rather than averaging them.
const CHECK_WEIGHTS: &[(&str, u32)] = &[
    // Impact — the checks a recruiter reads first.
    ("quantified", 6),
    ("recent-metrics", 6),
    ("action-how", 6),
    ("verb-start", 5),
    ("weak-phrases", 4),
    ("verb-repetition", 2),
    ("repeated-words", 2),
    // Brevity and style.
    ("length", 5),
    ("bullet-length", 3),
    ("bullets-per-role", 3),
    ("total-bullets", 2),
    ("summary", 2),
    ("pronouns", 2),
    ("buzzwords", 3),
    ("filler", 2),
    ("spelling", 3),
    ("spelling-style", 2),
    ("tense", 3),
    ("passive-voice", 2),
    ("punctuation", 1),
    // ATS readability. Format checks are cheap to pass, so they count less than
    // contact and headings; otherwise a clean DOCX would get free points.
    ("contact", 5),
    ("headings", 5),
    ("layout", 4),
    ("hidden-text", 2),
    ("file-format", 2),
    ("section-order", 3),
    ("date-formats", 2),
    ("personal-details", 1),
    ("special-chars", 1),
    ("header-footer", 1),
    // Competency and progression. Keyword presence is a weak signal, so it
    // counts less than a real growing timeline.
    ("leadership", 2),
    ("teamwork", 1),
    ("analytical", 2),
    ("communication", 1),
    ("initiative", 2),
    ("progression", 6),
    ("gaps", 2),
    // Job match — required skills dominate.
    ("must-have-skills", 5),
    ("exact-wording", 3),
    ("title-match", 4),
    ("degree-years", 3),
    ("related-terms", 2),
    ("skills-in-experience", 3),
    ("required-focus", 4),
    // AI judge — counts more than any single rule check.
    ("ai-impact", 12),
    ("ai-job-match", 12),
];

fn check_weight(id: &str) -> u32 {
    CHECK_WEIGHTS
        .iter()
        .find(|(key, _)| *key == id)
        .map(|(_, w)| *w)
        .unwrap_or(2)
}

/// Weighted mean of a group's checks, on the 0–10 scale.
fn category_score(checks: &[Check]) -> f64 {
    let total_w: f64 = checks.iter().map(|c| c.weight as f64).sum();
    if total_w == 0.0 {
        return 0.0;
    }
    let mut sum = 0.0;
    for c in checks {
        let max = c.max as f64;
        let s10 = if max == 0.0 { 0.0 } else { (c.earned / max * 10.0).clamp(0.0, 10.0) };
        sum += s10 * c.weight as f64;
    }
    (sum / total_w * 10.0).round() / 10.0
}

/// Overall score 0–100: the weighted mean of every check, ×10.
fn overall_score(categories: &[Category]) -> f64 {
    let mut weight = 0.0;
    let mut sum = 0.0;
    for c in categories {
        for k in &c.checks {
            let max = k.max as f64;
            let s10 = if max == 0.0 { 0.0 } else { (k.earned / max).clamp(0.0, 1.0) * 10.0 };
            sum += s10 * k.weight as f64;
            weight += k.weight as f64;
        }
    }
    if weight == 0.0 {
        0.0
    } else {
        sum / weight * 10.0
    }
}

fn category(key: &'static str, label: &'static str, weight: u32, mut checks: Vec<Check>) -> Category {
    for c in checks.iter_mut() {
        c.weight = check_weight(c.id);
    }
    let score = category_score(&checks);
    Category { key, label, weight, score, checks }
}

/// Grade bands. "Ideal" is a high bar: a resume with a weak core check or an
/// early-career timeline is capped below it (see `apply_cap`).
fn grade_label(score: u32) -> &'static str {
    match score {
        95..=100 => "Ideal",
        88..=94 => "Strong",
        80..=87 => "Good",
        65..=79 => "Good start",
        40..=64 => "Needs work",
        _ => "Rebuild needed",
    }
}

/// A high grade needs good evidence, not only clean formatting. When one of
/// these checks is weak, the total is capped: a resume with a duty-only career
/// history must not read as interview-ready because the file parses well.
const CRITICAL_CHECKS: &[&str] = &[
    "quantified",
    "recent-metrics",
    "action-how",
    "progression",
    "length",
    "contact",
    "headings",
];

const CAP_NOTE: &str = "Score cap: ";

/// Cut the score to the band its evidence supports, and say why.
fn apply_cap(resp: &mut ScoreResponse) {
    let level = resp.summary.level.clone();
    let years = resp.summary.years_experience;
    let mut cap = 100u32;
    let mut reason: Option<String> = None;

    // An early-career resume with under two years of work cannot be
    // "interview-ready": it has too little evidence for that claim.
    if level == "junior" && years < 2 {
        cap = 89;
        reason = Some(
            "early career (under two years of work) — the score stops at 89 until the \
             resume shows a longer, growing timeline"
                .to_string(),
        );
    }

    for category in &resp.categories {
        for check in &category.checks {
            if !CRITICAL_CHECKS.contains(&check.id) {
                continue;
            }
            let s10 = if check.max == 0 {
                0.0
            } else {
                check.earned / check.max as f64 * 10.0
            };
            let (limit, why) = if s10 < 5.0 {
                (
                    79,
                    format!(
                        "{} is {:.1}/10 — fix it before the score can pass 79",
                        check.label, s10
                    ),
                )
            } else if s10 < 7.0 {
                (
                    89,
                    format!("{} is {:.1}/10 — it keeps the score under 90", check.label, s10),
                )
            } else {
                continue;
            };
            if limit < cap {
                cap = limit;
                reason = Some(why);
            }
        }
    }

    if resp.score > cap {
        resp.score = cap;
        resp.grade = grade_label(cap).to_string();
    }
    resp.warnings.retain(|w| !w.starts_with(CAP_NOTE));
    if let Some(why) = reason {
        resp.warnings.push(format!("{CAP_NOTE}{why}."));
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
        if lo == 0.0 { 1.0 } else { clamp01(v / lo) }
    } else {
        clamp01(1.0 - (v - hi) / (hi.max(1.0) * 0.5))
    }
}

fn first_word(s: &str) -> String {
    s.split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(|c: char| !c.is_alphabetic())
        .to_lowercase()
}

pub(crate) fn is_power_verb(word: &str) -> bool {
    STRONG_VERBS.contains(&word)
}

fn is_past(word: &str) -> bool {
    PAST_IRREGULAR.contains(&word) || (word.ends_with("ed") && word.len() > 3)
}

fn is_present(word: &str) -> bool {
    PRESENT_VERBS.contains(&word) || (word.ends_with('s') && !word.ends_with("ss") && word.len() > 3)
}

fn first_hit(hay: &str, needles: &[&str]) -> Option<String> {
    needles.iter().find(|n| hay.contains(**n)).map(|n| n.to_string())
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
            // "Experience & Internships" still counts as the Experience heading.
            if t.starts_with(c) && t.len() - c.len() <= 18 {
                best = best.max(1.0);
            }
        }
    }
    best
}

#[allow(dead_code)]
fn extract_bullets(lines: &[String]) -> Vec<String> {
    let marked: Vec<String> = lines
        .iter()
        .filter(|l| BULLET_MARKER_RE.is_match(l))
        .map(|l| BULLET_MARKER_RE.replace(l, "").trim().to_string())
        .filter(|l| l.chars().count() >= 25)
        .collect();

    if marked.len() >= 3 {
        return marked;
    }

    let header_re: Regex = Regex::new(r"(?i)^(experience|work experience|professional experience|employment history|education|skills|summary|profile|objective|projects|certifications|contact|name|references)\s*:?$").unwrap();
    lines
        .iter()
        .map(|l| l.trim().to_string())
        .filter(|l| {
            let chars = l.chars().count();
            chars >= 45
                && !header_re.is_match(l)
                && !is_role_header(l)
                && !is_education_line(l)
                && !LINKEDIN_RE.is_match(l)
                && !EMAIL_RE.is_match(l)
                && !UNNECESSARY_RE.is_match(l)
        })
        .collect()
}

/// A role header is a line with a date range (month-year, numeric or year-only)
/// or a pipe-separated title/company/date line.
fn is_role_header(line: &str) -> bool {
    DATE_RANGE_RE.is_match(line)
        || YEAR_RANGE_RE.is_match(line)
        || (line.contains('|') && YEAR_RE.is_match(line))
        || (NUMERIC_DATE_RE.is_match(line)
            && (line.contains('-') || line.contains('–') || line.contains('—')))
}

/// Education lines can carry a date range too; they are not employment roles.
fn is_education_line(line: &str) -> bool {
    let l = line.to_lowercase();
    l.contains("education")
        || l.contains("bachelor")
        || l.contains("master")
        || l.contains("university")
        || l.contains("college")
        || l.contains("degree")
        || l.contains("b.s")
        || l.contains("b.a")
        || l.contains("m.s")
        || l.contains("mba")
        || l.contains("ph.d")
        || l.contains("phd")
        || l.contains("gpa")
        || l.contains("graduated")
        || l.contains("school")
}

/// Group bullets under their role (a role starts at a date-range line).
#[allow(dead_code)]
fn role_bullet_groups(lines: &[String]) -> Vec<Vec<String>> {
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut current: Option<Vec<String>> = None;

    for l in lines {
        let role_header = is_role_header(l) && !is_education_line(l);
        if role_header {
            if let Some(g) = current.take() {
                if !g.is_empty() {
                    groups.push(g);
                }
            }
            current = Some(Vec::new());
        } else if BULLET_MARKER_RE.is_match(l) {
            let b = BULLET_MARKER_RE.replace(l, "").trim().to_string();
            if b.chars().count() >= 25 {
                current.get_or_insert_with(Vec::new).push(b);
            }
        }
    }
    if let Some(g) = current {
        if !g.is_empty() {
            groups.push(g);
        }
    }
    groups
}

struct Level {
    label: &'static str,
    min_words: usize,
    max_words: usize,
}

/// Seniority-aware length range: one page by default, more room with years of
/// experience or an advanced degree.
fn detect_level(text: &str) -> Level {
    let lower = text.to_lowercase();
    let years = years_experience(text);

    let advanced = lower.contains("master") || lower.contains("m.s") || lower.contains("mba")
        || lower.contains("ph.d") || lower.contains("phd") || lower.contains("doctorate");

    if years <= 2 {
        Level { label: "junior", min_words: 300, max_words: 550 }
    } else if years <= 7 {
        Level { label: "mid-level", min_words: 400, max_words: 700 }
    } else {
        Level { label: "senior", min_words: 450, max_words: 800 }
    }
    // Advanced degree allows a second page worth of room.
    // (kept explicit so the rule is visible in one place)
    .with_advanced(advanced)
}

impl Level {
    fn with_advanced(mut self, advanced: bool) -> Level {
        if advanced {
            self.max_words += 150;
        }
        self
    }
}

/// The current year, taken from the system clock so the seniority level and
/// the gap check do not age out when the calendar moves on.
fn current_year() -> i32 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    (1970 + (secs / 31_556_952) as i32).clamp(2000, 2100)
}

/// Years of work experience, measured from dated roles only.
///
/// Counting every year in the file made a 2026 graduation year look like a
/// decade of work, which then changed the expected resume length and the
/// "3+ years" section order rule.
fn years_experience(text: &str) -> usize {
    let now = current_year();
    let mut min: Option<i32> = None;
    let mut max: Option<i32> = None;
    let mut any_present = false;

    for line in text.lines() {
        if is_education_line(line) || !is_role_header(line) {
            continue;
        }
        let lower = line.to_lowercase();
        if lower.contains("present") || lower.contains("current") {
            any_present = true;
        }
        for m in YEAR_RE.find_iter(line) {
            if let Ok(y) = m.as_str().parse::<i32>() {
                if (1980..=now).contains(&y) {
                    min = Some(min.map_or(y, |v: i32| v.min(y)));
                    max = Some(max.map_or(y, |v: i32| v.max(y)));
                }
            }
        }
    }

    // No dated roles at all: fall back to the body, still skipping education.
    if min.is_none() {
        for line in text.lines() {
            if is_education_line(line) {
                continue;
            }
            for m in YEAR_RE.find_iter(line) {
                if let Ok(y) = m.as_str().parse::<i32>() {
                    if (1980..=now).contains(&y) {
                        min = Some(min.map_or(y, |v: i32| v.min(y)));
                        max = Some(max.map_or(y, |v: i32| v.max(y)));
                    }
                }
            }
        }
    }

    let top = if any_present { now } else { max.unwrap_or(now) };
    match min {
        Some(lo) => (top - lo).clamp(0, 45) as usize,
        None => 0,
    }
}

fn detect_degree(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("bachelor") || lower.contains("b.s") || lower.contains("b.a")
        || lower.contains("master") || lower.contains("m.s") || lower.contains("mba")
        || lower.contains("ph.d") || lower.contains("phd") || lower.contains("associate")
}

// ================================================================ IMPACT

/// Quantified results: bullets with no number, percentage or dollar figure.
fn check_quantified(bullets: &[String]) -> Check {
    let n = bullets.len();
    if n == 0 {
        return graded("quantified", "Quantified results", "no bullets found".into(), 0.0, 12);
    }
    let with_metric = bullets.iter().filter(|b| METRIC_RE.is_match(&b.to_lowercase())).count();
    let pct = with_metric as f64 * 100.0 / n as f64;
    graded(
        "quantified",
        "Quantified results",
        format!("{pct:.0}% of bullets quantify a result ({with_metric}/{n}) — aim for 50%+"),
        pct / 50.0,
        12,
    )
}

/// Strong action verb first, past tense except for the current role.
fn check_strong_verb(bullets: &[String]) -> Check {
    let n = bullets.len();
    if n == 0 {
        return graded("verb-start", "Strong action verb first", "no bullets found".into(), 0.0, 9);
    }
    let strong = bullets.iter().filter(|b| is_power_verb(&first_word(b))).count();
    let pct = strong as f64 * 100.0 / n as f64;
    graded(
        "verb-start",
        "Strong action verb first",
        format!("{pct:.0}% start with a power verb ({strong}/{n}) — past tense, present for the current role"),
        pct / 70.0,
        9,
    )
}

/// Weak duty phrases: "responsible for", "worked on", "helped", "duties included".
fn check_weak_phrases(bullets: &[String]) -> Check {
    let hits: Vec<(usize, String)> = bullets
        .iter()
        .enumerate()
        .filter_map(|(i, b)| first_hit(&b.to_lowercase(), WEAK_PHRASES).map(|p| (i, p)))
        .collect();
    let ratio = 1.0 - hits.len() as f64 / bullets.len().max(1) as f64 * 0.8;
    let detail = match hits.first() {
        None => "no duty-style phrasing — achievements, not responsibilities".to_string(),
        Some((_, p)) => format!(
            "{} bullet(s) use duty phrasing like '{p}' — show the accomplishment instead",
            hits.len()
        ),
    };
    graded("weak-phrases", "Weak phrases", detail, ratio, 9)
}

/// Action + how + result structure ("action verb + what you did + how + result").
fn check_action_how_result(bullets: &[String]) -> Check {
    let n = bullets.len();
    if n == 0 {
        return graded("action-how", "Action + how + result", "no bullets found".into(), 0.0, 6);
    }
    let structured = bullets
        .iter()
        .filter(|b| {
            let lower = b.to_lowercase();
            let verb = is_power_verb(&first_word(b));
            let how = lower.contains(" by ") || lower.contains(" through ") || lower.contains(" via ")
                || lower.contains(" using ") || lower.contains(" with ");
            let result = METRIC_RE.is_match(&lower) || MONEY_RE.is_match(&lower);
            verb && how && result
        })
        .count();
    let ratio = structured as f64 / n as f64 / 0.4;
    graded(
        "action-how",
        "Action + how + result",
        format!("{structured}/{n} bullets follow action + how + result — e.g. 'Cut churn 12% by rebuilding onboarding'"),
        ratio,
        6,
    )
}

/// Verb repetition: penalize the same opening verb used 3+ times.
fn check_verb_repetition(bullets: &[String]) -> Check {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for b in bullets {
        let v = first_word(b);
        if v.len() > 2 {
            *counts.entry(v).or_insert(0) += 1;
        }
    }
    let repeated: Vec<(String, usize)> = counts
        .iter()
        .filter(|(_, c)| **c >= 3)
        .map(|(v, c)| (v.clone(), *c))
        .collect();
    let extra: usize = repeated.iter().map(|(_, c)| c - 2).sum();
    let detail = if repeated.is_empty() {
        "no opening verb repeated 3+ times".to_string()
    } else {
        repeated
            .iter()
            .map(|(v, c)| format!("'{v}' ×{c}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    graded("verb-repetition", "Verb repetition", detail, 1.0 - extra as f64 * 0.2, 4)
}

/// Metric coverage in the most recent role — the first bullets a recruiter reads.
fn check_recent_metrics(roles: &[Vec<String>], bullets: &[String]) -> Check {
    let recent: Vec<&String> = if let Some(first) = roles.first() {
        first.iter().collect()
    } else {
        bullets.iter().take(3).collect()
    };
    if recent.is_empty() {
        return graded(
            "recent-metrics",
            "Metrics in recent role",
            "no bullets found".into(),
            0.0,
            6,
        );
    }
    let with_metric = recent
        .iter()
        .filter(|b| METRIC_RE.is_match(&b.to_lowercase()))
        .count();
    let pct = with_metric as f64 * 100.0 / recent.len() as f64;
    graded(
        "recent-metrics",
        "Metrics in recent role",
        format!(
            "{with_metric}/{} bullets in the most recent role quantify a result ({pct:.0}%)",
            recent.len()
        ),
        pct / 60.0,
        6,
    )
}

/// Repeated content words (Resume Worded's "repeated wording" check).
fn check_repeated_words(bullets: &[String]) -> Check {
    if bullets.is_empty() {
        return graded(
            "repeated-words",
            "Repeated wording",
            "no bullets found".into(),
            0.0,
            4,
        );
    }
    let mut counts: HashMap<String, usize> = HashMap::new();
    for b in bullets {
        for w in b.to_lowercase().split(|c: char| !c.is_alphanumeric()) {
            if w.len() >= 4
                && !STOPWORDS.contains(&w)
                && !SKILL_VOCAB.contains(&w)
                && !REPEAT_STOP.contains(&w)
            {
                *counts.entry(w.to_string()).or_insert(0) += 1;
            }
        }
    }
    let (word, count) = counts
        .into_iter()
        .max_by_key(|(_, c)| *c)
        .unwrap_or_default();
    let ratio = if count <= 4 {
        1.0
    } else {
        1.0 - (count - 4) as f64 * 0.2
    };
    let detail = if count <= 4 {
        "no content word repeated excessively".to_string()
    } else {
        format!("'{word}' appears {count} times — vary the wording")
    };
    graded("repeated-words", "Repeated wording", detail, ratio, 4)
}

// ==================================================== COMPETENCY & PROGRESSION

fn check_competency(id_label: (&'static str, &str), signals: &[&str], hay: &str, max: u32, target: usize) -> Check {
    let hits = signals.iter().filter(|s| hay.contains(**s)).count();
    let detail = if hits == 0 {
        format!("no {} signal yet — add evidence of it", id_label.1.to_lowercase())
    } else {
        format!("{hits} {} signal(s) found", id_label.1.to_lowercase())
    };
    graded(id_label.0, id_label.1, detail, hits as f64 / target as f64, max)
}

fn check_leadership(body: &str) -> Check {
    check_competency(("leadership", "Leadership evidence"), LEADERSHIP_SIGNALS, body, 4, 3)
}

fn check_teamwork(body: &str) -> Check {
    check_competency(("teamwork", "Teamwork evidence"), TEAMWORK_SIGNALS, body, 3, 2)
}

fn check_analytical(body: &str) -> Check {
    check_competency(("analytical", "Analytical evidence"), ANALYTICAL_SIGNALS, body, 3, 3)
}

fn check_communication(body: &str) -> Check {
    check_competency(
        ("communication", "Communication evidence"),
        COMMUNICATION_SIGNALS,
        body,
        3,
        2,
    )
}

fn check_initiative(body: &str) -> Check {
    check_competency(("initiative", "Initiative & ownership"), INITIATIVE_SIGNALS, body, 3, 2)
}

/// Progression: promotions, growing scope, a clear timeline.
fn check_progression(text: &str, lines: &[String], roles: &[Vec<String>]) -> Check {
    let lower = text.to_lowercase();
    let dated_roles = lines
        .iter()
        .filter(|l| is_role_header(l) && !is_education_line(l))
        .count();
    let mut promotion = lower.contains("promoted") || lower.contains("promotion")
        || lower.contains("grew into") || lower.contains("advanced to");
    let scope = lower.contains("grew from") || lower.contains("expanded")
        || lower.contains("scaled from") || lower.contains("increased scope");
    let multi_role = roles.len() >= 2;

    // A title ladder is a real promotion signal: the oldest dated role carries
    // an entry-level word and the newest one does not.
    let headers: Vec<&String> = lines
        .iter()
        .filter(|l| is_role_header(l) && !is_education_line(l))
        .collect();
    let entry_level = |s: &str| {
        ["intern", "junior", "trainee", "associate", "assistant", "apprentice"]
            .iter()
            .any(|w| s.contains(w))
    };
    let ladder = headers.len() >= 2
        && entry_level(&headers[headers.len() - 1].to_lowercase())
        && !entry_level(&headers[0].to_lowercase());
    if ladder {
        promotion = true;
    }

    let mut score = 0.0;
    let mut notes = Vec::new();
    if multi_role || dated_roles >= 2 {
        // A dated, multi-role timeline is the base. It is not enough for full
        // marks: the timeline has to show growth as well.
        score += 0.6;
        notes.push(format!("{dated_roles} dated role(s) detected"));
    } else if dated_roles == 1 {
        score += 0.3;
        notes.push("one dated role — add the full timeline".into());
    } else {
        notes.push("no dated roles — add start and end dates".into());
    }
    if dated_roles >= 3 {
        score += 0.1;
    }
    if promotion {
        score += 0.2;
        notes.push(if ladder {
            "title moved up from an entry-level role".into()
        } else {
            "promotion signal found".into()
        });
    }
    if scope {
        score += 0.1;
        notes.push("growing scope found".into());
    }
    if !promotion && !scope {
        notes.push("add a growing-scope signal (wider ownership, harder projects)".into());
    }
    graded("progression", "Progression", notes.join(" · "), score, 6)
}

/// Dated role ranges, ignoring education lines. Used by the gap check.
fn role_year_ranges(lines: &[String]) -> Vec<(i32, i32)> {
    let mut ranges: Vec<(i32, i32)> = Vec::new();
    for l in lines {
        let lower = l.to_lowercase();
        if is_education_line(l) {
            continue;
        }
        if !is_role_header(l) {
            continue;
        }
        let years: Vec<i32> = YEAR_RE
            .find_iter(l)
            .filter_map(|m| m.as_str().parse().ok())
            .collect();
        let Some(start) = years.first().copied() else {
            continue;
        };
        let now = current_year();
        let end = if lower.contains("present") || lower.contains("current") {
            now
        } else {
            years.last().copied().unwrap_or(start)
        };
        if start <= end && (1980..=now).contains(&start) {
            ranges.push((start, end));
        }
    }
    ranges.sort_by_key(|(start, _)| *start);
    ranges
}

/// Unexplained employment gaps: more than one year between dated roles.
fn check_gaps(lines: &[String]) -> Check {
    let ranges = role_year_ranges(lines);
    if ranges.len() < 2 {
        return graded(
            "gaps",
            "No unexplained gaps",
            "not enough dated roles to check for gaps".into(),
            1.0,
            4,
        );
    }
    let mut gaps: Vec<(i32, i32)> = Vec::new();
    for pair in ranges.windows(2) {
        let (_, prev_end) = pair[0];
        let (next_start, _) = pair[1];
        if next_start - prev_end > 1 {
            gaps.push((prev_end, next_start));
        }
    }
    if gaps.is_empty() {
        return graded(
            "gaps",
            "No unexplained gaps",
            format!("{} dated roles form a continuous timeline", ranges.len()),
            1.0,
            4,
        );
    }
    let detail = gaps
        .iter()
        .map(|(a, b)| format!("{a}–{b}"))
        .collect::<Vec<_>>()
        .join(", ");
    graded(
        "gaps",
        "No unexplained gaps",
        format!("gap(s) between roles: {detail} — add a line if it was a career break"),
        1.0 - gaps.len() as f64 * 0.3,
        4,
    )
}

// ==================================================== BREVITY & STYLE

/// Length: one page unless extensive experience or an advanced degree.
fn check_length(word_count: usize, level: &Level) -> Check {
    let ratio = range_ratio(word_count, level.min_words, level.max_words);
    let pages = ((word_count as f64 / 500.0).ceil() as usize).max(1);
    let page_word = if pages == 1 { "page" } else { "pages" };
    let detail = if word_count < level.min_words {
        format!(
            "{word_count} words (~{pages} {page_word}) — below {}-{} for a {} resume",
            level.min_words, level.max_words, level.label
        )
    } else if word_count > level.max_words {
        format!(
            "{word_count} words (~{pages} {page_word}) — above {}-{} for a {} resume",
            level.min_words, level.max_words, level.label
        )
    } else {
        format!(
            "{word_count} words (~{pages} {page_word}) — inside {}-{} for a {} resume",
            level.min_words, level.max_words, level.label
        )
    };
    graded("length", "One-page length", detail, ratio, 10)
}

/// Bullet length: target 10–25 words, 1–2 lines.
fn check_bullet_length(bullets: &[String]) -> Check {
    let n = bullets.len();
    if n == 0 {
        return graded("bullet-length", "Bullet length 10–25 words", "no bullets found".into(), 0.0, 6);
    }
    let avg = bullets.iter().map(|b| words(b).len()).sum::<usize>() / n;
    let too_long = bullets.iter().filter(|b| words(b).len() > 30).count();
    let ratio = range_ratio(avg, 10, 25) * (1.0 - too_long as f64 / n as f64 * 0.5);
    let detail = if too_long > 0 {
        format!("average {avg} words; {too_long} bullet(s) over 30 words — keep to 1–2 lines")
    } else {
        format!("average bullet is {avg} words")
    };
    graded("bullet-length", "Bullet length 10–25 words", detail, ratio, 6)
}

/// Bullets per role: 3–6 is a good range; 1 or 10+ is flagged.
fn check_bullets_per_role(roles: &[Vec<String>], bullets: &[String]) -> Check {
    if roles.is_empty() {
        let n = bullets.len();
        return graded(
            "bullets-per-role",
            "3–6 bullets per role",
            format!("no dated roles detected — {n} bullets in total"),
            range_ratio(n, 8, 30),
            6,
        );
    }
    let good = roles.iter().filter(|r| (3..=6).contains(&r.len())).count();
    let bad: Vec<String> = roles
        .iter()
        .enumerate()
        .filter(|(_, r)| !(3..=6).contains(&r.len()))
        .map(|(i, r)| format!("role {}: {} bullets", i + 1, r.len()))
        .collect();
    let detail = if bad.is_empty() {
        format!("{} roles, all with 3–6 bullets", roles.len())
    } else {
        format!("{} — flag roles with 1 or 10+", bad.join(", "))
    };
    graded("bullets-per-role", "3–6 bullets per role", detail, good as f64 / roles.len() as f64, 6)
}

/// Summary: a profile of at least a couple of lines near the top.
fn check_summary(lines: &[String], text: &str) -> Check {
    let lower = text.to_lowercase();
    let has_header = lower.contains("summary") || lower.contains("profile") || lower.contains("about me");

    let head_words: usize = lines.iter().take(10).map(|l| words(l).len()).sum();
    let head_lines = lines.iter().take(10).filter(|l| words(l).len() >= 6).count();

    let ratio = if has_header && head_lines >= 2 {
        1.0
    } else if has_header {
        0.7
    } else if head_words >= 30 {
        0.5
    } else {
        0.0
    };
    let detail = if has_header && head_lines >= 2 {
        "summary/profile of 2+ lines found near the top".to_string()
    } else if has_header {
        "summary header found — make it at least two full lines".to_string()
    } else {
        "no summary/profile near the top — add 2 lines describing your focus".to_string()
    };
    graded("summary", "Summary or profile", detail, ratio, 5)
}

/// Personal pronouns: resume bullets should start with the action, not "I".
fn check_pronouns(body: &str) -> Check {
    let pronouns = FIRST_PERSON_RE.find_iter(body).count();
    let ratio = 1.0 - pronouns as f64 * 0.15;
    let detail = if pronouns == 0 {
        "no first-person pronouns".to_string()
    } else {
        format!("{pronouns} first-person pronoun(s) — drop 'I/my/our'")
    };
    graded("pronouns", "No personal pronouns", detail, ratio, 4)
}

/// Buzzwords and clichés that claim a quality without evidence.
fn check_buzzwords(body: &str) -> Check {
    let hits: Vec<&str> = BUZZWORDS
        .iter()
        .filter(|b| body.contains(**b))
        .copied()
        .collect();
    let ratio = 1.0 - hits.len() as f64 * 0.2;
    let detail = if hits.is_empty() {
        "no buzzwords or clichés".to_string()
    } else {
        format!(
            "{} buzzword/cliché(s): {} — replace with proof",
            hits.len(),
            hits.iter().take(3).cloned().collect::<Vec<_>>().join(", ")
        )
    };
    graded("buzzwords", "No buzzwords or clichés", detail, ratio, 4)
}

/// Filler and vague quantifiers ("various", "multiple", "in order to").
fn check_filler(body: &str) -> Check {
    let tokens: Vec<&str> = body
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let vague = VAGUE_WORDS
        .iter()
        .filter(|v| tokens.iter().any(|t| t == *v))
        .count();
    let phrases = ["in order to", "a variety of", "as needed", "and so on"]
        .iter()
        .filter(|p| body.contains(**p))
        .count();
    let hits = vague + phrases;
    let ratio = 1.0 - hits as f64 * 0.2;
    let detail = if hits == 0 {
        "no filler or vague quantifiers".to_string()
    } else {
        format!("{hits} filler phrase(s) — replace vague words with exact numbers")
    };
    graded("filler", "Filler & vague words", detail, ratio, 3)
}

/// Passive voice: "reports were prepared" hides who did the work.
fn check_passive(bullets: &[String]) -> Check {
    if bullets.is_empty() {
        return graded("passive-voice", "Active voice", "no bullets found".into(), 0.0, 4);
    }
    let passive: Vec<String> = bullets
        .iter()
        .filter_map(|b| {
            let lower = b.to_lowercase();
            for m in PASSIVE_RE.find_iter(&lower) {
                if !PASSIVE_ALLOW.iter().any(|a| m.as_str().starts_with(a)) {
                    return Some(m.as_str().to_string());
                }
            }
            None
        })
        .collect();
    let ratio = 1.0 - passive.len() as f64 / bullets.len() as f64 * 0.7;
    let detail = if passive.is_empty() {
        "bullets use active voice".to_string()
    } else {
        format!(
            "{} bullet(s) use passive voice (e.g. '{}') — lead with who did it",
            passive.len(),
            passive[0]
        )
    };
    graded("passive-voice", "Active voice", detail, ratio, 4)
}

/// Punctuation consistency: all bullets end with a period or none do.
fn check_punctuation(bullets: &[String]) -> Check {
    if bullets.is_empty() {
        return graded(
            "punctuation",
            "Punctuation consistency",
            "no bullets found".into(),
            0.0,
            4,
        );
    }
    let with_period = bullets
        .iter()
        .filter(|b| b.trim_end().ends_with('.'))
        .count();
    let without = bullets.len() - with_period;
    let mixed = with_period >= 2 && without >= 2;
    let double_spaces = bullets.iter().filter(|b| b.contains("  ")).count();
    let mut ratio = 1.0;
    let mut notes: Vec<String> = Vec::new();
    if mixed {
        ratio -= 0.4;
        notes.push(format!(
            "{with_period} bullets end with a period, {without} do not"
        ));
    }
    if double_spaces > 0 {
        ratio -= 0.2;
        notes.push(format!("{double_spaces} bullet(s) contain double spaces"));
    }
    let detail = if notes.is_empty() {
        "consistent punctuation; no double spaces".to_string()
    } else {
        format!("{} — pick one style", notes.join("; "))
    };
    graded("punctuation", "Punctuation consistency", detail, ratio, 4)
}

fn has_word_variant(tokens: &[String], stem: &str) -> bool {
    tokens.iter().any(|t| {
        if t == stem {
            return true;
        }
        match t.strip_prefix(stem) {
            Some(rest) => matches!(rest, "s" | "d" | "ed" | "ing" | "er" | "ers"),
            None => false,
        }
    })
}

/// US/UK spelling consistency: "organize" and "organise" in the same resume.
fn check_spelling_style(text: &str) -> Check {
    let tokens: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(|w| w.to_string())
        .collect();
    let mixed: Vec<String> = SPELLING_PAIRS
        .iter()
        .filter(|(us, uk)| {
            has_word_variant(&tokens, us) && has_word_variant(&tokens, uk)
        })
        .map(|(us, uk)| format!("{us}/{uk}"))
        .collect();
    let ratio = 1.0 - mixed.len() as f64 * 0.3;
    let detail = if mixed.is_empty() {
        "US/UK spelling is consistent".to_string()
    } else {
        format!("mixed US/UK spelling: {}", mixed.join(", "))
    };
    graded("spelling-style", "Spelling consistency", detail, ratio, 3)
}

/// Total bullet count: too many bullets dilutes the strongest material.
fn check_total_bullets(bullets: &[String], level: &Level) -> Check {
    let n = bullets.len();
    if n == 0 {
        return graded("total-bullets", "Total bullet count", "no bullets found".into(), 0.0, 3);
    }
    let (min, max) = match level.label {
        "junior" => (4, 15),
        "mid-level" => (6, 22),
        _ => (8, 28),
    };
    let ratio = range_ratio(n, min, max);
    let detail = format!("{n} bullets — {min}-{max} fits a {} resume", level.label);
    graded("total-bullets", "Total bullet count", detail, ratio, 3)
}

/// Spelling: compact dictionary of common resume misspellings.
fn check_spelling(text: &str) -> Check {
    let lower = text.to_lowercase();
    let hits: Vec<&str> = MISSPELLINGS
        .iter()
        .filter(|(bad, _)| lower.contains(bad))
        .map(|(bad, _)| *bad)
        .collect();
    let ratio = 1.0 - hits.len() as f64 * 0.25;
    let detail = if hits.is_empty() {
        "no common misspellings found".to_string()
    } else {
        format!("possible misspelling(s): {}", hits.join(", "))
    };
    graded("spelling", "Spelling", detail, ratio, 4)
}

/// Tense consistency within each role (mixed past/present is a flag).
fn check_tense(roles: &[Vec<String>]) -> Check {
    let checked: Vec<&Vec<String>> = roles.iter().filter(|r| r.len() >= 2).collect();
    if checked.is_empty() {
        return graded("tense", "Tense consistency", "not enough bullets to compare tenses".into(), 0.8, 4);
    }
    let mut mixed = 0;
    for role in &checked {
        let past = role.iter().filter(|b| is_past(&first_word(b))).count();
        let present = role.iter().filter(|b| is_present(&first_word(b))).count();
        let total = role.len();
        if past > 0 && present > 0 {
            let minority = past.min(present) as f64 / total as f64;
            if minority >= 0.3 {
                mixed += 1;
            }
        }
    }
    let detail = if mixed == 0 {
        format!("{} role(s) use a consistent tense", checked.len())
    } else {
        format!("{mixed} role(s) mix past and present tense — use past, present for the current role only")
    };
    graded("tense", "Tense consistency", detail, 1.0 - mixed as f64 / checked.len() as f64, 4)
}

// ==================================================== ATS READABILITY

/// Contact info parseable: email, phone and location as plain text.
fn has_phone(body: &str) -> bool {
    PHONE_RE
        .find_iter(body)
        .any(|m| m.as_str().chars().filter(|c| c.is_ascii_digit()).count() >= 9)
}

/// Places a resume commonly lists. Used to accept a location outside the US;
/// the old check only looked for a few US state codes, so "Bengaluru, India"
/// was reported as a missing location.
const PLACES: &[&str] = &[
    "united states", "united kingdom", "united arab emirates", "new zealand", "south africa",
    "india", "usa", "uae", "uk", "canada", "australia", "germany", "france", "netherlands",
    "ireland", "singapore", "japan", "brazil", "mexico", "spain", "italy", "poland", "sweden",
    "switzerland", "china", "hong kong", "malaysia", "indonesia", "philippines", "vietnam",
    "nigeria", "kenya", "egypt", "israel", "turkey", "qatar", "saudi arabia", "pakistan",
    "bangladesh", "sri lanka", "nepal", "telangana", "karnataka", "maharashtra", "tamil nadu",
    "andhra pradesh", "kerala", "gujarat", "rajasthan", "punjab", "haryana", "uttar pradesh",
    "california", "new york", "texas", "washington", "illinois", "massachusetts", "florida",
    "georgia", "virginia", "ohio", "michigan", "arizona", "colorado", "oregon", "ontario",
    "bengaluru", "bangalore", "hyderabad", "mumbai", "delhi", "new delhi", "pune", "chennai",
    "kolkata", "london", "manchester", "berlin", "munich", "paris", "amsterdam", "dublin",
    "toronto", "vancouver", "sydney", "melbourne", "dubai", "singapore city",
];

fn mentions_place(text: &str) -> bool {
    let lower = text.to_lowercase();
    PLACES.iter().any(|place| {
        if place.contains(' ') {
            lower.contains(place)
        } else {
            lower
                .split(|c: char| !c.is_alphabetic())
                .any(|token| token == *place)
        }
    })
}

/// "Bengaluru, India" or "San Francisco, CA" — two capitalised words around
/// one comma, with no digits (so a date range never matches).
fn looks_like_place(part: &str) -> bool {
    if part.chars().any(|c| c.is_ascii_digit()) || part.contains('@') {
        return false;
    }
    let Some((city, region)) = part.split_once(',') else {
        return false;
    };
    let (city, region) = (city.trim(), region.trim());
    let starts_capital = |s: &str| {
        s.split_whitespace()
            .next()
            .and_then(|w| w.chars().find(|c| c.is_alphabetic()))
            .map(|c| c.is_uppercase())
            .unwrap_or(false)
    };
    !city.is_empty()
        && !region.is_empty()
        && region.chars().count() <= 24
        && starts_capital(city)
        && starts_capital(region)
}

fn has_location(lines: &[String], body: &str) -> bool {
    if body.to_lowercase().contains("remote") {
        return true;
    }
    if lines.iter().take(3).any(|l| mentions_place(l)) {
        return true;
    }
    for line in lines.iter().take(8) {
        let contact_like = line.contains('@')
            || line.contains('|')
            || line.chars().filter(|c| c.is_ascii_digit()).count() >= 8;
        if !contact_like {
            continue;
        }
        for part in line.split(['|', '•', '·']) {
            if looks_like_place(part.trim()) {
                return true;
            }
        }
    }
    false
}

fn check_contact(lines: &[String], body: &str) -> Check {
    let email = EMAIL_RE.is_match(body);
    let phone = has_phone(body);
    let location = has_location(lines, body);
    let top = lines.iter().take(6).any(|l| l.contains('@'));
    let score = (email as u32 + phone as u32 + location as u32) as f64 / 3.0;
    let missing: Vec<&str> = [
        (!email).then_some("email"),
        (!phone).then_some("phone"),
        (!location).then_some("location"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let detail = if missing.is_empty() && top {
        "email, phone and location present in plain text at the top".to_string()
    } else if missing.is_empty() {
        "contact info present — move it into the first few lines".to_string()
    } else {
        format!("missing plain-text {}", missing.join(", "))
    };
    graded("contact", "Contact info parseable", detail, if top { score } else { score * 0.8 }, 8)
}

/// Standard headings: Experience, Education, Skills.
fn check_headings(lines: &[String]) -> Check {
    let exp = find_header(lines, &["experience", "work experience", "professional experience", "employment history"]);
    let edu = find_header(lines, &["education"]);
    let skills = find_header(lines, &["skills", "technical skills", "core skills"]);
    let found = (exp > 0.0) as u32 + (edu > 0.0) as u32 + (skills > 0.0) as u32;
    let missing: Vec<&str> = [
        (exp <= 0.0).then_some("Experience"),
        (edu <= 0.0).then_some("Education"),
        (skills <= 0.0).then_some("Skills"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let detail = if missing.is_empty() {
        "Experience, Education and Skills all found".to_string()
    } else {
        format!("add standard heading(s): {}", missing.join(", "))
    };
    graded("headings", "Standard headings", detail, found as f64 / 3.0, 8)
}

/// Single column, no tables or graphics — inferred from the parsed file.
fn check_layout(lines: &[String], meta: &DocMeta) -> Check {
    let pipe_lines = lines.iter().filter(|l| l.matches('|').count() >= 2).count();
    let (ratio, detail) = if meta.has_tables {
        (
            0.0,
            "tables detected in the document — ATS parsers flatten them unpredictably".to_string(),
        )
    } else if pipe_lines >= 3 {
        (
            0.2,
            format!("{pipe_lines} table-like lines with '|' separators"),
        )
    } else if meta.has_text_boxes {
        (
            0.2,
            "text boxes detected — an ATS may skip or reorder their content".to_string(),
        )
    } else if meta.has_images {
        (
            0.6,
            "images/graphics detected — keep the resume single-column text".to_string(),
        )
    } else {
        (1.0, "single-column, text-only layout".to_string())
    };
    graded("layout", "Single column, no tables", detail, ratio, 6)
}

/// Hidden text / keyword stuffing: absurd repetition or duplicate lines.
fn check_hidden_text(text: &str, bullets: &[String]) -> Check {
    let lower = text.to_lowercase();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for w in lower.split(|c: char| !c.is_alphanumeric()) {
        if w.len() >= 4 && !STOPWORDS.contains(&w) {
            *counts.entry(w.to_string()).or_insert(0) += 1;
        }
    }
    let worst = counts.iter().max_by_key(|(_, c)| **c).map(|(w, c)| (w.clone(), *c));
    let (top_word, top_count) = worst.unwrap_or((String::new(), 0));
    let dupes = {
        let mut seen: HashMap<String, usize> = HashMap::new();
        for b in bullets {
            let key = words(&b.to_lowercase()).iter().take(6).cloned().collect::<Vec<_>>().join(" ");
            *seen.entry(key).or_insert(0) += 1;
        }
        seen.values().filter(|c| **c > 1).count()
    };
    let stuffed = top_count > 12 || dupes > 0;
    let detail = if stuffed {
        format!("suspicious repetition ('{top_word}' ×{top_count}) — keyword stuffing is ATS-discoverable")
    } else {
        format!("no hidden-text signals (most repeated word: '{top_word}' ×{top_count})")
    };
    binary("hidden-text", "No hidden text or stuffing", detail, !stuffed, 6)
}

/// File format: PDF with selectable text or DOCX/TXT; flag graphics-heavy files.
fn check_file_format(meta: &DocMeta, word_count: usize) -> Check {
    let (ratio, detail) = match meta.format {
        "pdf" => (
            1.0,
            "PDF with selectable text".to_string(),
        ),
        "docx" if meta.has_images => (
            0.6,
            "DOCX contains images — ATS may skip graphics; plain text is safest".to_string(),
        ),
        "docx" => (1.0, "DOCX text parsed cleanly".to_string()),
        _ => (1.0, "plain text input".to_string()),
    };
    let ratio = if word_count < 60 { ratio * 0.5 } else { ratio };
    graded("file-format", "Parseable file format", detail, ratio, 5)
}

fn header_pos(lines: &[String], candidates: &[&str]) -> Option<usize> {
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim().to_lowercase();
        if t.len() >= 40 {
            continue;
        }
        for c in candidates {
            if t == *c || (t.starts_with(c) && t.len() - c.len() <= 18) {
                return Some(i);
            }
        }
    }
    None
}

/// Section order: experience before education once past the first job.
fn check_section_order(lines: &[String], years: usize) -> Check {
    let exp = header_pos(
        lines,
        &["experience", "work experience", "professional experience", "employment history"],
    );
    let edu = header_pos(lines, &["education"]);
    let (Some(exp), Some(edu)) = (exp, edu) else {
        return graded(
            "section-order",
            "Section order",
            "not enough standard headings to compare order".into(),
            1.0,
            4,
        );
    };
    if years >= 3 && exp > edu {
        return graded(
            "section-order",
            "Section order",
            "Education appears before Experience — lead with experience after 3+ years".into(),
            0.0,
            4,
        );
    }
    let detail = if years >= 3 {
        "Experience appears before Education".to_string()
    } else {
        "section order fits an early-career resume".to_string()
    };
    graded("section-order", "Section order", detail, 1.0, 4)
}

/// Date format consistency: month-year, numeric and year-only styles mixed.
fn check_date_formats(lines: &[String]) -> Check {
    let mut styles: Vec<&str> = Vec::new();
    for l in lines {
        if !(is_role_header(l) || is_education_line(l)) || !YEAR_RE.is_match(l) {
            continue;
        }
        if NUMERIC_DATE_RE.is_match(l) {
            if !styles.contains(&"numeric") {
                styles.push("numeric");
            }
        } else if MONTH_YEAR_RE.is_match(l) {
            if !styles.contains(&"month-year") {
                styles.push("month-year");
            }
        } else if YEAR_RANGE_RE.is_match(l) && !styles.contains(&"year-only") {
            styles.push("year-only");
        }
    }
    if styles.len() <= 1 {
        let detail = if styles.is_empty() {
            "no dated roles found".to_string()
        } else {
            format!("one date format used ({})", styles[0])
        };
        return graded("date-formats", "Date format consistency", detail, 1.0, 4);
    }
    let ratio = if styles.len() == 2 { 0.6 } else { 0.3 };
    graded(
        "date-formats",
        "Date format consistency",
        format!("mixed date formats: {} — pick one style", styles.join(", ")),
        ratio,
        4,
    )
}

/// Personal details that add discrimination risk and no hiring value.
fn check_personal_details(lines: &[String], body: &str) -> Check {
    let mut hits: Vec<String> = PERSONAL_RE
        .find_iter(body)
        .map(|m| m.as_str().to_lowercase())
        .collect();
    if AGE_RE.is_match(body) {
        hits.push("age".to_string());
    }
    if lines.iter().take(5).any(|l| STREET_RE.is_match(l)) {
        hits.push("street address".to_string());
    }
    hits.sort();
    hits.dedup();
    let ratio = 1.0 - hits.len() as f64 * 0.35;
    let detail = if hits.is_empty() {
        "no date of birth, marital status or full address".to_string()
    } else {
        format!(
            "remove personal details ({}) — discrimination risk, no hiring value",
            hits.join(", ")
        )
    };
    graded("personal-details", "No personal details", detail, ratio, 4)
}

/// Icons and emoji can be dropped by an ATS; plain text labels parse better.
fn check_special_chars(text: &str) -> Check {
    let hits: HashSet<&str> = SPECIAL_CHAR_RE
        .find_iter(text)
        .map(|m| m.as_str())
        .collect();
    let n = hits.len();
    let ratio = if n == 0 {
        1.0
    } else if n <= 2 {
        0.6
    } else {
        0.2
    };
    let detail = if n == 0 {
        "no icon fonts or emoji — plain text parses cleanly".to_string()
    } else {
        format!("{n} icon/symbol character(s) — spell out labels like 'email'/'phone'")
    };
    graded("special-chars", "Plain-text symbols", detail, ratio, 3)
}

/// Contact details in a DOCX header/footer are skipped by some parsers.
fn check_header_footer(meta: &DocMeta) -> Check {
    if meta.header_footer_contact {
        graded(
            "header-footer",
            "Contact outside header/footer",
            "contact details are in a DOCX header/footer — repeat them in the body".into(),
            0.0,
            3,
        )
    } else {
        graded(
            "header-footer",
            "Contact outside header/footer",
            "no contact details hidden in a header/footer".into(),
            1.0,
            3,
        )
    }
}

// ==================================================== JOB MATCH

/// Must-have skills: the biggest slice of an ATS match.
fn check_must_have_skills(jt: &JobTarget) -> Check {
    let rel = jt.relevancy as f64 / 100.0;
    let detail = format!(
        "{} matched · {} missing — required skills carry the most ATS weight",
        jt.matched.len(),
        jt.missing.len()
    );
    graded("must-have-skills", "Must-have skills", detail, rel / 0.75, 10)
}

/// Tokens for phrase matching: lowercase, punctuation split, plural-folded.
fn norm_tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(|w| w.trim_end_matches('s').to_string())
        .filter(|w| w.len() >= 2)
        .collect()
}

/// Words that cannot anchor a meaningful skill phrase.
const PHRASE_STOP: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "your", "their", "they", "them", "have",
    "has", "been", "were", "will", "would", "could", "about", "into", "over", "you", "our", "we",
    "us", "are", "is", "was", "to", "of", "in", "on", "at", "as", "or", "by", "an", "a", "be",
    "it", "its", "there", "here", "who", "what", "when", "where", "which", "can", "may", "must",
    "should", "not", "all", "any", "more", "most", "other", "own", "define", "ship", "drive",
    "run", "present", "partner", "include", "including", "experience", "strong", "excellent",
    "plus", "year", "work", "working", "ability", "skill", "senior", "junior", "staff",
    "principal", "lead", "role", "new", "using", "use", "well", "also", "than", "then",
];

/// Split text into runs of words that are contiguous in the original (only
/// whitespace between them), so "machine\nlearning" is a phrase but
/// "OKRs, B2B" is not.
fn phrase_runs(s: &str) -> Vec<Vec<String>> {
    s.split(|c: char| !c.is_alphanumeric() && !c.is_whitespace())
        .map(norm_tokens)
        .filter(|r| !r.is_empty())
        .collect()
}

/// Exact wording: use the posting's specific phrasing, not near-synonyms.
/// Compares normalized two-word skill phrases, so wrapped lines and plurals
/// still count as the same wording.
fn check_exact_wording(resume_lower: &str, job_lower: &str) -> Check {
    let rw: std::collections::HashSet<String> = phrase_runs(resume_lower)
        .iter()
        .flat_map(|run| run.windows(2).map(|w| format!("{} {}", w[0], w[1])))
        .collect();

    let mut phrases: Vec<String> = Vec::new();
    for run in phrase_runs(job_lower) {
        for pair in run.windows(2) {
            let (a, b) = (pair[0].as_str(), pair[1].as_str());
            if PHRASE_STOP.contains(&a) || PHRASE_STOP.contains(&b) {
                continue;
            }
            if !(SKILL_VOCAB.contains(&a) || SKILL_VOCAB.contains(&b)) {
                continue;
            }
            let p = format!("{a} {b}");
            if !phrases.contains(&p) {
                phrases.push(p);
            }
        }
    }
    phrases.truncate(10);
    if phrases.is_empty() {
        return graded("exact-wording", "Exact wording", "no multi-word skill phrases in the posting".into(), 1.0, 6);
    }
    let found = phrases.iter().filter(|p| rw.contains(*p)).count();
    let detail = format!("{found}/{} skill phrases reused verbatim", phrases.len());
    graded("exact-wording", "Exact wording", detail, found as f64 / phrases.len() as f64 / 0.6, 6)
}

/// Job title match: the target title, or a close one, appears in the resume.
fn check_title_match(job: &str, resume_lower: &str) -> (Check, Option<String>) {
    let title = extract_job_title(job);
    let Some(title) = title else {
        return (
            graded("title-match", "Job title match", "no clear title in the posting".into(), 1.0, 5),
            None,
        );
    };
    let t = title.to_lowercase();
    let resume_norm = resume_lower.split_whitespace().collect::<Vec<_>>().join(" ");
    let exact = resume_norm.contains(&t);
    let word_hits = t
        .split_whitespace()
        .filter(|w| w.len() >= 3 && !STOPWORDS.contains(w))
        .filter(|w| resume_norm.contains(w))
        .count();
    let needed = t.split_whitespace().filter(|w| w.len() >= 3 && !STOPWORDS.contains(w)).count();
    let ratio = if exact {
        1.0
    } else if needed > 0 {
        0.8 * word_hits as f64 / needed as f64
    } else {
        0.0
    };
    let detail = if exact {
        format!("posting title '{title}' appears in the resume")
    } else if word_hits > 0 {
        format!("'{title}' not found — {word_hits}/{needed} title words present")
    } else {
        format!("target title '{title}' not found — mirror it in your summary")
    };
    (graded("title-match", "Job title match", detail, ratio, 5), Some(title))
}

/// Degree and years of experience compared with the posting's requirements.
fn check_degree_years(job: &str, text: &str) -> Check {
    let job_lower = job.to_lowercase();
    let req_years = YEARS_REQ_RE
        .captures(&job_lower)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<usize>().ok());
    let wants_degree = job_lower.contains("bachelor") || job_lower.contains("master")
        || job_lower.contains("degree") || job_lower.contains("ph.d") || job_lower.contains("phd");

    let have_years = years_experience(text);
    let have_degree = detect_degree(text);

    let mut parts = Vec::new();
    let mut score = 0.0;
    let mut n = 0.0;

    if let Some(req) = req_years {
        n += 1.0;
        if have_years + 1 >= req {
            score += 1.0;
            parts.push(format!("{have_years} yrs experience meets {req}+ required"));
        } else {
            parts.push(format!("{have_years} yrs experience vs {req}+ required"));
        }
    }
    if wants_degree {
        n += 1.0;
        if have_degree {
            score += 1.0;
            parts.push("degree requirement covered".into());
        } else {
            parts.push("posting asks for a degree — none found".into());
        }
    }
    if n == 0.0 {
        return graded("degree-years", "Degree & years", "posting states no explicit years/degree requirement".into(), 1.0, 4);
    }
    graded("degree-years", "Degree & years", parts.join(" · "), score / n, 4)
}

/// Related terms: synonym matches such as "JS" ↔ "JavaScript".
fn check_related_terms(jt: &JobTarget, resume_lower: &str) -> Check {
    const SYNONYMS: &[(&str, &str)] = &[
        ("js", "javascript"), ("ts", "typescript"), ("ml", "machine learning"),
        ("ai", "artificial intelligence"), ("pm", "product manager"), ("k8s", "kubernetes"),
        ("aws", "amazon web services"), ("gcp", "google cloud"), ("ux", "user experience"),
        ("ui", "user interface"), ("bi", "business intelligence"), ("qa", "quality assurance"),
        ("hr", "human resources"), ("ci/cd", "continuous integration"), ("sql", "postgresql"),
        ("sql", "mysql"), ("rest", "restful"), ("nlp", "natural language processing"),
    ];
    let mut rescued = Vec::new();
    for &(a, b) in SYNONYMS {
        let resume_a = resume_lower.contains(a);
        let resume_b = resume_lower.contains(b);
        let job_a = jt
            .missing
            .iter()
            .chain(jt.matched.iter())
            .any(|m| m.as_str() == a);
        let job_b = jt
            .missing
            .iter()
            .chain(jt.matched.iter())
            .any(|m| m.as_str() == b);
        // A posting term is missing under one spelling but present under the other.
        if (job_b && !resume_b && resume_a) || (job_a && !resume_a && resume_b) {
            rescued.push(format!("{a}≈{b}"));
        }
    }
    if rescued.is_empty() {
        return graded(
            "related-terms",
            "Related terms",
            "no synonym-rescuable skill gaps found".into(),
            1.0,
            5,
        );
    }
    let detail = format!("synonym match(es): {}", rescued.join(", "));
    graded("related-terms", "Related terms", detail, 1.0, 5)
}

/// Crude suffix folding so "managed"/"management" and "testing"/"tested"
/// compare as the same skill.
fn stem_word(w: &str) -> &str {
    for suf in ["ments", "ment", "ings", "ing", "ers", "er", "ed", "es", "s", "d"] {
        if w.ends_with(suf) && w.len() > suf.len() + 3 {
            return &w[..w.len() - suf.len()];
        }
    }
    w
}

fn same_stem(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let sa = stem_word(a);
    let sb = stem_word(b);
    if sa == sb {
        return true;
    }
    sa.len() >= 4 && sb.len() >= 4 && (sa.starts_with(sb) || sb.starts_with(sa))
}

/// Skills shown in the experience bullets, not only in a skills list.
fn check_skills_in_experience(jt: &JobTarget, bullets: &[String]) -> Check {
    if jt.matched.is_empty() {
        return graded(
            "skills-in-experience",
            "Skills shown in experience",
            "no matched skills to place in bullets".into(),
            1.0,
            4,
        );
    }
    let bullet_tokens: HashSet<String> = tokenize(&bullets.join(" ")).into_iter().collect();
    let in_bullets = jt
        .matched
        .iter()
        .filter(|m| bullet_tokens.iter().any(|t| same_stem(t, m)))
        .count();
    let ratio = in_bullets as f64 / jt.matched.len() as f64 / 0.5;
    graded(
        "skills-in-experience",
        "Skills shown in experience",
        format!(
            "{in_bullets}/{} matched skills also appear in your experience bullets",
            jt.matched.len()
        ),
        ratio,
        4,
    )
}

/// Required qualifications should carry more weight than nice-to-haves.
fn check_required_focus(job: &str, resume: &str) -> Check {
    let resume_tokens: HashSet<String> = tokenize(resume).into_iter().collect();
    let mut required: HashSet<String> = HashSet::new();
    let mut preferred: HashSet<String> = HashSet::new();
    let mut in_required = false;

    for clause in job.split(|c: char| c == '.' || c == ';' || c == '\n' || c == ',') {
        let lower = clause.to_lowercase();
        if lower.contains("you will")
            || lower.contains("responsibilities")
            || lower.contains("benefits")
            || lower.contains("about us")
        {
            in_required = false;
        }
        if lower.contains("requirement")
            || lower.contains("required")
            || lower.contains("must have")
            || lower.contains("qualifications")
            || lower.contains("what you")
        {
            in_required = true;
        }
        let is_preferred = lower.contains("preferred")
            || lower.contains("nice to have")
            || lower.contains("is a plus")
            || lower.contains("bonus");
        if is_preferred {
            for t in tokenize(clause) {
                preferred.insert(t);
            }
        } else if in_required {
            for t in tokenize(clause) {
                required.insert(t);
            }
        }
    }
    for t in &preferred {
        required.remove(t);
    }

    if required.is_empty() && preferred.is_empty() {
        return graded(
            "required-focus",
            "Required vs preferred",
            "posting does not separate required and preferred skills".into(),
            1.0,
            4,
        );
    }
    let req_hit = required.iter().filter(|t| resume_tokens.contains(*t)).count();
    let pref_hit = preferred.iter().filter(|t| resume_tokens.contains(*t)).count();
    let req_cov = if required.is_empty() {
        1.0
    } else {
        req_hit as f64 / required.len() as f64
    };
    let pref_cov = if preferred.is_empty() {
        1.0
    } else {
        pref_hit as f64 / preferred.len() as f64
    };
    let ratio = if preferred.is_empty() {
        req_cov
    } else {
        req_cov * 0.8 + pref_cov * 0.2
    };
    let mut parts: Vec<String> = Vec::new();
    if !required.is_empty() {
        parts.push(format!("{req_hit}/{} required covered", required.len()));
    }
    if !preferred.is_empty() {
        parts.push(format!("{pref_hit}/{} preferred covered", preferred.len()));
    }
    let detail = if ratio >= 0.999 {
        format!("{} — strong requirement coverage", parts.join(" · "))
    } else {
        parts.join(" · ")
    };
    graded("required-focus", "Required vs preferred", detail, ratio, 4)
}

// ---------------------------------------------------------------- job title

fn extract_job_title(job: &str) -> Option<String> {
    /// Words that end the title phrase: "Senior Product Manager **to** own…".
    const TITLE_STOP: &[&str] = &[
        "to", "with", "who", "that", "for", "and", "at", "in", "on", "responsible", "you", "we",
        "will", "is", "are", "our", "your", "this", "the", "a", "an", "role", "position", "job",
    ];
    let lower = job.to_lowercase();
    for marker in ["hiring a ", "hiring an ", "seeking a ", "seeking an ", "looking for a ", "looking for an ", "role: ", "position: ", "job title: "] {
        if let Some(idx) = lower.find(marker) {
            let rest = &job[idx + marker.len()..];
            let phrase = rest
                .split(['.', ',', '\n', ';', '(', ')'])
                .next()
                .unwrap_or("");
            let title: String = phrase
                .split_whitespace()
                .take_while(|w| {
                    let clean = w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
                    !TITLE_STOP.contains(&clean.as_str())
                })
                .take(6)
                .collect::<Vec<_>>()
                .join(" ");
            let wc = title.split_whitespace().count();
            if (1..=6).contains(&wc) {
                return Some(title);
            }
        }
    }
    // fall back to the first short line
    for line in job.lines().take(3) {
        let t = line.trim();
        if !t.is_empty() && t.split_whitespace().count() <= 5 && t.len() <= 60 {
            return Some(t.to_string());
        }
    }
    None
}

// ---------------------------------------------------------------- job targeting

fn tokenize(s: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "you", "are", "with", "that", "this", "will", "have", "has",
        "from", "your", "our", "who", "what", "when", "where", "their", "they", "them",
        "about", "into", "more", "other", "work", "team", "role", "job", "can", "all", "any",
        "must", "would", "should", "years", "year", "including", "ability", "strong", "good",
        "well", "also", "within", "per", "via", "using", "etc", "like", "such", "required",
        "youll", "theyll", "weve", "youre", "theyre", "ours", "shall", "may", "each", "every",
        "both", "few", "most", "some", "than", "too", "very", "just", "only", "own", "same",
        "so", "because", "until", "while", "during", "above", "below", "between", "under",
        "again", "further", "once", "here", "there", "how", "why", "which", "these", "those",
        "its", "youve", "you'd", "we", "us", "plus", "across", "along", "without", "ensure",
        "help", "need", "want", "looking", "candidate", "ideal", "someone", "join", "exciting",
        "opportunity", "apply", "please", "send", "resume", "cv", "salary", "benefit", "office",
        "remote", "hybrid", "onsite", "full", "part", "time", "type", "equal", "employer",
        "diversity", "inclusion", "legal", "authorized", "sponsorship", "visa", "citizen", "perks",
        "requirement", "requirements", "qualification", "qualifications", "preferred", "bonus",
        "minimum", "skill", "skills", "excellent", "familiarity",
    ];
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3 && !STOP.contains(w))
        .map(|w| w.trim_end_matches('s').to_string())
        .filter(|w| w.len() >= 3)
        .collect()
}

/// Broad skill/keyword vocabulary — keywords here count more than prose.
const SKILL_VOCAB: &[&str] = &[
    "python", "java", "javascript", "typescript", "c++", "c#", "golang", "rust", "kotlin",
    "swift", "ruby", "php", "scala", "perl", "sql", "nosql", "mysql", "postgres", "mongodb",
    "redis", "graphql", "rest", "api", "microservice", "react", "angular", "vue", "node",
    "django", "flask", "spring", "rails", "nextjs", "frontend", "backend", "fullstack",
    "html", "css", "sass", "webpack", "git", "github", "gitlab", "bitbucket", "docker",
    "kubernetes", "terraform", "ansible", "aws", "azure", "gcp", "linux", "unix", "bash",
    "jenkins", "devops", "sre", "cloud", "serverless", "lambda", "security", "penetration",
    "encryption", "oauth", "helm", "kafka", "rabbitmq", "spark", "hadoop", "airflow", "etl",
    "snowflake", "redshift", "bigquery", "databricks", "elasticsearch", "kibana", "grafana",
    "prometheus", "testing", "jest", "pytest", "junit", "cypress", "playwright", "selenium",
    "agile", "scrum", "kanban", "jira", "confluence", "figma", "sketch", "storybook",
    "pandas", "numpy", "scikit", "tensorflow", "pytorch", "keras", "machine", "learning",
    "deep", "neural", "nlp", "computer", "vision", "regression", "classification", "clustering",
    "forecasting", "statistics", "statistical", "experiment", "modeling", "algorithm",
    "data", "analysis", "analytical", "analytics", "visualization", "tableau", "power", "bi",
    "looker", "excel", "vba", "dashboard", "kpi", "metric", "pipeline", "feature", "embedding",
    "llm", "genai", "transformer", "prompt", "rag", "fine", "tuning", "mlops",
    "roadmap", "backlog", "prioritization", "stakeholder", "discovery", "user", "research",
    "wireframe", "prototype", "okr", "prd", "requirement", "sprint", "launch", "product",
    "adoption", "retention", "churn", "funnel", "conversion", "monetization", "pricing",
    "b2b", "b2c", "saas", "market", "competitive", "positioning", "segmentation",
    "forecast", "budget", "revenue", "margin", "procurement", "supply", "chain",
    "logistics", "inventory", "compliance", "audit", "risk", "negotiation",
    "contract", "vendor", "onboarding", "recruiting", "performance", "review",
    "compensation", "payroll", "training", "policy", "procedure", "workflow",
    "optimization", "efficiency", "automation", "scalable", "architecture", "strategy",
    "communication", "presentation", "leadership", "mentor", "collaboration", "cross-functional",
    "writing", "editing", "seo", "sem", "content", "campaign", "brand", "social", "email",
    "marketing", "growth", "acquisition", "crm", "salesforce", "hubspot", "outbound",
    "quota", "account", "client", "customer", "support", "success", "escalation",
    "design", "typography", "layout", "accessibility", "responsive", "interaction",
    "clinical", "patient", "diagnosis", "treatment", "emr", "hipaa", "nursing", "care",
    "curriculum", "lesson", "instruction", "assessment", "student", "classroom", "teaching",
    "accounting", "reconciliation", "gaap", "ifrs", "tax", "ledger", "invoice", "billing",
    "translation", "bilingual", "spanish", "french", "mandarin", "german", "japanese",
];

/// Role-specific keyword banks.
const ROLE_BANKS: &[(&str, &[&str])] = &[
    ("software engineer", &[
        "python", "java", "javascript", "typescript", "c++", "golang", "rust", "react", "node",
        "django", "flask", "spring", "api", "rest", "graphql", "microservice", "docker",
        "kubernetes", "aws", "azure", "gcp", "terraform", "git", "jenkins", "testing",
        "pytest", "jest", "junit", "agile", "scrum", "linux", "bash", "sql", "mongodb", "redis",
        "kafka", "system", "design", "algorithm", "debugging", "performance", "security",
    ]),
    ("data scientist", &[
        "python", "sql", "pandas", "numpy", "scikit", "tensorflow", "pytorch", "machine",
        "learning", "deep", "nlp", "regression", "classification", "clustering",
        "statistics", "statistical", "experiment", "tableau", "power", "bi", "excel",
        "forecasting", "modeling", "algorithm", "feature", "pipeline", "airflow", "spark",
        "data", "analysis", "analytical", "visualization", "causal", "hypothesis", "dashboard",
    ]),
    ("product manager", &[
        "roadmap", "backlog", "prioritization", "stakeholder", "discovery", "user", "research",
        "wireframe", "prototype", "okr", "kpi", "prd", "requirement", "sprint", "launch",
        "adoption", "retention", "churn", "funnel", "conversion", "pricing", "b2b", "b2c",
        "saas", "competitive", "positioning", "strategy", "agile", "scrum", "figma", "analytics",
        "sql", "testing", "cross-functional", "communication", "leadership",
    ]),
    ("marketing manager", &[
        "campaign", "brand", "seo", "sem", "content", "social", "email", "marketing", "growth",
        "acquisition", "conversion", "funnel", "crm", "salesforce", "hubspot", "budget",
        "analytics", "tableau", "copywriting", "market", "research", "segmentation", "positioning",
        "retention", "churn", "roi", "kpi", "dashboard", "strategy", "creative", "testing",
    ]),
    ("sales manager", &[
        "quota", "pipeline", "outbound", "inbound", "account", "client", "crm", "salesforce",
        "hubspot", "negotiation", "contract", "forecast", "revenue", "growth", "b2b", "saas",
        "closing", "prospecting", "onboarding", "customer", "success",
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
        "excel", "sap", "quickbooks", "netsuite", "variance", "balance", "sheet",
    ]),
    ("designer", &[
        "figma", "sketch", "adobe", "photoshop", "illustrator", "indesign", "typography",
        "layout", "responsive", "accessibility", "interaction", "wireframe", "prototype",
        "design", "system", "brand", "identity", "user", "research", "usability", "portfolio",
    ]),
    ("project manager", &[
        "pmp", "agile", "scrum", "kanban", "jira", "roadmap", "stakeholder", "scope", "risk",
        "budget", "schedule", "milestone", "deliverable", "cross-functional", "requirement",
        "forecast", "vendor", "status", "reporting", "leadership", "communication",
    ]),
];

fn detect_role(resume: &str, job: &str) -> Option<&'static str> {
    let hay = format!("{} {}", resume.to_lowercase(), job.to_lowercase());
    let mut best: Option<(&'static str, usize)> = None;
    for (role, _) in ROLE_BANKS {
        let aliases: Vec<&str> = match *role {
            "software engineer" => vec!["software engineer", "software developer", "backend engineer", "frontend engineer", "full stack", "fullstack engineer"],
            "data scientist" => vec!["data scientist", "machine learning engineer", "ml engineer", "data engineer", "analytics engineer"],
            "product manager" => vec!["product manager", "product owner", "program manager", "technical product"],
            "marketing manager" => vec!["marketing manager", "marketing lead", "growth manager", "brand manager", "content marketing"],
            "sales manager" => vec!["sales manager", "account executive", "sales lead", "business development", "account manager"],
            "nurse" => vec!["nurse", "registered nurse", "nursing", "clinical"],
            "teacher" => vec!["teacher", "instructor", "educator", "professor", "teaching"],
            "accountant" => vec!["accountant", "accounting manager", "controller", "finance manager"],
            "designer" => vec!["designer", "ux designer", "ui designer", "product designer", "visual designer"],
            "project manager" => vec!["project manager", "program manager", "delivery manager", "scrum master"],
            _ => vec![*role],
        };
        for a in aliases {
            if let Some(idx) = hay.find(a) {
                let score = 10_000 - idx.min(9_999);
                if best.map(|(_, s)| score > s).unwrap_or(true) {
                    best = Some((*role, score));
                }
            }
        }
    }
    best.map(|(r, _)| r)
}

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

    let mut seen = std::collections::HashSet::new();
    let mut weighted: Vec<(String, u32)> = Vec::new();
    for t in job_tokens {
        if seen.insert(t.clone()) {
            let w = keyword_weight(&t, role);
            weighted.push((t, w));
        }
    }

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

    missing_all.sort_by(|a, b| b.1.cmp(&a.1));
    matched_all.sort_by(|a, b| b.1.cmp(&a.1));
    let missing: Vec<String> = missing_all.into_iter().map(|(t, _)| t).take(10).collect();
    let matched: Vec<String> = matched_all.into_iter().map(|(t, _)| t).take(12).collect();

    let relevancy = if total_w == 0 {
        0u32
    } else {
        ((matched_w as f64 / total_w as f64) * 100.0).round() as u32
    };

    JobTarget { applied: true, relevancy, matched, missing, title_match: None }
}

// ---------------------------------------------------------------- scoring

pub fn score_resume(text: &str, job_description: &str, meta: DocMeta) -> ScoreResponse {
    // The document model joins wrapped bullet lines and finds sections, so a
    // bullet that runs onto a second line is still one bullet.
    let doc = crate::doc::parse(text, meta.format);
    let lines: Vec<String> = doc.lines.clone();
    // Every check reads the repaired document, not the raw upload. PDF text
    // extraction can leave spaces inside words, dates and numbers, and those
    // artefacts used to hide roles, dates, years and keywords.
    let cleaned = lines.join("\n");
    let body = cleaned.to_lowercase();
    let word_count = words(&cleaned).len();
    let bullets = doc.bullets.clone();
    let roles = doc.roles.clone();
    let level = detect_level(&cleaned);
    let years = years_experience(&cleaned);
    let has_job = job_description.chars().count() >= 60;

    let impact = vec![
        check_quantified(&bullets),
        check_strong_verb(&bullets),
        check_weak_phrases(&bullets),
        check_action_how_result(&bullets),
        check_verb_repetition(&bullets),
        check_recent_metrics(&roles, &bullets),
        check_repeated_words(&bullets),
    ];

    let brevity = vec![
        check_length(word_count, &level),
        check_bullet_length(&bullets),
        check_bullets_per_role(&roles, &bullets),
        check_total_bullets(&bullets, &level),
        check_summary(&lines, &cleaned),
        check_pronouns(&body),
        check_buzzwords(&body),
        check_filler(&body),
        check_spelling(&cleaned),
        check_spelling_style(&cleaned),
        check_tense(&roles),
        check_passive(&bullets),
        check_punctuation(&bullets),
    ];

    let ats = vec![
        check_contact(&lines, &body),
        check_headings(&lines),
        check_layout(&lines, &meta),
        check_hidden_text(&cleaned, &bullets),
        check_file_format(&meta, word_count),
        check_section_order(&lines, years),
        check_date_formats(&lines),
        check_personal_details(&lines, &cleaned),
        check_special_chars(&cleaned),
        check_header_footer(&meta),
    ];

    let competency = vec![
        check_leadership(&body),
        check_teamwork(&body),
        check_analytical(&body),
        check_communication(&body),
        check_initiative(&body),
        check_progression(&cleaned, &lines, &roles),
        check_gaps(&lines),
    ];

    let jt = if has_job {
        Some(keyword_target(&cleaned, job_description))
    } else {
        None
    };

    let (job_checks, title) = if let Some(jt) = &jt {
        let (title_check, title) = check_title_match(job_description, &body);
        let job = vec![
            check_must_have_skills(jt),
            check_exact_wording(&body, &job_description.to_lowercase()),
            title_check,
            check_degree_years(job_description, &cleaned),
            check_related_terms(jt, &body),
            check_skills_in_experience(jt, &bullets),
            check_required_focus(job_description, &cleaned),
        ];
        (Some(job), title)
    } else {
        (None, None)
    };

    // Group weights are for display. The score is the weighted mean of the
    // individual checks (see CHECK_WEIGHTS), so a missing job description just
    // removes the job-match checks and the rest re-normalise on their own.
    let (w_impact, w_ats, w_brevity, w_competency) = (30u32, 20u32, 15u32, 10u32);

    let mut categories = vec![
        category("impact", "Impact", w_impact, impact),
        category("brevity", "Brevity & style", w_brevity, brevity),
        category("ats", "ATS readability", w_ats, ats),
        category("competency", "Competency & progression", w_competency, competency),
    ];
    if let Some(job) = job_checks {
        let job_cat = category("job-match", "Job match", 25, job);
        categories.insert(1, job_cat);
    }

    let score = overall_score(&categories).round() as u32;

    let line_items: Vec<LineItem> = bullets.iter().map(|b| analyze_line(b)).collect();

    let checks_total: usize = categories.iter().map(|c| c.checks.len()).sum();
    let checks_passed: usize = categories.iter().flat_map(|c| &c.checks).filter(|c| c.passed).count();

    let job_target = jt.map(|mut j| {
        j.title_match = title;
        j
    });

    let mut response = ScoreResponse {
        score,
        grade: grade_label(score).to_string(),
        summary: Summary {
            mode: if has_job { "job".into() } else { "regular".into() },
            checks_total,
            checks_passed,
            strong_lines: line_items.iter().filter(|l| l.status == "strong").count(),
            fix_lines: line_items.iter().filter(|l| l.status == "fix").count(),
            word_count,
            bullet_count: bullets.len(),
            level: level.label.to_string(),
            words_range: format!("{}–{}", level.min_words, level.max_words),
            years_experience: years,
            job_description_applied: has_job,
        },
        categories,
        lines: line_items,
        job_target,
        warnings: doc.warnings.clone(),
        ai_impact: None,
        agent_available: crate::agent::agent_configured(),
        agent_note: None,
    };
    apply_cap(&mut response);
    response
}

/// Recompute every group score and the overall score after a check was added.
fn recompute(resp: &mut ScoreResponse) {
    for c in resp.categories.iter_mut() {
        for k in c.checks.iter_mut() {
            k.weight = check_weight(k.id);
            k.score = if k.max == 0 {
                0.0
            } else {
                ((k.earned / k.max as f64) * 10.0 * 10.0).round() / 10.0
            };
        }
        c.score = category_score(&c.checks);
    }
    resp.score = overall_score(&resp.categories).round() as u32;
    resp.grade = grade_label(resp.score).to_string();
    apply_cap(resp);
    resp.summary.checks_total = resp.categories.iter().map(|c| c.checks.len()).sum();
    resp.summary.checks_passed = resp
        .categories
        .iter()
        .flat_map(|c| &c.checks)
        .filter(|c| c.passed)
        .count();
}

/// Add the AI verdicts as checks, so the same weighted model applies to them.
/// `impact_mean` and `job_mean` are on the 0–10 scale.
pub fn apply_ai(
    resp: &mut ScoreResponse,
    impact_mean: f64,
    impact_note: String,
    job: Option<(f64, String)>,
) {
    if let Some(cat) = resp.categories.iter_mut().find(|c| c.key == "impact") {
        cat.checks.retain(|c| c.id != "ai-impact");
        cat.checks.push(graded(
            "ai-impact",
            "AI impact review",
            impact_note,
            impact_mean / 10.0,
            10,
        ));
    }
    if let Some((mean, note)) = job {
        if let Some(cat) = resp.categories.iter_mut().find(|c| c.key == "job-match") {
            cat.checks.retain(|c| c.id != "ai-job-match");
            cat.checks.push(graded("ai-job-match", "AI job match", note, mean / 10.0, 10));
        }
    }
    resp.ai_impact = Some(impact_mean);
    recompute(resp);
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
    if !is_power_verb(&first_word(bullet)) && !reasons.iter().any(|r| r.contains("weak phrase")) {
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
    if n_words > 30 {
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
