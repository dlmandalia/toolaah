//! U1.82 (M30): job C (`allot_extract`) prompt v1 and its golden set.
//!
//! The files live in `prompts/job_c/v1`; the text and schema are copied from
//! `docs/ai-prompts.md` §3 and §6. The crate has no JSON Schema library and
//! no `toolaah-ports` dependency, so every check here is written by hand.
#![forbid(unsafe_code)]

mod loader;
mod prompts_job_c;
mod validate;
