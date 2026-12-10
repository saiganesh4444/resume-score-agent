# ResumeScore — Resume Score Agent

A Resume Worded-style resume score checker in **Rust**. It has two parts:

1. **A deterministic rules engine** for the checks that can be measured exactly:
   format, ATS parsing, length, spelling, dates, keyword coverage.
2. **An optional AI judge** for the checks that need meaning: whether a bullet
   shows real impact, and whether the resume answers the job posting.

The same input always gives the same score, because AI answers are cached by
hash of (model, prompt version, text).

## How the score is calculated

Resume Worded's help centre says every check is scored **0–10** and the overall
score is a **weighted mean of the checks** — not of big groups. This engine
follows that model:

- every check returns a score from 0 to 10, with partial credit (7.4/10, not
  just pass or fail);
- each check has an **importance weight** in one table (`CHECK_WEIGHTS` in
  `src/score.rs`), so a missing email costs more than a stray double space;
- the overall score is `weighted mean of checks × 10`, so a perfect resume is
  100;
- group scores (Impact, Job match, ATS, Brevity & style, Competency) use the same
  0–10 scale and the same weighting.

### Grades

| Score | Grade | Meaning |
|---|---|---|
| 95–100 | Ideal | interview-ready |
| 88–94 | Strong | a few targeted fixes |
| 80–87 | Good | sound, one weak area |
| 65–79 | Good start | real gaps to close |
| 40–64 | Needs work | several basics missing |
| under 40 | Rebuild needed | start again from the structure |

**The score is capped by the evidence.** A cap stops a clean file from getting a
high grade it did not earn:

- early career (junior level, under two years of work) — the score stops at 89;
- a critical check under 7/10 (`quantified`, `recent-metrics`, `action-how`,
  `progression`, `length`, `contact`, `headings`) — the score stops at 89;
- a critical check under 5/10 — the score stops at 79.

The report shows the cap and the check that caused it in the warning line.
Without a job description the job-match checks are simply absent and the
remaining checks re-normalise on their own.

### The checks

| Group | What it checks |
|---|---|
| Impact | quantified results overall and in the most recent role, power-verb first word, weak duty phrases, action + how + result structure, repeated opening verbs, repeated wording, **AI impact review** |
| Job match | must-have skills, exact posting wording, job-title match, degree/years, synonym map (`JS`↔`JavaScript`), skills shown in experience bullets, required-vs-preferred coverage, **AI job match** |
| ATS readability | plain-text contact info, standard headings, single-column layout (tables/images/text boxes detected from the file), hidden-text/stuffing, parseable format, section order, date-format consistency, personal details, icon/emoji symbols, contact in a DOCX header/footer |
| Brevity & style | seniority-aware length and page estimate, 10–25 word bullets, 3–6 bullets per role, total bullet count, summary, pronouns, buzzwords/clichés, filler, spelling, US/UK consistency, tense, passive voice, punctuation |
| Competency & progression | leadership, teamwork, analytical, communication, initiative/ownership, promotions/growing scope/timeline, unexplained employment gaps |

## Accurate parsing

Raw text from a PDF is not a resume. It is a set of lines, and a bullet that
wraps onto the next line becomes two bullets. That broke most checks before, so
the parser now builds a document model (`src/doc.rs`):

- **DOCX**: read paragraph by paragraph. Word list numbering (`w:numPr`) becomes
  `•`, tabs and line breaks are kept, so bullets survive.
- **PDF**: read the text, then re-join wrapped lines. A line is joined when it
  starts lowercase, starts with a connector word, starts with a number, or
  breaks a hyphenated word. Two bullets are never joined just because the first
  one is long.
- **PDF spacing repair**: `pdf-extract` often returns `Nov 2 0 2 5` or `Ma y
  2026`. A safe repair pass joins digits, a leading single letter and a trailing
  single letter, so dates, phone numbers, metrics and roles are found. It never
  joins real words such as "for a team".
- **Work years** come from dated roles only. A graduation year no longer counts
  as work experience, so the length band and the section order stay correct.
- **Sections, roles, bullets**: headings are found by keyword, by ALL-CAPS
  short label, or by shape; dated role lines split the bullets into roles.
- **Honest warnings**: if a PDF has no bullet characters or a file yields very
  little text, the report says the layout may be misread and asks for a DOCX
  instead of inventing points.

## AI judge (optional)

```powershell
# resume-score-agent\.env  (gitignored)
RESUME_AGENT_API_KEY=sk-...
RESUME_AGENT_MODEL=gpt-4o-mini          # optional
OPENAI_BASE_URL=https://api.openai.com/v1   # any OpenAI-compatible endpoint
```

- **Impact**: the bullets are sent once; the model returns a 0–10 impact score,
  a short reason, and a safe rewrite for each bullet.
- **Job match**: the model extracts required and preferred qualifications and
  looks for evidence in the resume. Required counts more than preferred.
- **Guardrails**: temperature 0; the rewrite is dropped if it contains a number
  that is not in the original bullet; answers are cached in `.cache/ai-cache.json`
  so the same resume scores the same every run.
- **No key**: the app runs rules-only, says so in the report, and still gives
  every line a rewrite from the local rules agent.

Without a key the app is 100% local, free and instant.

## Run

```powershell
.\build.ps1                # build (MSVC toolchain + xwin SDK, no admin needed)
.\build.ps1 --run          # build and start the server
.\build.ps1 --test         # run the test suite
# → http://127.0.0.1:3000
```

`build.ps1` imports `vcvars64.bat` from VS Build Tools and points `LIB`/`INCLUDE`
at the xwin-splatted Windows SDK + CRT at `C:\Users\saiga\.xwin\splat`, so it works
without a full Visual Studio or Windows SDK install. The `target/` dir is kept off
OneDrive (`C:\Users\saiga\.build-cache\...`) because sync locks break build scripts.

If port 3000 is taken, set `BIND_ADDR`:

```powershell
$env:BIND_ADDR = "127.0.0.1:3011"; .\build-cache\...\resume-score-agent.exe
```

## Features

- **Drag & drop upload** — PDF, DOCX or TXT (max 5 MB), or paste text
- **Two scoring modes** — score the resume on its own, or paste a job
  description for a job-matched score with matched and missing keywords
- **Line-by-line review** — every bullet flagged ✓ strong / ⚑ fix, with the
  reason, a suggestion and a rewrite
- **Job targeting** — role-specific keyword banks (software engineer, data
  scientist, product manager, marketing, sales, nurse, teacher, accountant,
  designer, project manager) weight the terms a screener for that role filters on
- **Print/export** the report from the browser
- **Your progress** — score history in browser localStorage, never uploaded

## Architecture

```
src/lib.rs     module entry point, used by the binary and the tests
src/main.rs    axum server: POST /api/score (multipart) + static frontend
src/parse.rs   PDF and DOCX text extraction (DOCX paragraph-aware)
src/doc.rs     document model: merged lines, sections, roles, bullets
src/score.rs   rules engine: 44 checks, weights, line analysis, keywords
src/ai.rs      optional AI judge (impact + job match) with a hash cache
src/agent.rs   OpenAI-compatible rewrite agent (rules-only fallback)
static/        drag-and-drop frontend, scanning animation, score report
```

## Tests

`.\build.ps1 --test` runs the parser and scoring tests:

- `tests/parse.rs` — wrapped bullets join, bullets group under their role,
  headings are found, a role header needs a date, the PDF fixture parses.
- `tests/score.rs` — the score is deterministic; adding a metric never lowers
  impact; a duty list scores under 60; a strong fixture reaches 85+; an intern
  resume stays under 90 with the cap explained; a required
  job skill raises the score; every group and check stays on the 0–10 scale.

`test-resume.txt`, `test-resume.pdf`, `test-resume.docx` and `test-job.txt` are
API fixtures. `test.ps1` checks the running server.

```powershell
# resume-only score
curl.exe -X POST http://127.0.0.1:3000/api/score -F "file=@test-resume.pdf" -F "mode=regular"

# compare against a posting
curl.exe -X POST http://127.0.0.1:3000/api/score -F "file=@test-resume.pdf" -F "mode=job" -F "job_description=@test-job.txt"
```

## Only resumes are scored

Before scoring, the app checks the text. It refuses a file that has no resume
section headings, and it refuses a research paper, invoice, legal document or
certificate. The page then shows the reason under the upload box, in place of a
score. This stops a wrong file from getting a high grade.

## Accuracy limit

The weights and thresholds follow Resume Worded's **published** method, not its
private implementation, and there is no set of real Resume Worded reports to
compare against. The score is consistent and every check is explainable, but it
is not a copy of their number.

Privacy: uploads are parsed in memory (PDF staging file is deleted immediately);
nothing is sent anywhere unless you configure an AI API key.
