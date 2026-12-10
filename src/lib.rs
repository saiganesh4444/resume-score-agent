//! ResumeScore library: parsing, document model, scoring and the AI judge.
//!
//! The binary in `main.rs` is a thin axum wrapper around these modules, and the
//! integration tests in `tests/` call them directly.

pub mod agent;
pub mod ai;
pub mod doc;
pub mod parse;
pub mod score;
