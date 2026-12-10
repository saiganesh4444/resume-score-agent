//! Rewrite agent — two modes, neither requiring a paid API:
//!
//! 1. **Local rules agent** (always available, zero config): deterministic
//!    transformations that repair the exact issues the scorer flags — strips
//!    first-person, replaces weak openers with power verbs, drops vague scope
//!    words, and forces an action-verb opening. Never invents metrics.
//! 2. **Model agent** (optional): any OpenAI-compatible `/chat/completions`
//!    endpoint — a cloud key, or a local Ollama/GGUF server pointed at by
//!    `OPENAI_BASE_URL` (e.g. `http://127.0.0.1:11434/v1`, no key required).
//!
//! The model agent is tried first when configured; otherwise the local agent
//! produces the rewrites, so the product never degrades to "suggestions only".

use crate::score::LineItem;
use serde::Deserialize;

pub fn agent_configured() -> bool {
    endpoint().is_some()
}

/// Cloud API key present, or a localhost endpoint configured (Ollama etc.).
pub fn endpoint() -> Option<(String, String, String)> {
    let base = base_url();
    let key = api_key();
    match key {
        Some(k) => Some((base, k, model())),
        None if is_local(&base) => Some((base, "ollama".into(), model())),
        None => None,
    }
}

fn is_local(base: &str) -> bool {
    let b = base.to_lowercase();
    b.contains("127.0.0.1") || b.contains("localhost") || b.contains("[::1]")
}

fn api_key() -> Option<String> {
    ["RESUME_AGENT_API_KEY", "OPENAI_API_KEY"]
        .iter()
        .find_map(|k| std::env::var(k).ok())
        .filter(|v| !v.trim().is_empty())
}

fn base_url() -> String {
    std::env::var("OPENAI_BASE_URL").unwrap_or_else(|_| "https://api.openai.com/v1".into())
}

fn model() -> String {
    std::env::var("RESUME_AGENT_MODEL").unwrap_or_else(|_| "gpt-4o-mini".into())
}

// ---------------------------------------------------------------- local agent

/// Weak opener → power-verb repair, ordered longest-first so
/// "responsible for managing" wins over "responsible for".
const OPENER_FIXES: &[(&str, &str)] = &[
    ("i was responsible for managing", "Managed"),
    ("i was responsible for", "Owned"),
    ("responsible for managing", "Managed"),
    ("responsible for coordinating", "Coordinated"),
    ("responsible for leading", "Led"),
    ("responsible for", "Owned"),
    ("in charge of", "Led"),
    ("helped the team with", "Delivered"),
    ("helped the team to", "Enabled"),
    ("helped with", "Supported"),
    ("helped to", "Enabled"),
    ("helped", "Supported"),
    ("worked on", "Built"),
    ("worked with", "Partnered with"),
    ("worked closely with", "Partnered with"),
    ("assisted with", "Supported"),
    ("assisting with", "Supported"),
    ("participated in", "Contributed to"),
    ("involved in", "Contributed to"),
    ("took care of", "Owned"),
    ("tasked with", "Delivered"),
    ("duties included", "Owned"),
    ("handled", "Owned"),
    ("familiar with", "Used"),
];

/// Vague scope words dropped outright — they add no information a screener
/// can act on ("various customer communications" → "customer communications").
const VAGUE_DROP: &[&str] = &["various ", "several ", "multiple ", "many ", "some ", "stuff ", "things "];

/// Leading first-person forms stripped before anything else.
const FIRST_PERSON: &[&str] = &["i was ", "i am ", "i ", "i've ", "my ", "we were ", "we ", "our "];

/// Sentence-style openers that are prose, not resume bullets. Rewriting them
/// would produce nonsense ("Owned Are hiring a Senior Product Manager…").
const PROSE_OPENERS: &[&str] = &[
    "are", "is", "was", "were", "will", "would", "have", "has", "had", "can", "could", "should",
    "must", "may", "might", "do", "does", "did", "the", "a", "an", "this", "that", "these",
    "those", "you", "we", "they", "it", "with", "and", "or", "to", "for", "in", "on", "at", "by",
    "as", "which", "who", "when", "where", "while", "including", "requirements",
    "responsibilities", "qualifications",
];

/// Fallback verb when a line needs an action-verb opening and none is present.
fn fallback_verb(text: &str) -> &'static str {
    let t = text.to_lowercase();
    if t.contains("report") {
        "Streamlined"
    } else if t.contains("team") || t.contains("cross-functional") {
        "Led"
    } else if t.contains("project") || t.contains("initiative") {
        "Delivered"
    } else if t.contains("customer") || t.contains("client") || t.contains("user") {
        "Supported"
    } else if t.contains("design") || t.contains("wireframe") {
        "Shaped"
    } else if t.contains("email") || t.contains("content") || t.contains("communicat") {
        "Delivered"
    } else if t.contains("data") || t.contains("analys") || t.contains("report") {
        "Analyzed"
    } else {
        "Owned"
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Deterministic repair of one flagged line. Returns `None` when the line is
/// already strong or when no truthful transformation applies.
pub fn local_rewrite(line: &LineItem) -> Option<String> {
    if line.status != "fix" {
        return None;
    }
    let mut s = line.text.trim().to_string();
    if s.is_empty() {
        return None;
    }

    // 1. strip leading first-person
    let low = s.to_lowercase();
    for p in FIRST_PERSON {
        if let Some(rest) = low.strip_prefix(p) {
            // only if the remainder starts at a word boundary of the original
            if s.len() >= rest.len() {
                s = s[s.len() - rest.len()..].trim_start().to_string();
                break;
            }
        }
    }

    // 2. repair weak openers (case-insensitive, start of line)
    let mut low2 = s.to_lowercase();
    for (weak, strong) in OPENER_FIXES {
        if let Some(rest) = low2.strip_prefix(weak) {
            let tail = s[s.len() - rest.len()..].trim_start();
            s = format!("{strong} {tail}");
            low2 = s.to_lowercase();
            break;
        }
    }

    // 3. drop vague scope words anywhere
    for v in VAGUE_DROP {
        if low2.contains(v) {
            // remove first occurrence only, preserving original casing spans
            if let Some(idx) = find_ci(&s, v) {
                s = format!("{}{}", &s[..idx], &s[idx + v.len()..]);
                low2 = s.to_lowercase();
            }
        }
    }

    s = s.trim().trim_end_matches(['.', ',', ';']).to_string();
    if s.is_empty() {
        return None;
    }

    // 4. guarantee an action-verb opening
    let first = s
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(|c: char| !c.is_alphabetic())
        .to_lowercase();
    let known_verb = crate::score::is_power_verb(&first);
    if !known_verb {
        if PROSE_OPENERS.contains(&first.as_str()) {
            return None; // prose paragraph, not a bullet — leave it to the report
        }
        let verb = fallback_verb(&s);
        // drop a dangling leading preposition so "Led with engineering…" reads right
        let trimmed = s
            .strip_prefix("with ")
            .or_else(|| s.strip_prefix("With "))
            .unwrap_or(&s);
        let tail = capitalize(trimmed);
        s = format!("{verb} {tail}");
    } else {
        s = capitalize(&s);
    }

    let s = s.trim().to_string();
    if s.is_empty() || s == line.text.trim() {
        return None;
    }
    // never fabricate metrics: if we removed content, keep it honest
    if s.split_whitespace().count() < 3 {
        return None;
    }
    Some(s)
}

fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let h = hay.to_lowercase();
    h.find(needle)
}

// ---------------------------------------------------------------- model agent

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    content: String,
}

/// Ask the model to rewrite every flagged line. Returns one string per input line
/// (empty string for lines that need no change), or `None` on any failure so the
/// caller falls back to the local rules agent.
pub async fn rewrite_fix_lines(resume_text: &str, lines: &[LineItem]) -> Option<Vec<String>> {
    let (base, key, model_name) = endpoint()?;
    let fix_indices: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.status == "fix")
        .map(|(i, _)| i)
        .collect();
    if fix_indices.is_empty() {
        return Some(Vec::new());
    }

    let flagged: Vec<String> = fix_indices
        .iter()
        .map(|&i| format!("{}: {}", i, lines[i].text))
        .collect();

    let prompt = format!(
        "You are a senior resume writer. Improve ONLY the flagged bullet points from this resume. \
         Keep them truthful to the original claims: strengthen the action verb, keep or add concrete \
         metrics only when the original implies them, remove filler and first-person language. \
         Return STRICT JSON: {{\"rewrites\": [\"...\", ...]}} with exactly {count} strings, in the \
         same order as the flagged list, each a single bullet line (no leading bullet marker, no \\n).\n\n\
         RESUME CONTEXT (truncated):\n{context}\n\nFLAGGED LINES:\n{flagged}",
        count = fix_indices.len(),
        context = truncate(resume_text, 3500),
        flagged = flagged.join("\n"),
    );

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(45))
        .build()
        .ok()?;

    let body = serde_json::json!({
        "model": model_name,
        "temperature": 0.3,
        "response_format": { "type": "json_object" },
        "messages": [
            { "role": "system", "content": "You rewrite resume bullets and reply with strict JSON only." },
            { "role": "user", "content": prompt }
        ]
    });

    let resp = client
        .post(format!("{}/chat/completions", base.trim_end_matches('/')))
        .bearer_auth(key)
        .json(&body)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json::<ChatResponse>()
        .await
        .ok()?;

    let content = resp.choices.first()?.message.content.clone();
    let parsed: serde_json::Value = serde_json::from_str(&content).ok()?;
    let rewrites = parsed.get("rewrites")?.as_array()?;

    let mut out = vec![String::new(); lines.len()];
    for (slot, idx) in fix_indices.iter().enumerate() {
        if let Some(text) = rewrites.get(slot).and_then(|v| v.as_str()) {
            out[*idx] = text.trim().to_string();
        }
    }
    Some(out)
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}…")
}
