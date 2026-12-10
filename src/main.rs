use axum::{
    extract::{DefaultBodyLimit, Multipart},
    http::{header::CONTENT_LENGTH, HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use resume_score_agent::{agent, ai, doc, parse, score};
use tower_http::services::ServeDir;

const MAX_UPLOAD_BYTES: usize = 5 * 1024 * 1024; // 5 MB

#[tokio::main]
async fn main() {
    load_env();
    let app = Router::new()
        .route("/api/health", get(|| async { "ok" }))
        .route("/api/score", post(score_handler))
        .fallback_service(ServeDir::new("static"))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES + 1024 * 1024));

    let addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".to_string());
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("cannot bind {addr}: {e}"));
    println!("Resume Score Agent listening on http://{addr}");
    if ai::configured() {
        println!("AI judge: enabled");
    } else {
        println!("AI judge: off (set RESUME_AGENT_API_KEY in .env to enable)");
    }
    axum::serve(listener, app).await.expect("server error");
}

/// Minimal `.env` loader: KEY=value lines, no dependency, existing env wins.
fn load_env() {
    let Ok(text) = std::fs::read_to_string(".env") else {
        return;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            let value = v.trim().trim_matches('"').trim_matches('\'');
            if !key.is_empty() && std::env::var(key).is_err() {
                std::env::set_var(key, value);
            }
        }
    }
}

fn bad_request(msg: impl Into<String>) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, msg.into())
}

const TOO_LARGE: &str = "file exceeds 5 MB — upload a smaller file";

async fn score_handler(
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Result<Json<score::ScoreResponse>, (StatusCode, String)> {
    // Refuse an oversized upload before reading it: the body limit error alone
    // reads as a generic "multipart" failure.
    if let Some(len) = headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
    {
        if len > MAX_UPLOAD_BYTES + 1024 * 1024 {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, TOO_LARGE.into()));
        }
    }
    let mut text = String::new();
    let mut meta = score::DocMeta::default();
    let mut job_description = String::new();
    let mut mode = String::new();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| {
            // A body over the limit used to surface as "multipart error".
            if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
                (
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "file exceeds 5 MB — upload a smaller file".to_string(),
                )
            } else {
                bad_request(format!("invalid upload: {e}"))
            }
        })?
    {
        let name = field.name().unwrap_or("").to_string();
        match name.as_str() {
            "file" => {
                let file_name = field.file_name().map(|s| s.to_string()).unwrap_or_default();
                let data = field.bytes().await.map_err(|e| {
                    let msg = e.to_string();
                    if e.status() == StatusCode::PAYLOAD_TOO_LARGE || msg.contains("length limit") {
                        (StatusCode::PAYLOAD_TOO_LARGE, TOO_LARGE.to_string())
                    } else {
                        bad_request(format!("could not read file: {msg}"))
                    }
                })?;
                if data.len() > MAX_UPLOAD_BYTES {
                    return Err((StatusCode::PAYLOAD_TOO_LARGE, TOO_LARGE.into()));
                }
                let parsed = parse::parse_document(&file_name, &data)
                    .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
                text = parsed.text;
                meta = parsed.meta;
            }
            "text" => {
                text = field
                    .text()
                    .await
                    .map_err(|e| bad_request(format!("could not read text: {e}")))?;
                meta = score::DocMeta::default();
            }
            "job_description" => {
                job_description = field
                    .text()
                    .await
                    .map_err(|e| bad_request(format!("could not read job description: {e}")))?;
            }
            "mode" => {
                mode = field
                    .text()
                    .await
                    .map_err(|e| bad_request(format!("could not read mode: {e}")))?;
            }
            _ => {}
        }
    }

    if text.trim().chars().count() < 40 {
        return Err(bad_request(
            "no resume content found — upload a PDF/DOCX or paste at least a few lines of text",
        ));
    }

    // Do not score a file that is not a resume. An article or an invoice used to
    // get a full score, because every check simply passed on what it found.
    if let Some(reason) = doc::resume_verdict(&text) {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, reason));
    }

    // Scoring mode:
    //   "regular" — score the resume on its own
    //   "job"     — compare against the pasted description (required)
    //   absent    — auto: use the description when it is substantial
    let mode = mode.trim().to_lowercase();
    if !mode.is_empty() && mode != "regular" && mode != "job" {
        return Err(bad_request("mode must be 'regular' or 'job'"));
    }
    let jd_len = job_description.trim().chars().count();
    let wants_job = match mode.as_str() {
        "regular" => false,
        "job" => true,
        _ => jd_len >= 60,
    };
    if wants_job && jd_len < 60 {
        return Err(bad_request(
            "paste a job description (at least a sentence) or choose resume-only scoring",
        ));
    }
    let job_for_scoring = if wants_job { job_description.trim() } else { "" };

    let mut response = score::score_resume(&text, job_for_scoring, meta);

    // AI judge: impact per bullet, and job match when a description is given.
    let document = doc::parse(&text, meta.format);
    let mut ai_note: Option<String> = None;
    if ai::configured() && !document.bullets.is_empty() {
        match ai::judge_impact(&document.bullets).await {
            Some(verdicts) => {
                let mut total = 0.0;
                let mut judged = 0.0;
                for (line, verdict) in response.lines.iter_mut().zip(verdicts.iter()) {
                    total += verdict.impact;
                    judged += 1.0;
                    if !verdict.reason.is_empty() {
                        line.reason = format!(
                            "{} · AI {:.1}/10: {}",
                            line.reason.trim_end_matches('.'),
                            verdict.impact,
                            verdict.reason
                        );
                    }
                    if verdict.impact < 6.0 {
                        line.status = "fix";
                    }
                    if let Some(rewrite) = &verdict.rewrite {
                        line.ai_rewrite = Some(rewrite.clone());
                    }
                }
                if judged > 0.0 {
                    let mean = total / judged;
                    let cleaned = document.lines.join("\n");
                    let job = if wants_job {
                        ai::judge_job(job_for_scoring, &cleaned, &document.bullets)
                            .await
                            .map(|j| {
                                let mut note = j.note.clone();
                                if !j.missing_required.is_empty() {
                                    note = format!(
                                        "{} Missing evidence: {}",
                                        note,
                                        j.missing_required.join(", ")
                                    );
                                }
                                (j.match_score, note)
                            })
                    } else {
                        None
                    };
                    let note = format!("mean {:.1}/10 across {} bullets", mean, judged as usize);
                    score::apply_ai(&mut response, mean, note, job);
                }
            }
            None => {
                ai_note = Some("AI judge did not answer — score is rules-only".into());
            }
        }
    }

    // Rewrite pass for lines the AI did not rewrite. Preferred: model agent.
    // Fallback: the deterministic local agent, which needs no API.
    let mut used_local = false;
    if agent::agent_configured() && response.lines.iter().any(|l| l.ai_rewrite.is_none() && l.status == "fix")
    {
        match agent::rewrite_fix_lines(&text, &response.lines).await {
            Some(rewrites) => {
                for (line, rewrite) in response.lines.iter_mut().zip(rewrites) {
                    if line.status == "fix" && !rewrite.is_empty() && line.ai_rewrite.is_none() {
                        line.ai_rewrite = Some(rewrite);
                    }
                }
            }
            None => {
                response.agent_note =
                    Some("model agent unreachable — local rewrite agent used".into());
                used_local = true;
            }
        }
    } else {
        used_local = true;
    }

    if used_local {
        for line in response.lines.iter_mut() {
            if line.status == "fix" && line.ai_rewrite.is_none() {
                line.ai_rewrite = agent::local_rewrite(line);
            }
        }
        if response.agent_note.is_none() {
            response.agent_note = Some(if response.ai_impact.is_some() {
                "AI impact review on · local rewrite agent".into()
            } else {
                "local rewrite agent (no API needed)".into()
            });
        }
    }
    if let Some(note) = ai_note {
        response.agent_note = Some(match response.agent_note {
            Some(existing) => format!("{existing}; {note}"),
            None => note,
        });
    }

    Ok(Json(response))
}
