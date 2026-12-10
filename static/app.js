/* ResumeScore frontend: upload → scan → report */

const $ = (id) => document.getElementById(id);

const dropzone = $("dropzone");
const fileInput = $("file-input");
const scoreBtn = $("score-btn");
const formError = $("form-error");

let selectedFile = null;

/* ---------------- drag & drop ---------------- */
["dragenter", "dragover"].forEach((ev) =>
  dropzone.addEventListener(ev, (e) => {
    e.preventDefault();
    dropzone.classList.add("drag");
  })
);
["dragleave", "drop"].forEach((ev) =>
  dropzone.addEventListener(ev, (e) => {
    e.preventDefault();
    dropzone.classList.remove("drag");
  })
);
dropzone.addEventListener("drop", (e) => {
  const file = e.dataTransfer?.files?.[0];
  if (file) setFile(file);
});
dropzone.addEventListener("click", () => fileInput.click());
dropzone.addEventListener("keydown", (e) => {
  if (e.key === "Enter" || e.key === " ") fileInput.click();
});
$("browse").addEventListener("click", (e) => {
  e.stopPropagation();
  fileInput.click();
});
fileInput.addEventListener("change", () => {
  if (fileInput.files[0]) setFile(fileInput.files[0]);
});

function setFile(file) {
  const ok = /\.(pdf|docx|txt|md)$/i.test(file.name);
  if (!ok) return showError(`Unsupported file '${file.name}' — use PDF, DOCX or TXT.`);
  if (file.size > 5 * 1024 * 1024) return showError("File is larger than 5 MB.");
  selectedFile = file;
  showError("");
  dropzone.querySelector(".dz-main").textContent = file.name;
  dropzone.querySelector(".dz-sub").textContent = `${(file.size / 1024).toFixed(0)} KB · click to change`;
}

function showError(msg) {
  formError.hidden = !msg;
  formError.textContent = msg;
}

/* ---------------- scoring mode ---------------- */
let scoringMode = "regular";
const modeButtons = [...document.querySelectorAll(".mode-opt")];

function setMode(mode) {
  scoringMode = mode;
  modeButtons.forEach((b) => {
    const on = b.dataset.mode === mode;
    b.classList.toggle("active", on);
    b.setAttribute("aria-pressed", on ? "true" : "false");
  });
  $("jd-block").hidden = mode !== "job";
  showError("");
}
modeButtons.forEach((b) => b.addEventListener("click", () => setMode(b.dataset.mode)));

/* ---------------- submit ---------------- */
scoreBtn.addEventListener("click", submit);
document.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) submit();
});

async function submit() {
  const text = $("paste-text").value.trim();
  if (!selectedFile && text.length < 40) {
    return showError("Drop a file or paste your resume text first.");
  }
  const jd = $("job-desc").value.trim();
  if (scoringMode === "job" && jd.length < 60) {
    return showError(
      "Paste the job description (at least a sentence) — or switch to resume-only scoring."
    );
  }
  showError("");
  scoreBtn.disabled = true;

  const form = new FormData();
  if (selectedFile) form.append("file", selectedFile);
  if (text) form.append("text", text);
  form.append("mode", scoringMode);
  if (scoringMode === "job" && jd) form.append("job_description", jd);

  show("scanning");
  animateScan();

  try {
    const res = await fetch("/api/score", { method: "POST", body: form });
    if (!res.ok) {
      const detail = await res.text();
      throw new Error(detail || `server error ${res.status}`);
    }
    const data = await res.json();
    finishScan();
    render(data);
  } catch (err) {
    hide("scanning");
    show("drop");
    showError(err.message || "Something went wrong.");
  } finally {
    scoreBtn.disabled = false;
  }
}

/* ---------------- scanning animation ---------------- */
let scanTimer = null;
function animateScan() {
  const steps = [...$("scan-steps").children];
  steps.forEach((li) => li.classList.remove("done"));
  const titles = [
    "Parsing resume…",
    "Running recruiter checks…",
    "Analyzing bullet impact…",
    "Checking ATS parseability…",
    "AI agent reviewing flagged lines…",
  ];
  let i = 0;
  $("scan-title").textContent = titles[0];
  steps[0].classList.add("done");
  scanTimer = setInterval(() => {
    i = Math.min(i + 1, steps.length - 1);
    steps[i].classList.add("done");
    $("scan-title").textContent = titles[i];
  }, 900);
}
function finishScan() {
  clearInterval(scanTimer);
  [...$("scan-steps").children].forEach((li) => li.classList.add("done"));
}
function show(id) {
  ["drop", "scanning", "results"].forEach((s) => ($(s).hidden = s !== id));
  if (id === "results") window.scrollTo({ top: 0, behavior: "smooth" });
}
function hide(id) {
  $(id).hidden = true;
}

/* ---------------- render ---------------- */
function render(data) {
  show("results");

  // score ring + counters
  $("score-value").textContent = data.score;
  $("score-grade").textContent = data.grade;
  $("score-headline").textContent =
    data.score >= 90
      ? "Your resume is interview-ready 🎉"
      : data.score >= 75
      ? "Strong resume — a few targeted fixes"
      : "Here's exactly what to fix";
  $("score-note").textContent =
    `Fix every flagged line and re-upload — resumes scoring 90+ get far more interviews. ` +
    `${data.summary.checks_passed} of ${data.summary.checks_total} checks passed.`;

  const circumference = 2 * Math.PI * 86;
  const ring = $("ring-fg");
  ring.style.strokeDasharray = circumference;
  ring.style.strokeDashoffset = circumference;
  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      ring.style.strokeDashoffset = circumference * (1 - data.score / 100);
      ring.style.stroke =
        data.score >= 75 ? "#10b981" : data.score >= 50 ? "#f59e0b" : "#ef4444";
    })
  );
  animateNumber($("score-value"), data.score);

  $("chip-passed").textContent = `${data.summary.checks_passed}/${data.summary.checks_total} checks passed`;
  $("chip-mode").textContent =
    data.summary.mode === "job" ? "🎯 Job-matched score" : "📄 Resume-only score";
  $("chip-lines").textContent = `${data.summary.strong_lines} strong · ${data.summary.fix_lines} to fix`;
  $("chip-words").textContent = `${data.summary.word_count} words · ${data.summary.bullet_count} bullets`;
  $("chip-agent").hidden = !data.agent_available && !data.agent_note;
  if (data.agent_available) {
    $("chip-agent").textContent = "🤖 AI model agent active";
  } else if (data.agent_note) {
    $("chip-agent").textContent = "🤖 local rewrite agent";
  }
  if (data.agent_note) $("score-note").textContent += ` (${data.agent_note})`;

  renderProgress(data.score);

  // categories
  $("categories").innerHTML = data.categories
    .map(
      (c) => `
    <div class="cat-card">
      <div class="cat-top"><h4>${esc(c.label)}</h4><span class="cat-score">${c.score}</span></div>
      <div class="bar"><i data-w="${c.score}"></i></div>
      <ul class="cat-checks">
        ${c.checks
          .map(
            (k) => `
          <li class="${k.passed ? "pass" : "fail"}">
            <span class="tick">${k.passed ? "✓" : "!"}</span>
            <span>${esc(k.label)}<span class="detail">${esc(k.detail)}</span></span>
            <span class="pts">${fmtPts(k)}/${k.max}</span>
          </li>`
          )
          .join("")}
      </ul>
    </div>`
    )
    .join("");
  requestAnimationFrame(() =>
    document.querySelectorAll(".bar > i").forEach((el) => (el.style.width = el.dataset.w + "%"))
  );

  // job targeting
  const jt = $("job-target");
  if (data.job_target && data.job_target.applied) {
    jt.hidden = false;
    $("jt-relevancy").textContent = data.job_target.relevancy;
    $("jt-matched").innerHTML = data.job_target.matched.map((k) => `<span class="kw">${esc(k)}</span>`).join("") || "<span class='kw'>—</span>";
    $("jt-missing").innerHTML = data.job_target.missing.map((k) => `<span class="kw">${esc(k)}</span>`).join("") || "<span class='kw'>none 🎯</span>";
    $("jt-match-count").textContent = data.job_target.matched.length;
    $("jt-missing-count").textContent = data.job_target.missing.length;
  } else {
    jt.hidden = true;
  }

  // line by line
  $("line-list").innerHTML = data.lines
    .map((l) => {
      const body = l.ai_rewrite
        ? `<div class="line-suggest"><span class="ai-tag">AI REWRITE</span>${esc(l.ai_rewrite)}</div>
           <div class="line-suggest" style="background:#fff7ed;border:#ffe0b2;color:#9a3412">💡 ${esc(l.suggestion)}</div>`
        : l.status === "fix"
        ? `<div class="line-suggest">💡 ${esc(l.suggestion)}</div>`
        : "";
      return `
      <div class="line-item ${l.status}">
        <div class="line-text">${l.status === "strong" ? "✓" : "⚑"} ${esc(l.text)}</div>
        <div class="line-reason">${esc(l.reason)}</div>
        ${body}
      </div>`;
    })
    .join("");

  // all checks — sorted by points at stake (biggest gaps first), like RW's fix list
  $("check-list").innerHTML = data.categories
    .map(
      (c) => `
    <div class="check-group">
      <h4>${esc(c.label)} — ${c.score}/100</h4>
      ${[...c.checks]
        .sort((a, b) => b.max - b.earned - (a.max - a.earned))
        .map(
          (k) => `
        <div class="check-row ${k.passed ? "pass" : "fail"}">
          <span class="status">${k.passed ? "✓" : "!"}</span>
          <span class="label">${esc(k.label)}</span>
          <span class="detail">${esc(k.detail)}</span>
          <span class="pts">${fmtPts(k)}/${k.max}</span>
        </div>`
        )
        .join("")}
    </div>`
    )
    .join("");
}

function animateNumber(el, target) {
  const start = performance.now();
  const dur = 1200;
  function tick(now) {
    const p = Math.min((now - start) / dur, 1);
    el.textContent = Math.round(target * (1 - Math.pow(1 - p, 3)));
    if (p < 1) requestAnimationFrame(tick);
  }
  requestAnimationFrame(tick);
}

function esc(s) {
  return String(s).replace(
    /[&<>"']/g,
    (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]
  );
}

// Resume Worded-style partial credit: "7/10" instead of bare pass/fail.
function fmtPts(k) {
  const v = Math.round(k.earned ?? (k.passed ? k.max : 0));
  return String(v);
}

/* ---------------- score history ----------------
   Stored locally (localStorage), never sent anywhere. Mirrors Resume Worded's
   "Your progress" chart: every score you get is a point, newest last. */
const HISTORY_KEY = "resumescore.history";

function loadHistory() {
  try {
    const v = JSON.parse(localStorage.getItem(HISTORY_KEY) || "[]");
    return Array.isArray(v) ? v.filter((n) => typeof n === "number" && n >= 0 && n <= 100) : [];
  } catch {
    return [];
  }
}

function renderProgress(score) {
  const panel = $("progress-panel");
  const hist = loadHistory();
  const lastBefore = hist.length ? hist[hist.length - 1] : null;

  // record this run (dedupe: one entry per score change keeps the chart honest)
  if (lastBefore !== score) {
    hist.push(score);
    while (hist.length > 30) hist.shift();
    try {
      localStorage.setItem(HISTORY_KEY, JSON.stringify(hist));
    } catch {
      /* private mode / quota — chart is a nicety, never break scoring */
    }
  }

  if (hist.length < 2) {
    panel.hidden = true;
    return;
  }
  panel.hidden = false;

  // delta vs previous score
  const delta = hist[hist.length - 1] - hist[hist.length - 2];
  const dEl = $("prog-delta");
  if (delta > 0) {
    dEl.textContent = `▲ +${delta} pts`;
    dEl.className = "prog-delta up";
  } else if (delta < 0) {
    dEl.textContent = `▼ ${delta} pts`;
    dEl.className = "prog-delta down";
  } else {
    dEl.textContent = "— no change";
    dEl.className = "prog-delta flat";
  }

  // sparkline: bars scaled to 0-100, colored by band
  const max = Math.max(...hist);
  $("prog-chart").innerHTML = hist
    .map((v, i) => {
      const h = Math.max(4, Math.round((v / 100) * 64));
      const band = v >= 90 ? "b90" : v >= 75 ? "b75" : v >= 60 ? "b60" : v >= 40 ? "b40" : "b20";
      const tip = `score ${v}${i === hist.length - 1 ? " (latest)" : ""}`;
      return `<i class="pbar ${band}" style="height:${h}px" title="${tip}"></i>`;
    })
    .join("");

  const best = Math.max(...hist);
  const first = hist[0];
  const trend = score - first;
  $("prog-foot").textContent =
    `best ${best} · ${hist.length} run${hist.length > 1 ? "s" : ""}` +
    (trend !== 0 ? ` · ${trend > 0 ? "+" : ""}${trend} since your first score` : "");
}

/* ---------------- actions ---------------- */
$("print-btn").addEventListener("click", () => window.print());
$("again-btn").addEventListener("click", () => {
  selectedFile = null;
  fileInput.value = "";
  $("paste-text").value = "";
  $("job-desc").value = "";
  setMode("regular");
  dropzone.querySelector(".dz-main").textContent = "Drag & drop your resume here";
  dropzone.querySelector(".dz-sub").innerHTML = 'PDF, DOCX or TXT · max 5 MB · or <u id="browse">browse files</u>';
  $("browse").addEventListener("click", (e) => {
    e.stopPropagation();
    fileInput.click();
  });
  show("drop");
});
