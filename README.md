# ResumeScore — Resume Score Agent

A Resume Worded-style resume score checker built in **Rust** for performance:
a deterministic scoring engine (the same resume always gets the same score)
plus an **optional AI rewrite agent** that rewrites your flagged bullet points.

## Features

- **Drag & drop upload** — PDF, DOCX or TXT (max 5 MB), or paste text
- **Two scoring modes, chosen in the UI**:
  - **Score my resume** (regular) — rates the resume on its own; the job-match
    weight is redistributed across the other groups.
  - **Match a job description** — paste the posting and a 25-point job-match
    group is added (skills, exact wording, title, degree/years, synonyms).
- **0–100 weighted score** across 5 groups, **44 graded checks** (37 in
  resume-only mode) with partial credit (a check can earn `7/10` instead of a
  flat pass/fail):

  | Group | Weight | What it checks |
  |---|---|---|
  | Impact | 30 | quantified results overall and in the most recent role, power-verb first word, weak duty phrases, action + how + result structure, repeated opening verbs, repeated wording |
  | Job match | 25 | must-have skills (highest ATS weight), exact posting wording, job-title match, degree/years, synonym map (`JS`↔`JavaScript`), skills shown in experience bullets, required-vs-preferred coverage |
  | ATS readability | 20 | plain-text contact info, standard headings, single-column layout (tables/images/text boxes detected from the file), hidden-text/stuffing, parseable format, section order, date-format consistency, personal details, icon/emoji symbols, contact in a DOCX header/footer |
  | Brevity & style | 15 | seniority-aware length and page estimate, 10–25 word bullets, 3–6 bullets per role, total bullet count, summary, pronouns, buzzwords/clichés, filler, spelling, US/UK consistency, tense, passive voice, punctuation |
  | Competency & progression | 10 | leadership, teamwork, analytical, communication, initiative/ownership, promotions/growing scope/timeline, unexplained employment gaps |

  Without a job description the 25 job-match points are redistributed across the
  other groups proportionally (**40 / 27 / 20 / 13**), so every score is out of 100.
  The overall score is the weighted average of the group scores, so it moves
  smoothly and each fix shows exactly how many points it is worth.

### Researched against Resume Worded

Resume Worded's published methodology runs 30+ checks (up to ~40 by seniority)
across Impact, Brevity, Style and Structure/ATS, plus growth/leadership signals.
Its score guide says **85+ is good and 90+ is ideal**; its Targeted Resume
relevancy score weights **required qualifications above preferred skills** and
calls **80+ well matched**. This engine covers those properties:

| Resume Worded area | Properties implemented here |
|---|---|
| Impact | quantified results, recent-role metrics, strong action verbs, duty-phrase removal, action + how + result, verb repetition, repeated wording, tense consistency |
| Brevity | seniority-aware length/page estimate, bullet length, bullets per role, total bullet count, summary length |
| Style | buzzwords/clichés, passive voice, personal pronouns, filler, spelling, US/UK consistency, punctuation consistency, date consistency |
| Structure / ATS | contact info, standard headings, section order, single-column layout, tables/images, hidden text/stuffing, header/footer contact, icon/emoji risk, file format |
| Growth & leadership | leadership, teamwork, analytical, communication, initiative/ownership, progression, employment gaps |
| Targeted Resume | must-have skills, exact wording, title match, degree/years, synonyms, skills shown in experience, required-vs-preferred weighting |

Sources: [Resume Worded score guide](https://resumeworded.com/score-guide),
[CV fixer checks](https://resumeworded.com/cv-fixer),
[Resume Tailor](https://resumeworded.com/resume-tailor),
[how the score is calculated](https://help.resumeworded.com/article/33-how-is-my-score-calculated).

- **Line-by-line review** — every bullet flagged ✓ strong / ⚑ fix, with the named
  reason and a concrete suggestion
- **Rewrite agent with zero API** — every flagged line also gets a rewritten
  version produced by the **local rules agent** (strips first-person, replaces
  weak openers like "responsible for" with power verbs, drops vague scope words,
  forces an action-verb opening — never invents metrics). Configure a model
  agent (cloud key *or* a local Ollama/GGUF server) and it takes over instead.
- **Job targeting** (job-match mode) — paste a job description for a weighted
  relevancy score plus matched / missing keywords, required-vs-preferred
  coverage, and a check that matched skills appear in your experience bullets.
  **Role-specific keyword banks** (software engineer, data scientist, product
  manager, marketing, sales, nurse, teacher, accountant, designer, project
  manager) weight the terms a screener for that role actually filters on 3x,
  general skill vocabulary 2x, prose 1x.
- **Print/export** the report from the browser
- **Your progress** — score history chart stored locally in your browser
  (never uploaded), with best/first-run deltas like Resume Worded

## Run

```powershell
.\build.ps1            # MSVC toolchain + xwin SDK (no admin needed)
.\build.ps1 --run      # build and start the server
# → http://127.0.0.1:3000
```

`build.ps1` imports `vcvars64.bat` from VS Build Tools and points `LIB`/`INCLUDE`
at the xwin-splatted Windows SDK + CRT at `C:\Users\saiga\.xwin\splat`, so it works
without a full Visual Studio or Windows SDK install. The `target/` dir is kept off
OneDrive (`C:\Users\saiga\.build-cache\...`) because sync locks break build scripts.

## Enable the AI agent (optional)

```powershell
$env:RESUME_AGENT_API_KEY = "sk-..."        # or OPENAI_API_KEY
$env:RESUME_AGENT_MODEL   = "gpt-4o-mini"   # optional
$env:OPENAI_BASE_URL      = "https://api.openai.com/v1"  # any OpenAI-compatible endpoint
.\build.ps1 --run
```

Without a key the app is 100% local, free and instant — every score and
suggestion is computed by the deterministic engine.

## Architecture

```
src/main.rs    axum server: POST /api/score (multipart) + static frontend
src/parse.rs   PDF (pdf-extract) and DOCX (zip + XML) text extraction
src/score.rs   deterministic engine: 44 graded checks + line analysis + keywords
src/agent.rs   optional OpenAI-compatible rewrite agent (rules-only fallback)
static/        drag-and-drop frontend, scanning animation, score report
```

## Tests

`test-resume.txt`, `test-resume.pdf`, `test-resume.docx` and `test-job.txt`
are fixtures — all three resume formats must return the same score.
`test-bad.txt` is a negative fixture: it deliberately contains pronouns,
buzzwords, passive voice, mixed date formats, personal details and an
employment gap, and the suite asserts those checks fail. Set `mode=regular` or
`mode=job` explicitly (omit it and the API auto-detects):

```powershell
# resume-only score
curl.exe -X POST http://127.0.0.1:3000/api/score -F "file=@test-resume.pdf" -F "mode=regular"

# compare against a posting
curl.exe -X POST http://127.0.0.1:3000/api/score -F "file=@test-resume.pdf" -F "mode=job" -F "job_description=@test-job.txt"
```

Privacy: uploads are parsed in memory (PDF staging file is deleted immediately);
nothing is sent anywhere unless you configure an AI API key.
