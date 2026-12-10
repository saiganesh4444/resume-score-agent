mod agent;
mod parse;
mod score;

use axum::{
    extract::{DefaultBodyLimit, Multipart},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use tower_http::services::ServeDir;

const MAX_UPLOAD_BYTES: usize = 5 * 1024 * 1024; // 5 MB

#[tokio::main]
async fn main() {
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
    axum::serve(listener, app).await.expect("server error");
}

fn bad_request(msg: impl Into<String>) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, msg.into())
}

async fn score_handler(mut multipart: Multipart) -> Result<Json<score::ScoreResponse>, (StatusCode, String)> {
    let mut text = String::new();
    let mut meta = score::DocMeta::default();
    let mut job_description = String::new();
    let mut mode = String::new();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| bad_request(format!("invalid multipart form: {e}")))?
    {
        let name = field.name().unwrap_or("").to_string();
        match name.as_str() {
            "file" => {
                let file_name = field.file_name().map(|s| s.to_string()).unwrap_or_default();
                let data = field
                    .bytes()
                    .await
                    .map_err(|e| bad_request(format!("could not read file: {e}")))?;
                if data.len() > MAX_UPLOAD_BYTES {
                    return Err((StatusCode::PAYLOAD_TOO_LARGE, "file exceeds 5 MB".into()));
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

    // Scoring mode:
    //   "regular" — score the resume on its own; job-match weight is redistributed
    //   "job"     — compare against the pasted description (required)
    //   absent    — auto: use the description when it is substantial (API default)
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

    // Rewrite pass. Preferred: model agent (cloud key or local Ollama endpoint).
    // Fallback: the deterministic local agent, which always runs — so every
    // flagged line gets a concrete rewritten version with no API at all.
    let mut used_local = false;
    if agent::agent_configured() {
        match agent::rewrite_fix_lines(&text, &response.lines).await {
            Some(rewrites) => {
                for (line, rewrite) in response.lines.iter_mut().zip(rewrites) {
                    if line.status == "fix" && !rewrite.is_empty() {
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
                let replacement = agent::local_rewrite(line);
                line.ai_rewrite = replacement;
            }
        }
        if response.agent_note.is_none() {
            response.agent_note = Some("local rewrite agent (no API needed)".into());
        }
    }

    Ok(Json(response))
}
