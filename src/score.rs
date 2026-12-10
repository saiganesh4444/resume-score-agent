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
use std::collections::HashMap;

// ---------------------------------------------------------------- models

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
}

impl Default for DocMeta {
    fn default() -> Self {
        DocMeta { format: "txt", has_tables: false, has_images: false }
    }
}

// ---------------------------------------------------------------- regexes

static EMAIL_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\w.+-]+@[\w-]+\.[\w.-]+").unwrap());
static PHONE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\+?\d[\d\s().-]{7,}\d").unwrap());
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
static UNNECESSARY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?im)^\s*(references(\s+available(\s+upon\s+request)?)?|objective|hobbies|interests|personal\s+statement)\s*:?\s*$").unwrap()
});
static BULLET_MARKER_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\s*[•·▪●‣*\-–—]\s+").unwrap());
static YEARS_REQ_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)(\d{1,2})\s*\+?\s*(?:-|to|–)?\s*(\d{1,2})?\s*years?").unwrap());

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

fn count_hits(hay: &str, needles: &[&str]) -> usize {
    needles.iter().filter(|n| hay.contains(**n)).count()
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
            if t.starts_with(c) && t.len() - c.len() <= 4 {
                best = best.max(0.7);
            }
        }
    }
    best
}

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
                && !DATE_RANGE_RE.is_match(l)
                && !LINKEDIN_RE.is_match(l)
                && !EMAIL_RE.is_match(l)
                && !UNNECESSARY_RE.is_match(l)
        })
        .collect()
}

/// Group bullets under their role (a role starts at a date-range line).
fn role_bullet_groups(lines: &[String]) -> Vec<Vec<String>> {
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut current: Option<Vec<String>> = None;

    for l in lines {
        let role_header = DATE_RANGE_RE.is_match(l) || (l.contains('|') && YEAR_RE.is_match(l));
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

fn years_experience(text: &str) -> usize {
    let lower = text.to_lowercase();
    let present = lower.contains("present") || lower.contains("current");
    let now = 2026i32;
    let mut min: Option<i32> = None;
    let mut max: Option<i32> = None;
    for m in YEAR_RE.find_iter(text) {
        if let Ok(y) = m.as_str().parse::<i32>() {
            if (1980..=now).contains(&y) {
                min = Some(min.map_or(y, |v: i32| v.min(y)));
                max = Some(max.map_or(y, |v: i32| v.max(y)));
            }
        }
    }
    let top = if present { now } else { max.unwrap_or(now) };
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
    let ratio = 1.0 - hits.len() as f64 * 0.25;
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

/// Progression: promotions, growing scope, a clear timeline.
fn check_progression(text: &str, lines: &[String], roles: &[Vec<String>]) -> Check {
    let lower = text.to_lowercase();
    let dated_roles = lines
        .iter()
        .filter(|l| DATE_RANGE_RE.is_match(l) || (l.contains('|') && YEAR_RE.is_match(l)))
        .count();
    let promotion = lower.contains("promoted") || lower.contains("promotion")
        || lower.contains("grew into") || lower.contains("advanced to");
    let scope = lower.contains("grew from") || lower.contains("expanded")
        || lower.contains("scaled from") || lower.contains("increased scope");
    let multi_role = roles.len() >= 2;

    let mut score = 0.0;
    let mut notes = Vec::new();
    if multi_role || dated_roles >= 2 {
        score += 0.4;
        notes.push(format!("{dated_roles} dated role(s) detected"));
    } else {
        notes.push("single role — add the full timeline".into());
    }
    if promotion {
        score += 0.3;
        notes.push("promotion signal found".into());
    }
    if scope {
        score += 0.3;
        notes.push("growing scope found".into());
    }
    if !promotion && !scope {
        notes.push("add a promotion or growing-scope signal".into());
    }
    graded("progression", "Progression", notes.join(" · "), score, 6)
}

// ==================================================== BREVITY & STYLE

/// Length: one page unless extensive experience or an advanced degree.
fn check_length(word_count: usize, level: &Level) -> Check {
    let ratio = range_ratio(word_count, level.min_words, level.max_words);
    let detail = if word_count < level.min_words {
        format!("{word_count} words — below {}-{} for a {} resume", level.min_words, level.max_words, level.label)
    } else if word_count > level.max_words {
        format!("{word_count} words — above {}-{} for a {} resume", level.min_words, level.max_words, level.label)
    } else {
        format!("{word_count} words — inside {}-{} for a {} resume", level.min_words, level.max_words, level.label)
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

/// Personal pronouns and filler ("team player", "hard-working").
fn check_pronouns_filler(body: &str) -> Check {
    let pronouns = FIRST_PERSON_RE.find_iter(body).count();
    let filler = count_hits(body, BUZZWORDS);
    let ratio = 1.0 - pronouns as f64 * 0.12 - filler as f64 * 0.2;
    let detail = match (pronouns, filler) {
        (0, 0) => "no pronouns or filler branding".to_string(),
        (p, 0) => format!("{p} first-person pronoun(s) — drop 'I/my/our'"),
        (0, f) => format!("{f} filler phrase(s) like 'team player'/'hard-working' — replace with proof"),
        (p, f) => format!("{p} pronoun(s) and {f} filler phrase(s) — replace both with evidence"),
    };
    graded("pronouns-filler", "No pronouns or filler", detail, ratio, 6)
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

fn check_contact(lines: &[String], body: &str) -> Check {
    let email = EMAIL_RE.is_match(body);
    let phone = has_phone(body);
    let lower = body.to_lowercase();
    let location = lower.contains(", ca") || lower.contains(", ny") || lower.contains(", tx")
        || lower.contains(", wa") || lower.contains(", il") || lower.contains(", ma")
        || lower.contains("remote") || lower.contains("united states") || lower.contains("usa");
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
    let lines: Vec<String> = text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    let body = text.to_lowercase();
    let word_count = words(text).len();
    let bullets = extract_bullets(&lines);
    let roles = role_bullet_groups(&lines);
    let level = detect_level(text);
    let years = years_experience(text);
    let has_job = job_description.chars().count() >= 60;

    let impact = vec![
        check_quantified(&bullets),
        check_strong_verb(&bullets),
        check_weak_phrases(&bullets),
        check_action_how_result(&bullets),
        check_verb_repetition(&bullets),
    ];

    let brevity = vec![
        check_length(word_count, &level),
        check_bullet_length(&bullets),
        check_bullets_per_role(&roles, &bullets),
        check_summary(&lines, text),
        check_pronouns_filler(&body),
        check_spelling(text),
        check_tense(&roles),
    ];

    let ats = vec![
        check_contact(&lines, &body),
        check_headings(&lines),
        check_layout(&lines, &meta),
        check_hidden_text(text, &bullets),
        check_file_format(&meta, word_count),
    ];

    let competency = vec![
        check_leadership(&body),
        check_teamwork(&body),
        check_analytical(&body),
        check_progression(text, &lines, &roles),
    ];

    let jt = if has_job {
        Some(keyword_target(text, job_description))
    } else {
        None
    };

    let (job_checks, title) = if let Some(jt) = &jt {
        let (title_check, title) = check_title_match(job_description, &body);
        let job = vec![
            check_must_have_skills(jt),
            check_exact_wording(&body, &job_description.to_lowercase()),
            title_check,
            check_degree_years(job_description, text),
            check_related_terms(jt, &body),
        ];
        (Some(job), title)
    } else {
        (None, None)
    };

    // Weights. Without a job description the 25 job-match points are spread
    // proportionally across Impact/ATS/Brevity/Competency (30/20/15/10 → 40/27/20/13).
    let (w_impact, w_ats, w_brevity, w_competency) = if has_job {
        (30u32, 20u32, 15u32, 10u32)
    } else {
        (40u32, 27u32, 20u32, 13u32)
    };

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

    let score = categories
        .iter()
        .map(|c| c.score as f64 * c.weight as f64)
        .sum::<f64>()
        / 100.0;
    let score = score.round() as u32;

    let line_items: Vec<LineItem> = bullets.iter().map(|b| analyze_line(b)).collect();

    let checks_total: usize = categories.iter().map(|c| c.checks.len()).sum();
    let checks_passed: usize = categories.iter().flat_map(|c| &c.checks).filter(|c| c.passed).count();

    let job_target = jt.map(|mut j| {
        j.title_match = title;
        j
    });

    ScoreResponse {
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
