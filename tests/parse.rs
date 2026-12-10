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
fn txt_upload_keeps_text() {
    let parsed = parse::parse_document("resume.txt", WRAPPED.as_bytes()).expect("txt should parse");
    assert!(parsed.text.contains("Acme Corp"));
    assert_eq!(parsed.meta.format, "txt");
}
