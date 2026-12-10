use resume_score_agent::score::{score_resume, DocMeta};

fn score(text: &str) -> u32 {
    score_resume(text, "", DocMeta::default()).score
}

fn impact(text: &str) -> f64 {
    score_resume(text, "", DocMeta::default())
        .categories
        .iter()
        .find(|c| c.key == "impact")
        .expect("impact group")
        .score
}

const DUTY: &str = "John Doe\njohn@example.com\n\nExperience\n\
Analyst - Acme\n\
Responsible for reports and data.\n\
Helped with various tasks for the team.\n\
Worked on several projects as needed.\n\
Participated in meetings with other departments.\n\
Duties included checking numbers and sending emails.\n\
Education\nB.Tech\n";

const STRONG: &str = "PRIYA SHARMA\n\
priya.sharma@example.com | +91 98765 43210 | Bengaluru, India | linkedin.com/in/priyasharma\n\
\n\
SUMMARY\n\
Data analyst with three years of experience building dashboards, automating reports\n\
and turning messy data into decisions. Focused on measurable business outcomes.\n\
\n\
EXPERIENCE\n\
Data Analyst — Northwind Retail                      Jan 2024 – Present\n\
• Built a Power BI dashboard that tracked sales for 120 stores and cut weekly reporting time by 8 hours\n\
• Automated a Python pipeline that cleaned 500,000 transaction records each night with 99.5% accuracy\n\
• Partnered with three department heads to define 12 KPIs, which lifted forecast accuracy by 18%\n\
• Trained four analysts on SQL best practices and reduced recurring query errors by 40%\n\
• Analysed customer churn across 45,000 accounts and identified two segments worth $220K in retained revenue\n\
\n\
Junior Analyst — Bright Logistics                    Jun 2022 – Dec 2023\n\
• Migrated 14 legacy Excel reports into a single Power BI model and saved 20 hours of manual work each month\n\
• Designed a SQL data quality check that caught 3,200 duplicate records before month-end close\n\
• Coordinated with the finance team to reconcile 8 vendor accounts and resolved a $35K billing gap\n\
• Documented a reporting handbook used by 15 staff across two offices\n\
\n\
PROJECTS\n\
• Engineered a fraud detection model on 200,000 transactions that reached 96% accuracy and 0.97 AUC\n\
• Published a Tableau story on delivery delays that leadership used to cut late shipments by 12%\n\
\n\
SKILLS\n\
Python, SQL, Power BI, Tableau, Excel, Pandas, NumPy, Scikit-learn, Git, Figma\n\
\n\
EDUCATION\n\
B.Tech, Data Science — Narasaraopeta Engineering College          2022\n\
CGPA 7.56/10\n\
\n\
CERTIFICATIONS\n\
Power BI Storytellers — Alice Soft, 2024\n";

#[test]
fn score_is_deterministic() {
    let a = score_resume(STRONG, "", DocMeta::default());
    let b = score_resume(STRONG, "", DocMeta::default());
    assert_eq!(a.score, b.score);
    assert_eq!(a.summary.checks_total, b.summary.checks_total);
    assert_eq!(a.categories.len(), b.categories.len());
}

#[test]
fn a_metric_never_lowers_impact() {
    let without = "EXPERIENCE\nData Analyst — Acme     Jan 2024 – Present\n\
• Built a dashboard that tracked sales for the leadership team\n\
• Automated a Python pipeline that cleaned transaction records every night\n\
• Partnered with department heads to define key performance indicators\n";
    let with = "EXPERIENCE\nData Analyst — Acme     Jan 2024 – Present\n\
• Built a dashboard that tracked sales for 120 stores and cut reporting time by 8 hours\n\
• Automated a Python pipeline that cleaned 500,000 transaction records every night\n\
• Partnered with department heads to define 12 KPIs, which lifted forecast accuracy by 18%\n";
    assert!(
        impact(with) >= impact(without),
        "impact fell when metrics were added: {} -> {}",
        impact(without),
        impact(with)
    );
}

const INTERN: &str = "SAI GANESH\nsai@example.com | +91 98765 43210 | Hyderabad, India\n\n\
SUMMARY\nB.Tech Data Science graduate with hands-on experience in Python, SQL and Power BI.\n\n\
EXPERIENCE\nAgentic AI Intern — Datavalley    Nov 2025 – Mar 2026\n\
• Built three AI workflows that cut manual ticket handling by 40%\n\
• Processed 500+ queries per session with 98% accuracy\n\
Full Stack Intern — SkillDzire    May 2025 – Jun 2025\n\
• Developed two React screens that reduced form errors by 15%\n\
• Wrote SQL queries that cleaned 20,000 records for the dashboard\n\n\
PROJECTS\nFraud detection model on 200,000 transactions with 96% accuracy\n\n\
SKILLS\nPython, SQL, Power BI, React\n\n\
EDUCATION\nB.Tech, Data Science — College    2026\n";

#[test]
fn a_title_move_up_counts_as_progression() {
    let r = score_resume(STRONG, "", DocMeta::default());
    let p = r
        .categories
        .iter()
        .flat_map(|c| &c.checks)
        .find(|k| k.id == "progression")
        .expect("progression check");
    assert!(p.score >= 8.0, "junior to analyst did not count: {}", p.score);
}

#[test]
fn an_intern_resume_is_not_interview_ready() {
    let r = score_resume(INTERN, "", DocMeta::default());
    assert!(
        r.score < 90,
        "an intern resume must stay under 90, got {} ({})",
        r.score,
        r.grade
    );
    assert_ne!(r.grade, "Ideal", "an intern resume must not read as Ideal");
    assert!(
        r.warnings.iter().any(|w| w.contains("Score cap")),
        "the cap must be explained in the report"
    );
}

#[test]
fn a_duty_list_scores_low() {
    let s = score(DUTY);
    assert!(s < 60, "a duty list should score under 60, got {s}");
}

#[test]
fn a_strong_resume_scores_high() {
    let s = score(STRONG);
    assert!(s >= 85, "the strong fixture should reach 85, got {s}");
    assert!(
        s > score(DUTY) + 25,
        "the gap between a duty list and a strong resume is too small: {} vs {}",
        score(DUTY),
        s
    );
}

#[test]
fn job_match_rewards_a_required_skill() {
    let job = "Requirements: Python, SQL and 2+ years of analytics experience. Preferred: Tableau.";
    let with = "EXPERIENCE\nData Analyst — Acme     Jan 2024 – Present\n\
• Built a Python dashboard that tracked sales for 120 stores and cut reporting time by 8 hours\n\
• Wrote SQL queries that cleaned 500,000 records every night with 99.5% accuracy\n";
    let without = "EXPERIENCE\nData Analyst — Acme     Jan 2024 – Present\n\
• Built an Excel dashboard that tracked sales for 120 stores and cut reporting time by 8 hours\n\
• Wrote manual checks that cleaned 500,000 records every night with 99.5% accuracy\n";
    let base = score_resume(with, job, DocMeta::default());
    let lower = score_resume(without, job, DocMeta::default());
    assert!(
        base.score > lower.score,
        "the required skills did not help: {} vs {}",
        lower.score,
        base.score
    );
    assert!(base.job_target.is_some());
    assert!(base.job_target.as_ref().unwrap().matched.iter().any(|m| m == "python"));
}

#[test]
fn education_year_is_not_work_experience() {
    let text = "SUMMARY\nAnalyst.\n\nEXPERIENCE\n\
Data Analyst — Acme    Jan 2024 – Present\n\
• Built a dashboard that tracked 120 stores and cut reporting time by 8 hours\n\n\
EDUCATION\nB.Tech — College    2019\n";
    let r = score_resume(text, "", DocMeta::default());
    assert!(
        r.summary.years_experience <= 2,
        "education year counted as work: {} years",
        r.summary.years_experience
    );
}

#[test]
fn location_outside_the_us_is_recognised() {
    let text = "PRIYA SHARMA\n\
priya@example.com | +91 98765 43210 | Bengaluru, India\n\n\
EXPERIENCE\nData Analyst — Acme    Jan 2024 – Present\n\
• Built a dashboard that tracked 120 stores and cut reporting time by 8 hours\n";
    let r = score_resume(text, "", DocMeta::default());
    let contact = r
        .categories
        .iter()
        .flat_map(|c| &c.checks)
        .find(|k| k.id == "contact")
        .expect("contact check");
    assert!(
        contact.score >= 9.0,
        "contact scored {}: {}",
        contact.score,
        contact.detail
    );
}

#[test]
fn pdf_dates_feed_the_experience_level() {
    let text = "EXPERIENCE\nData Analyst — Acme    Nov 2 0 2 4 – Present\n\
• Built a dashboard that tracked 120 stores and cut reporting time by 8 hours\n";
    let r = score_resume(
        text,
        "",
        DocMeta { format: "pdf", ..DocMeta::default() },
    );
    assert!(
        r.summary.years_experience >= 1,
        "repaired dates did not reach the level check: {} years",
        r.summary.years_experience
    );
}

#[test]
fn groups_are_on_a_ten_point_scale() {
    let resp = score_resume(STRONG, "", DocMeta::default());
    for c in &resp.categories {
        assert!((0.0..=10.0).contains(&c.score), "{} = {}", c.label, c.score);
        for k in &c.checks {
            assert!((0.0..=10.0).contains(&k.score), "{} = {}", k.id, k.score);
        }
    }
    assert!((0..=100).contains(&resp.score));
}
