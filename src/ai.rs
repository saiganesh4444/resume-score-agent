//! AI judge for the checks that need meaning, not just words.
//!
//! Rules are good at format, length, spelling and keyword coverage. They are
//! weak at judging whether a bullet shows real impact. This module sends the
//! bullets to any OpenAI-compatible chat endpoint (cloud key or a local
//! Ollama/llama.cpp server) and asks for a 0–10 impact score per bullet.
//!
//! Answers are cached on disk by hash of (model, prompt version, input), so the
//! same resume always gets the same score. Rewrites that invent a number which
//! is not in the original bullet are dropped.

use crate::agent;
use once_cell::sync::Lazy;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;

const PROMPT_VERSION: &str = "impact-2026-12";
const MAX_BULLETS: usize = 60;

static CACHE: Lazy<Mutex<Option<HashMap<String, String>>>> = Lazy::new(|| Mutex::new(None));
static CACHE_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

#[derive(Clone)]
pub struct BulletVerdict {
    pub impact: f64,
    pub reason: String,
    pub rewrite: Option<String>,
}

#[derive(Clone)]
pub struct JobVerdict {
    pub match_score: f64,
    pub note: String,
    pub missing_required: Vec<String>,
}

pub fn configured() -> bool {
    agent::endpoint().is_some()
}

fn hash(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn cache_path() -> std::path::PathBuf {
    std::path::Path::new(".cache").join("ai-cache.json")
}

fn cache_get(key: &str) -> Option<String> {
    let mut guard = CACHE.lock().ok()?;
    if guard.is_none() {
        let map: HashMap<String, String> = std::fs::read_to_string(cache_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        *guard = Some(map);
    }
    guard.as_ref()?.get(key).cloned()
}

fn cache_put(key: String, value: String) {
    let _guard = CACHE_LOCK.lock();
    let mut guard = match CACHE.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    let map = guard.get_or_insert_with(HashMap::new);
    map.insert(key, value);
    // Keep the cache small: a long-lived install should not grow a file forever.
    if map.len() > 500 {
        let extra: Vec<String> = map.keys().take(map.len() - 500).cloned().collect();
        for k in extra {
            map.remove(&k);
        }
    }
    if let Some(dir) = cache_path().parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(map) {
        let _ = std::fs::write(cache_path(), text);
    }
}

async fn chat(system: &str, user: &str, cache_key: &str) -> Option<String> {
    if let Some(hit) = cache_get(cache_key) {
        return Some(hit);
    }
    let (base, key, model) = agent::endpoint()?;
    let url = format!("{}/chat/completions", base.trim_end_matches('/'));
    let body = json!({
        "model": model,
        "temperature": 0,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ]
    });

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(90))
        .build()
        .ok()?;

    for attempt in 0..2 {
        let res = client
            .post(&url)
            .bearer_auth(&key)
            .json(&body)
            .send()
            .await;
        if let Ok(resp) = res {
            if let Ok(value) = resp.json::<Value>().await {
                if let Some(content) = value["choices"][0]["message"]["content"].as_str() {
                    let text = strip_fences(content);
                    cache_put(cache_key.to_string(), text.clone());
                    return Some(text);
                }
            }
        }
        if attempt == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        }
    }
    None
}

fn strip_fences(s: &str) -> String {
    let t = s.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).unwrap_or(t);
    let t = t.strip_suffix("```").unwrap_or(t);
    t.trim().to_string()
}

fn json_payload(s: &str) -> Option<Value> {
    let start = s.find('{')?;
    let end = s.rfind('}')?;
    if end <= start {
        return None;
    }
    serde_json::from_str(&s[start..=end]).ok()
}

/// Small numbers that a rewrite may share with the source without inventing.
fn numbers_in(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_ascii_digit())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect()
}

fn rewrite_is_safe(original: &str, rewrite: &str) -> bool {
    let source = numbers_in(original);
    numbers_in(rewrite).iter().all(|n| source.iter().any(|s| s == n))
}

const IMPACT_SYSTEM: &str = "You are a strict resume reviewer. You score resume bullets the way Resume Worded scores impact. \
A 10/10 bullet has a strong action verb, a specific scope, and a measurable result. A 5/10 bullet describes work but shows no outcome. \
A 1/10 bullet is a duty statement. Score only what the bullet proves; do not assume missing context. \
Return JSON only, no prose, no markdown. Format: {\"bullets\":[{\"i\":0,\"impact\":7,\"reason\":\"one short sentence\",\"rewrite\":\"improved bullet or empty string\"}]} \
The rewrite must keep the same facts, use past tense, and must not invent any number, company, tool or result. If you cannot improve it safely, use an empty string.";

pub async fn judge_impact(bullets: &[String]) -> Option<Vec<BulletVerdict>> {
    if !configured() || bullets.is_empty() {
        return None;
    }
    let set: Vec<&String> = bullets.iter().take(MAX_BULLETS).collect();
    let numbered: Vec<Value> = set
        .iter()
        .enumerate()
        .map(|(i, b)| json!({ "i": i, "text": b.chars().take(500).collect::<String>() }))
        .collect();
    let user = json!({ "bullets": numbered }).to_string();
    let key = hash(&format!("{PROMPT_VERSION}|impact|{user}"));
    let answer = chat(IMPACT_SYSTEM, &user, &key).await?;
    let value = json_payload(&answer)?;
    let arr = value.get("bullets")?.as_array()?;

    let mut out: Vec<BulletVerdict> = bullets
        .iter()
        .map(|_| BulletVerdict { impact: 5.0, reason: String::new(), rewrite: None })
        .collect();
    let mut seen = 0usize;
    for item in arr {
        let idx = item.get("i").and_then(|v| v.as_u64()).map(|v| v as usize);
        let Some(idx) = idx else { continue };
        if idx >= out.len() {
            continue;
        }
        seen += 1;
        let impact = item
            .get("impact")
            .and_then(|v| v.as_f64())
            .unwrap_or(5.0)
            .clamp(0.0, 10.0);
        let reason = item
            .get("reason")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let rewrite = item
            .get("rewrite")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let safe_rewrite = if rewrite.len() > 15
            && rewrite.to_lowercase() != bullets[idx].to_lowercase()
            && rewrite_is_safe(&bullets[idx], &rewrite)
        {
            Some(rewrite)
        } else {
            None
        };
        out[idx] = BulletVerdict { impact, reason, rewrite: safe_rewrite };
    }
    // The model did not answer for most bullets: treat the call as failed.
    if seen * 2 < out.len().min(MAX_BULLETS) {
        return None;
    }
    Some(out)
}

const JOB_SYSTEM: &str = "You are a recruiting screener. Compare the resume to the job description. \
Required qualifications matter far more than nice-to-haves. Score the match 0-10, where 10 means the resume gives evidence for every required qualification. \
Count only evidence that appears in the resume. Return JSON only: {\"match\":7,\"note\":\"one or two sentences\",\"missing_required\":[\"short term\"]}";

pub async fn judge_job(job: &str, resume: &str, bullets: &[String]) -> Option<JobVerdict> {
    if !configured() || job.trim().is_empty() {
        return None;
    }
    let evidence: String = bullets
        .iter()
        .take(MAX_BULLETS)
        .map(|b| format!("- {}", b.chars().take(300).collect::<String>()))
        .collect::<Vec<_>>()
        .join("\n");
    let user = format!(
        "JOB DESCRIPTION:\n{}\n\nRESUME EVIDENCE:\n{}\n\nRESUME TEXT (truncated):\n{}",
        job.chars().take(4000).collect::<String>(),
        evidence,
        resume.chars().take(6000).collect::<String>()
    );
    let key = hash(&format!("{PROMPT_VERSION}|job|{user}"));
    let answer = chat(JOB_SYSTEM, &user, &key).await?;
    let value = json_payload(&answer)?;
    let score = value
        .get("match")
        .and_then(|v| v.as_f64())
        .unwrap_or(5.0)
        .clamp(0.0, 10.0);
    let note = value
        .get("note")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let missing = value
        .get("missing_required")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.chars().take(60).collect::<String>())
                .take(8)
                .collect()
        })
        .unwrap_or_default();
    Some(JobVerdict { match_score: score, note, missing_required: missing })
}
