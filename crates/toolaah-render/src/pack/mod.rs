//! U1.33 (M15): DO pack: packing list and authority letter renders, and the
//! four-part pack check (FR-118; 03-hld-modules §2 M15).
//!
//! Pure: no I/O, clock, env, randomness, globals or logging. Every `Err`
//! returns no bytes and leaves the inputs (taken by shared reference) as
//! they were.
//!
//! # Compile seam
//!
//! [`render_pack_doc`] has the shape of `Render::render` plus a
//! [`PackCompile`] seam, so the crate's `Render` impl calls it without type
//! conversion. The seam gets the template source (`template.body_typst`,
//! byte for byte), the validated model JSON text as data, and
//! `template.asset_shas`. It returns the document bytes, or
//! `RenderErr::Asset(sha)` for a missing template asset. Model values are
//! never spliced into the Typst source; the world (U1.29) exposes the model
//! to the template as data. This module builds no Typst world and loads no
//! fonts. Output over [`MAX_OUTPUT_BYTES`] is `RenderErr::TooLarge`.
//!
//! # Model shapes
//!
//! Parsing is strict: every key is required, unknown keys are refused and
//! every string is non-empty. Anything else is `RenderErr::Template`.
//!
//! - `DocKind::PackingList`: `{ "do_no": string, "invoice_no": string,
//!   "bars": [ { "bar_no": string, "weight": string } ] }`. `bars` is
//!   non-empty; `weight` matches `^-?[0-9]+$` and fits an i64 (weight at
//!   1e-4, the `doc_extract.schema.json` bar shape).
//! - `DocKind::AuthorityLetter`: `{ "do_no": string, "party_name": string,
//!   "collector_name": string, "collector_id_last4": string }`.
//!   `collector_id_last4` is exactly 4 ASCII digits (FR-90: Aadhaar last-4
//!   only).
//!
//! # Pack
//!
//! [`assemble_pack`] returns exactly four parts in the fixed order DO,
//! packing list, authority letter, collector ID ([`PackPart::ORDER`]). An
//! empty slot is [`PackErr::Missing`] naming the first missing part in that
//! order. The collector ID is a stored image checked by sha256 through an
//! [`AssetLookup`]; an unknown sha is `PackErr::Render(RenderErr::Asset(sha))`.
//! M16 maps `PackErr::Missing` to `BLOCKED_DO` (2006); this module adds no
//! error codes.

mod assemble;
mod model;

use toolaah_ports::{DocKind, RenderErr, Template};

pub use assemble::{AssetLookup, Pack, PackErr, PackInput, PackPart, PartRef, assemble_pack};

/// Output cap for one rendered document: 10 MiB (04-lld/01-budgets-pure M15).
pub const MAX_OUTPUT_BYTES: usize = 10 * 1024 * 1024;

/// Compile seam: Typst source plus model data to document bytes (U1.29's
/// world implements it at integration).
pub trait PackCompile {
    /// Compiles `source` with the validated `model` JSON text as data.
    /// A missing template asset is `RenderErr::Asset(sha)`.
    fn compile(&self, source: &str, model: &str, assets: &[[u8; 32]])
    -> Result<Vec<u8>, RenderErr>;
}

/// Renders a packing list or authority letter, as `Render::render` does for
/// those kinds (FR-118). Other kinds, a `template.kind` that differs from
/// `kind`, no `body_typst` or a model that breaks its shape are
/// `RenderErr::Template`, and the seam is not called.
pub fn render_pack_doc(
    kind: DocKind,
    model: &str,
    template: &Template,
    compile: &dyn PackCompile,
) -> Result<Vec<u8>, RenderErr> {
    if template.kind != kind {
        return Err(RenderErr::Template);
    }
    let source = template.body_typst.as_deref().ok_or(RenderErr::Template)?;
    match kind {
        DocKind::PackingList => model::check_packing_list(model)?,
        DocKind::AuthorityLetter => model::check_authority_letter(model)?,
        _ => return Err(RenderErr::Template),
    }
    let bytes = compile.compile(source, model, &template.asset_shas)?;
    if bytes.len() > MAX_OUTPUT_BYTES {
        return Err(RenderErr::TooLarge);
    }
    Ok(bytes)
}
