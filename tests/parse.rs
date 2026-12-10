use resume_score_agent::{doc, parse};

const WRAPPED: &str = "EXPERIENCE\n\
Data Analyst — Acme Corp                     Jan 2024 – Present\n\
• Built a revenue dashboard that tracked weekly sales across\n\
40 stores and 12 regions for the leadership review\n\
• Led a team of 4 analysts to clean 200,000 rows of\n\
transaction data\n\
• Reduced reporting time by 30% by automating the weekly export\n\
EDUCATION\n\
B.Tech, Data Science — Example College          2022\n";

#[test]
fn wrapped_bullets_join_into_one() {
    let d = doc::parse(WRAPPED, "txt");
    assert_eq!(d.bullets.len(), 3, "bullets: {:#?}", d.bullets);
    assert!(
        d.bullets[0].contains("40 stores") && d.bullets[0].contains("12 regions"),
        "first bullet lost its wrapped line: {:?}",
        d.bullets[0]
    );
    assert!(
        d.bullets[1].contains("transaction data"),
        "second bullet lost its wrapped line: {:?}",
        d.bullets[1]
    );
}

#[test]
fn bullets_group_under_their_role() {
    let d = doc::parse(WRAPPED, "txt");
    assert_eq!(d.roles.len(), 1, "roles: {:#?}", d.roles);
    assert_eq!(d.roles[0].len(), 3);
}

#[test]
fn headings_are_found() {
    let d = doc::parse(WRAPPED, "txt");
    assert!(d.section_of("experience"), "sections: {:#?}", d.sections.iter().map(|s| &s.name).collect::<Vec<_>>());
    assert!(d.section_of("education"));
    assert!(doc::is_heading("PROFESSIONAL EXPERIENCE"));
    assert!(doc::is_heading("Where I worked") == false);
}

#[test]
fn role_header_needs_a_date() {
    assert!(doc::is_role_header("Software Engineer | Acme | 2023 - 2024"));
    assert!(!doc::is_role_header("Software Engineer | Acme"));
    assert!(!doc::is_role_header("B.Tech, Computer Science 2019 - 2023"));
}

#[test]
fn pdf_fixture_parses_into_bullets() {
    let bytes = std::fs::read("test-resume.pdf").expect("test-resume.pdf missing");
    let parsed = parse::parse_document("test-resume.pdf", &bytes).expect("pdf should parse");
    assert!(parsed.text.chars().count() > 200, "too little text: {}", parsed.text.len());
    let d = doc::parse(&parsed.text, parsed.meta.format);
    assert!(!d.bullets.is_empty(), "no bullets from PDF: {:#?}", d.lines);
}

#[test]
fn pdf_spacing_is_repaired() {
    // pdf-extract inserts spaces inside numbers and words; this is a real
    // sample of what it returned for a two-page resume.
    let text = "EXPERIENCE\n\
Agentic AI Intern — Datavalley India Pvt. Ltd.     Nov 2 0 2 5 – Ma r 2 0 2 6 | Remote\n\
• Built workflows that reduced manual task handling by 4 0 %\n\
• Processed 5 0 0 + queries per session\n";
    let d = doc::parse(text, "pdf");
    assert!(
        d.lines.iter().any(|l| l.contains("Nov 2025") && l.contains("Mar 2026")),
        "dates not repaired: {:#?}",
        d.lines
    );
    assert_eq!(d.roles.len(), 1, "role not detected: {:#?}", d.lines);
    assert_eq!(d.bullets.len(), 2);
}

#[test]
fn repair_does_not_join_real_words() {
    let text = "• Built dashboards for a team of a few people across 3 stores\n";
    let d = doc::parse(text, "pdf");
    let bullet = &d.bullets[0];
    assert!(bullet.contains("for a team"), "joined a real word: {bullet}");
    assert!(bullet.contains("of a few"), "joined a real word: {bullet}");
}

#[test]
fn a_research_paper_is_not_a_resume() {
    let paper = "Deep Learning for Retail Demand\n\nAbstract\nSales forecasting matters for every store. \
This paper studies demand patterns across 120 stores over five years and reports a model that \
beats the baseline by a wide margin on the held out data.\n\nIntroduction\nRetail data is large and \
noisy, and each store behaves in its own way from week to week.\n\nMethodology\nWe train a model on \
the history, tune it on a validation split, and report the error on the test split.\n";
    let reason = doc::resume_verdict(paper);
    assert!(reason.is_some(), "a paper should not pass the guard");
    assert!(reason.unwrap().contains("research paper"));
}

#[test]
fn an_invoice_is_not_a_resume() {
    let invoice = "INVOICE\nBill to: Acme Ltd\nPurchase order: 8871\nTotal due: 500.00\n\
Payment is due in 30 days. Thank you for your business.\n\
Item 1  Design work  10 hours  300.00\nItem 2  Build work  5 hours  200.00\n";
    let reason = doc::resume_verdict(invoice);
    assert!(reason.is_some(), "an invoice should not pass the guard");
    assert!(reason.unwrap().contains("invoice"));
}

#[test]
fn a_short_fragment_is_rejected() {
    let fragment = "EXPERIENCE\nBuilt dashboards for the sales team.\n";
    assert!(doc::resume_verdict(fragment).is_some());
}

#[test]
fn a_real_resume_passes_the_guard() {
    let resume = "PRIYA SHARMA\npriya@example.com | +91 98765 43210 | Bengaluru, India\n\n\
SUMMARY\nData analyst with three years of experience building dashboards, automating reports and \
turning messy data into decisions for retail teams.\n\nEXPERIENCE\n\
Data Analyst - Northwind   Jan 2024 - Present\n\
• Built a Power BI dashboard that tracked sales for 120 stores and cut weekly reporting by 8 hours\n\
• Automated a Python pipeline that cleaned 500,000 records each night with 99.5% accuracy\n\n\
SKILLS\nPython, SQL, Power BI, Tableau\n\nEDUCATION\nB.Tech, Data Science - College   2022\n";
    assert_eq!(doc::resume_verdict(resume), None);
}

#[test]
fn txt_upload_keeps_text() {
    let parsed = parse::parse_document("resume.txt", WRAPPED.as_bytes()).expect("txt should parse");
    assert!(parsed.text.contains("Acme Corp"));
    assert_eq!(parsed.meta.format, "txt");
}
