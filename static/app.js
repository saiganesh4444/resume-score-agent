/* ============================================================
   ResumeScore frontend — professional, interactive, navigable
   ============================================================ */

const $ = (id) => document.getElementById(id);

/* ---------------- state ---------------- */
let selectedFile = null;
let scoringMode = "regular";
let currentData = null;

/* ---------------- navigation ---------------- */
const NAV_LINKS = ["#home", "#checks", "#progress", "#privacy"];
const SECTIONS = ["drop", "scanning", "results", "checks", "privacy"];

function setActiveNav(hash) {
  document.querySelectorAll(".nav-link").forEach((a) => {
    a.classList.toggle("active", a.getAttribute("href") === hash);
  });
  // mobile menu close
  const links = $("nav-links");
  if (links) links.classList.remove("open");
}

function showSection(id) {
  SECTIONS.forEach((s) => {
    const el = $(s);
    if (el) el.hidden = s !== id;
  });
  // The landing hero belongs to the upload screen only.
  const hero = $("home");
  if (hero) hero.hidden = id !== "drop";
  if (id === "results") {
    window.scrollTo({ top: 0, behavior: "smooth" });
  } else if (id === "drop") {
    window.scrollTo({ top: 0, behavior: "smooth" });
  }
}

/* ---------------- drag & drop ---------------- */
const dropzone = $("dropzone");
const fileInput = $("file-input");
const scoreBtn = $("score-btn");
const formError = $("form-error");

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
  if (e.key === "Enter" || e.key === " ") { e.preventDefault(); fileInput.click(); }
});
$("browse").addEventListener("click", (e) => { e.stopPropagation(); fileInput.click(); });
fileInput.addEventListener("change", () => {
  if (fileInput.files[0]) setFile(fileInput.files[0]);
});

function setFile(file) {
  const ok = /\.(pdf|docx|txt|md)$/i.test(file.name);
  if (!ok) return toast(`Unsupported file '${file.name}' — use PDF, DOCX or TXT.`, "bad");
  if (file.size > 5 * 1024 * 1024) return toast("File is larger than 5 MB.", "bad");
  selectedFile = file;
  showError("");
  $("dz-main").textContent = file.name;
  $("dz-sub").textContent = `${(file.size / 1024).toFixed(0)} KB · click to change`;
}

/* ---------------- scoring mode ---------------- */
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

function showError(msg) {
  formError.hidden = !msg;
  formError.textContent = msg;
  // The section change starts a smooth scroll to the top. Wait for it, then
  // show the reason; a scroll started now would be cancelled by it.
  if (msg) setTimeout(() => formError.scrollIntoView({ block: "center", behavior: "smooth" }), 400);
}

/* ---------------- toast ---------------- */
function toast(msg, kind = "ok") {
  const t = $("toast");
  t.textContent = msg;
  t.className = "toast show";
  if (kind === "bad") t.style.background = "var(--proof)";
  else t.style.background = "";
  setTimeout(() => { t.classList.remove("show"); }, 3000);
}

/* ---------------- submit ---------------- */
scoreBtn.addEventListener("click", submit);
document.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) submit();
});

async function submit() {
  const text = $("paste-text").value.trim();
  if (!selectedFile && text.length < 40) {
    return toast("Drop a file or paste your resume text first.", "bad");
  }
  const jd = $("job-desc").value.trim();
  if (scoringMode === "job" && jd.length < 60) {
    return toast("Paste the job description (at least a sentence) — or switch to resume-only scoring.", "bad");
  }
  showError("");
  scoreBtn.disabled = true;

  const form = new FormData();
  if (selectedFile) form.append("file", selectedFile);
  if (text) form.append("text", text);
  form.append("mode", scoringMode);
  if (scoringMode === "job" && jd) form.append("job_description", jd);

  showSection("scanning");
  animateScan();

  try {
    const res = await fetch("/api/score", { method: "POST", body: form });
    if (!res.ok) {
      const detail = await res.text();
      throw new Error(detail || `server error ${res.status}`);
    }
    const data = await res.json();
    finishScan();
    currentData = data;
    render(data);
    showSection("results");
    setActiveNav("#home");
  } catch (err) {
    hideScan();
    showSection("drop");
    // Keep the reason on the form: a 3-second toast is easy to miss.
    showError(err.message || "Something went wrong.");
    toast(err.message || "Something went wrong.", "bad");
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
  }, 700);
}
function finishScan() {
  clearInterval(scanTimer);
  [...$("scan-steps").children].forEach((li) => li.classList.add("done"));
}
function hideScan() {
  clearInterval(scanTimer);
  $("scanning").hidden = true;
}

/* ---------------- render ---------------- */
function esc(s) {
  return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
}

// Resume Worded-style partial credit: "7/10" instead of bare pass/fail.
function fmtPts(k) {
  const v = Math.round(k.earned ?? (k.passed ? k.max : 0));
  return String(v);
}

function gradeColor(grade) {
  const g = (grade || "").toLowerCase();
  if (g.includes("needs") || g.includes("rebuild")) return "var(--proof)";
  if (g.includes("start")) return "var(--ochre)";
  if (g.includes("ideal") || g.includes("strong") || g.includes("good")) return "var(--ledger)";
  return "var(--proof)";
}

function render(data) {
  // score ring + counters
  $("score-value").textContent = data.score;
  $("score-grade").textContent = data.grade;
  $("score-grade").style.color = gradeColor(data.grade);
  $("score-headline").textContent =
    data.score >= 95 ? "Your resume is interview-ready 🎉"
    : data.score >= 88 ? "Strong resume — a few targeted fixes"
    : data.score >= 75 ? "Good base — fix the weakest checks next"
    : "Here's exactly what to fix";
  // The facts strip already carries the counts; the note is for warnings only.
  $("score-note").textContent = (data.warnings && data.warnings.length) ? data.warnings.join(" ") : "";

  // The score sits on a printed ruler, not in a progress ring.
  const needle = $("score-needle");
  if (needle) {
    needle.style.left = "0%";
    requestAnimationFrame(() => {
      needle.style.left = `calc(${data.score}% - 1px)`;
    });
  }
  animateNumber($("score-value"), 0, data.score, 1200);

  $("chip-passed").textContent = `${data.summary.checks_passed}/${data.summary.checks_total} checks passed`;
  $("chip-mode").textContent = data.summary.mode === "job" ? "Matched to a job" : "Scored on its own";
  $("chip-lines").textContent = `${data.summary.strong_lines} strong · ${data.summary.fix_lines} to fix`;
  $("chip-words").textContent = `${data.summary.word_count} words · ${data.summary.bullet_count} bullets`;
  const chipAgent = $("chip-agent");
  chipAgent.hidden = !data.agent_available && !data.agent_note && data.ai_impact == null;
  if (data.ai_impact != null) chipAgent.textContent = `AI impact ${Number(data.ai_impact).toFixed(1)}/10`;
  else if (data.agent_available) chipAgent.textContent = "Rules only — AI read is off";
  else if (data.agent_note) chipAgent.textContent = "Local rewrites";

  renderProgress(data.score);

  // categories
  renderCategories(data.categories);

  // job targeting
  const jt = $("job-target");
  if (data.job_target && data.job_target.applied) {
    jt.hidden = false;
    $("jt-relevancy").textContent = data.job_target.relevancy;
    $("jt-matched").innerHTML = (data.job_target.matched || []).map((k) => `<span class="kw">${esc(k)}</span>`).join("") || "<span class='kw'>—</span>";
    $("jt-missing").innerHTML = (data.job_target.missing || []).map((k) => `<span class="kw">${esc(k)}</span>`).join("") || "<span class='kw'>none 🎯</span>";
    $("jt-match-count").textContent = (data.job_target.matched || []).length;
    $("jt-missing-count").textContent = (data.job_target.missing || []).length;
    const titleEl = $("jt-title");
    if (titleEl) {
      const title = data.job_target.title_match;
      titleEl.hidden = !title;
      titleEl.textContent = title ? `Posting title: “${title}”` : "";
    }
  } else {
    jt.hidden = true;
  }

  // line by line
  renderLines(data.lines);

  // all checks
  renderChecks(data.categories);
}

function renderCategories(categories) {
  const wrap = $("categories");
  wrap.innerHTML = categories.map((c) => {
    const checksHtml = c.checks.map((k) => `
      <li class="${k.passed ? "pass" : "fail"}">
        <span class="tick">${k.passed ? "✓" : "!"}</span>
        <span>${esc(k.label)}<span class="detail">${esc(k.detail)}</span></span>
                    <span class="pts">${Number(k.score ?? 0).toFixed(1)}/10</span>
          </li>`).join("");
    return `
    <div class="cat-card">
      <div class="cat-top"><h4>${esc(c.label)}</h4><span class="cat-score">${Number(c.score).toFixed(1)}/10</span></div>
      <div class="bar"><i data-w="${Number(c.score) * 10}"></i></div>
      <ul class="cat-checks">${checksHtml}</ul>
    </div>`;
  }).join("");
  requestAnimationFrame(() => {
    document.querySelectorAll(".bar > i").forEach((el) => (el.style.width = el.dataset.w + "%"));
  });
}

function renderLines(lines) {
  const wrap = $("line-list");
  if (!lines.length) {
    wrap.innerHTML = `
      <p class="empty-note">No bullet points were found. The file may be a scan or a
two-column design. Upload a DOCX or paste the text so each line can be checked.</p>`;
    return;
  }
  wrap.innerHTML = lines.map((l, idx) => {
    const body = l.ai_rewrite
      ? `<div class="line-suggest" id="suggest-${idx}">
           <span class="ai-tag">AI rewrite</span>${esc(l.ai_rewrite)}
           <div class="line-actions">
             <button class="btn-copy" data-target="suggest-${idx}" title="Copy">Copy</button>
             <button class="btn-apply" data-line="${idx}" title="Apply to line">Apply</button>
           </div>
         </div>`
      : l.status === "fix"
      ? `<div class="line-suggest">💡 ${esc(l.suggestion)}</div>`
      : "";
    return `
    <div class="line-item ${l.status}" id="line-${idx}" data-idx="${idx}">
      <div class="line-text"><span class="mark ${l.status}">${l.status === "strong" ? "+" : "!"}</span>${esc(l.text)}</div>
      <div class="line-reason">${esc(l.reason)}</div>
      ${body}
    </div>`;
  }).join("");

  // copy / apply handlers
  wrap.querySelectorAll(".btn-copy").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      const target = document.getElementById(btn.dataset.target);
      const text = target.innerText.replace(/^(AI rewrite|💡)/, "").trim();
      navigator.clipboard.writeText(text).then(() => {
        const orig = btn.textContent;
        btn.textContent = "Copied ✓";
        setTimeout(() => btn.textContent = orig, 1400);
      });
    });
  });
  wrap.querySelectorAll(".btn-apply").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      const idx = Number(btn.dataset.line);
      const line = lines[idx];
      if (!line || !line.ai_rewrite) return;
      const el = document.getElementById(`line-${idx}`);
      const textDiv = el.querySelector(".line-text");
      const orig = textDiv.textContent;
      textDiv.innerHTML = `✓ ${esc(line.ai_rewrite)} <small style="color:var(--muted);font-size:11px">applied</small>`;
      el.classList.remove("fix");
      el.classList.add("strong");
      el.querySelector(".line-reason").textContent = "Rewrite applied — re-score to see the impact.";
      btn.disabled = true;
      btn.textContent = "Applied ✓";
      toast("Rewrite applied to this line.");
    });
  });
}

function renderChecks(categories) {
  const wrap = $("check-list");
  wrap.innerHTML = categories.map((c) => {
    const rows = [...c.checks]
      .sort((a, b) => (b.max - b.earned) - (a.max - a.earned))
      .map((k) => {
        const passed = k.passed;
        const detailHtml = esc(k.detail);
        // build a helpful "what to do" hint from the detail
        return `
        <div class="check-row ${passed ? "pass" : "fail"}" data-id="${k.id}" data-label="${esc(k.label)}" data-detail="${detailHtml}" data-pts="${Number(k.score ?? 0).toFixed(1)}/10">
          <span class="status">${passed ? "✓" : "!"}</span>
          <span class="label">${esc(k.label)}</span>
          <span class="detail">${detailHtml}</span>
          <span class="pts">${Number(k.score ?? 0).toFixed(1)}/10</span>
        </div>`;
      }).join("");
    return `
    <div class="check-group">
      <h4>${esc(c.label)} — ${Number(c.score).toFixed(1)}/10 <span class="count">${c.checks.filter((k) => k.passed).length}/${c.checks.length} passed</span></h4>
      ${rows}
      <div class="check-detail" id="detail-${c.label.replace(/\s+/g, '-')}"></div>
    </div>`;
  }).join("");

  // click to expand detail
  wrap.querySelectorAll(".check-row").forEach((row) => {
    row.addEventListener("click", () => {
      const label = row.dataset.label;
      const detail = row.dataset.detail;
      const pts = row.dataset.pts;
      openModal(label, detail, pts);
    });
  });
}

function openModal(title, body, pts) {
  const modal = $("modal");
  const bodyEl = $("modal-body");
  bodyEl.innerHTML = `
    <div style="display:flex;justify-content:space-between;align-items:start;margin-bottom:14px">
      <div>
        <div style="font-size:12px;color:var(--muted)">Check detail</div>
        <div style="font-family:var(--serif);font-size:21px;color:var(--ink)">${esc(title)}</div>
        <div style="font-size:14px;color:var(--ink-soft);margin-top:4px">${pts}</div>
      </div>
      <button class="modal-close" id="modal-close2" aria-label="Close">✕</button>
    </div>
    <div style="font-size:14px;color:var(--ink-soft);line-height:1.7">${body}</div>
    <div style="margin-top:18px;padding-top:14px;border-top:1px solid var(--rule);font-size:13px;color:var(--muted)">
      Click any other check row to view its detail, or press Esc to close.
    </div>
  `;
  modal.hidden = false;
  modal.classList.add("show");
  document.addEventListener("keydown", closeOnEsc);
  $("modal-close2").addEventListener("click", closeModal, { once: true });
}

function closeModal() {
  const modal = $("modal");
  modal.classList.remove("show");
  setTimeout(() => modal.hidden = true, 300);
  document.removeEventListener("keydown", closeOnEsc);
}
function closeOnEsc(e) { if (e.key === "Escape") closeModal(); }
$("modal-close").addEventListener("click", closeModal);
$("modal").addEventListener("click", (e) => { if (e.target === $("modal")) closeModal(); });

/* filters for checks */
function initFilters() {
  const filters = [...document.querySelectorAll(".filter")];
  filters.forEach((btn) => {
    btn.addEventListener("click", () => {
      filters.forEach((b) => b.classList.toggle("active", b === btn));
      const mode = btn.dataset.filter;
      const rows = document.querySelectorAll(".check-row");
      rows.forEach((row) => {
        const isPass = row.classList.contains("pass");
        const show = mode === "all" || (mode === "pass" && isPass) || (mode === "fail" && !isPass);
        row.style.display = show ? "" : "none";
      });
    });
  });
}

/* line filters */
function initLineFilters() {
  const filters = [...document.querySelectorAll("#lines-section .filter")];
  filters.forEach((btn) => {
    btn.addEventListener("click", () => {
      filters.forEach((b) => b.classList.toggle("active", b === btn));
      const mode = btn.dataset.filter;
      const items = document.querySelectorAll(".line-item");
      items.forEach((item) => {
        const show = mode === "all" || item.classList.contains(mode);
        item.style.display = show ? "" : "none";
      });
    });
  });
}

/* ---------------- score history (localStorage) ---------------- */
const HISTORY_KEY = "resumescore.history";
function loadHistory() {
  try {
    const v = JSON.parse(localStorage.getItem(HISTORY_KEY) || "[]");
    return Array.isArray(v) ? v.filter((n) => typeof n === "number" && n >= 0 && n <= 100) : [];
  } catch { return []; }
}
function renderProgress(score) {
  const panel = $("progress-panel");
  const hist = loadHistory();
  const lastBefore = hist.length ? hist[hist.length - 1] : null;
  if (lastBefore !== score) {
    hist.push(score);
    while (hist.length > 30) hist.shift();
    try { localStorage.setItem(HISTORY_KEY, JSON.stringify(hist)); } catch {}
  }
  if (hist.length < 2) { panel.hidden = true; return; }
  panel.hidden = false;
  const delta = hist[hist.length - 1] - hist[hist.length - 2];
  const dEl = $("prog-delta");
  if (delta > 0) { dEl.textContent = `▲ +${delta} pts`; dEl.className = "prog-delta up"; }
  else if (delta < 0) { dEl.textContent = `▼ ${delta} pts`; dEl.className = "prog-delta down"; }
  else { dEl.textContent = "— no change"; dEl.className = "prog-delta flat"; }
  const max = Math.max(...hist);
  $("prog-chart").innerHTML = hist.map((v, i) => {
    const h = Math.max(4, Math.round((v / 100) * 64));
    const band = v >= 90 ? "b90" : v >= 75 ? "b75" : v >= 60 ? "b60" : v >= 40 ? "b40" : "b20";
    const tip = `score ${v}${i === hist.length - 1 ? " (latest)" : ""}`;
    return `<i class="pbar ${band}" style="height:${h}px" title="${tip}"></i>`;
  }).join("");
  const best = Math.max(...hist);
  const first = hist[0];
  const trend = score - first;
  $("prog-foot").textContent = `best ${best} · ${hist.length} run${hist.length > 1 ? "s" : ""}` + (trend !== 0 ? ` · ${trend > 0 ? "+" : ""}${trend} since your first score` : "");
}

/* ---------------- animate number ---------------- */
function animateNumber(el, start, target, dur) {
  const begin = performance.now();
  function tick(now) {
    const p = Math.min((now - begin) / dur, 1);
    const ease = 1 - Math.pow(1 - p, 3);
    el.textContent = Math.round(start + (target - start) * ease);
    if (p < 1) requestAnimationFrame(tick);
  }
  requestAnimationFrame(tick);
}

/* ---------------- actions ---------------- */
$("print-btn").addEventListener("click", () => window.print());
$("again-btn").addEventListener("click", () => {
  selectedFile = null;
  fileInput.value = "";
  $("paste-text").value = "";
  $("job-desc").value = "";
  setMode("regular");
  $("dz-main").textContent = "Drag & drop your resume here";
  $("dz-sub").innerHTML = 'PDF, DOCX or TXT up to 5 MB — or <u id="browse">browse</u>';
  $("browse").addEventListener("click", (e) => { e.stopPropagation(); fileInput.click(); });
  currentData = null;
  showSection("drop");
  setActiveNav("#home");
  toast("Ready for a new resume.");
});

/* ---------------- nav clicks (hash + section) ---------------- */
document.querySelectorAll(".nav-link, .nav-ghost").forEach((a) => {
  a.addEventListener("click", (e) => {
    const href = a.getAttribute("href");
    if (href === "#drop") {
      e.preventDefault();
      showSection("drop");
      setActiveNav("#home");
      return;
    }
    setActiveNav(href);
    if (href === "#checks") {
      e.preventDefault();
      // if we have results data, show checks section; else show reference
      if (currentData) {
        showSection("results");
        // scroll to checks section within results
        setTimeout(() => $("checks-section").scrollIntoView({ behavior: "smooth" }), 50);
      } else {
        showSection("checks");
        renderReferenceGrid();
      }
      return;
    }
    if (href === "#progress") {
      e.preventDefault();
      if (currentData) {
        showSection("results");
        setTimeout(() => $("progress-panel").scrollIntoView({ behavior: "smooth" }), 50);
      } else {
        showSection("drop");
      }
      return;
    }
    if (href === "#privacy") {
      e.preventDefault();
      showSection("privacy");
      return;
    }
    if (href === "#home") {
      e.preventDefault();
      if (currentData) showSection("results");
      else showSection("drop");
      setActiveNav("#home");
      return;
    }
  });
});

function renderReferenceGrid() {
  // static reference of the 44 check families when no data yet
  const grid = $("check-grid");
  if (!grid) return;
  const families = [
    { cat: "Impact", items: ["Quantified results", "Recent-role metrics", "Strong action verb first", "Weak duty phrases", "Action + how + result", "Verb repetition", "Repeated wording"] },
    { cat: "Job match", items: ["Must-have skills", "Exact posting wording", "Title match", "Degree / years", "Synonym map", "Skills in experience", "Required vs preferred"] },
    { cat: "ATS readability", items: ["Contact info", "Standard headings", "Single-column layout", "Hidden text / stuffing", "File format", "Section order", "Date formats", "Personal details", "Icons & symbols", "Header/footer contact"] },
    { cat: "Brevity & style", items: ["Length & page estimate", "Bullet length", "Bullets per role", "Total bullets", "Summary", "Pronouns", "Buzzwords / clichés", "Filler", "Spelling", "US/UK consistency", "Tense", "Passive voice", "Punctuation"] },
    { cat: "Competency", items: ["Leadership", "Teamwork", "Analytical", "Communication", "Initiative", "Progression", "Employment gaps"] },
  ];
  grid.innerHTML = families.map((f) => `
    <div class="check-card-ref">
      <div class="cat-tag">${f.cat}</div>
      <div class="title">${f.items[0]}</div>
      <div class="why">${f.items.slice(1).join(" · ")}</div>
    </div>`).join("");
}

/* ---------------- keyboard shortcuts ---------------- */
document.addEventListener("keydown", (e) => {
  if ((e.key === "/" || e.key === "k") && (e.metaKey || e.ctrlKey)) {
    e.preventDefault();
    $("paste-text").focus();
  }
  if (e.key === "Escape") {
    closeModal();
    showSection("drop");
    setActiveNav("#home");
  }
});

/* ---------------- sample resume ---------------- */
const SAMPLE_RESUME = `PRIYA SHARMA
priya.sharma@example.com | +91 98765 43210 | Bengaluru, India | linkedin.com/in/priyasharma

SUMMARY
Data analyst with three years of experience building dashboards, automating reports and turning messy retail data into decisions. Comfortable owning a reporting stack end to end, from SQL models to the executive view.

EXPERIENCE
Data Analyst — Northwind Retail    Jan 2024 – Present
• Built a Power BI dashboard that tracked sales for 120 stores and cut weekly reporting time by 8 hours
• Automated a Python pipeline that cleaned 500,000 transaction records each night with 99.5% accuracy
• Partnered with three department heads to define 12 KPIs, which lifted forecast accuracy by 18%
• Trained four analysts on SQL best practices and reduced recurring query errors by 40%
• Analysed customer churn across 45,000 accounts and found two segments worth $220K in retained revenue
• Wrote the team reporting handbook, now used by 15 staff across two offices

Junior Analyst — Bright Logistics    Jun 2022 – Dec 2023
• Migrated 14 legacy Excel reports into one Power BI model and saved 20 hours of manual work each month
• Designed a SQL data quality check that caught 3,200 duplicate records before month-end close
• Coordinated with finance to reconcile 8 vendor accounts and closed a $35K billing gap
• Documented the delivery dashboard for the operations team and cut ad-hoc requests by 30%

PROJECTS
• Engineered a fraud detection model on 200,000 transactions that reached 96% accuracy and 0.97 AUC
• Published a Tableau story on delivery delays that leadership used to cut late shipments by 12%

SKILLS
Python, SQL, Power BI, Tableau, Excel, Pandas, NumPy, Scikit-learn, Git

EDUCATION
B.Tech, Data Science — Narasaraopeta Engineering College    2022`;

$("sample-btn").addEventListener("click", () => {
  const box = $("paste-text");
  const details = box.closest("details");
  if (details) details.open = true;
  box.value = SAMPLE_RESUME;
  box.scrollIntoView({ block: "center", behavior: "smooth" });
  box.focus();
  toast("Sample loaded. Press Score my resume.");
});

/* ---------------- init ---------------- */
initFilters();
initLineFilters();
renderReferenceGrid();

const navToggle = $("nav-toggle");
if (navToggle) {
  navToggle.addEventListener("click", () => {
    const links = $("nav-links");
    const open = links.classList.toggle("open");
    navToggle.setAttribute("aria-expanded", open ? "true" : "false");
  });
}

// highlight nav on scroll
const observer = new IntersectionObserver((entries) => {
  entries.forEach((entry) => {
    if (entry.isIntersecting) {
      const id = entry.target.getAttribute("id");
      if (id === "drop") setActiveNav("#home");
    }
  });
}, { threshold: 0.3 });
$("drop") && observer.observe($("drop"));
