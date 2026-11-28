//! U1.30 M15 DO document: renders a delivery order to PDF, with the DO no.
//! defaulted from the linked invoice no. (FR-100; 03-hld-modules §2 M15).
//!
//! # Template contract
//!
//! Each render runs in its own virtual Typst world with no disk, network,
//! package or clock access (`today()` is `none`). It holds exactly:
//!
//! - `/model.json`: the `model` text, unchanged.
//! - `/do_doc.typ`: a fixed prelude that loads `/model.json`, checks it and
//!   exports `model` (the whole object), `invoice_no` and `do_no`.
//! - `/template.typ`: `template.body_typst`, verbatim.
//! - `/assets/<64 lowercase hex of the sha256>`: each asset listed in
//!   `template.asset_shas`, and no other.
//!
//! Any other path is not found. The main file imports `/do_doc.typ`, so the
//! model check runs even for a template that never reads the model, then
//! includes `/template.typ`. A template reads values with
//! `#import "/do_doc.typ": do_no, invoice_no, model` and places images with
//! `image("/assets/<hex>")`.
//!
//! The model is a JSON object with a non-blank string `invoice_no` (the
//! linked invoice no.). A `do_no` that is present and not `null` must be a
//! non-empty string and is used as given. Otherwise `do_no` is the part of
//! `invoice_no` after its last `/`, or all of it when there is no `/`
//! (FR-100: `GST/26-27/77` gives `77`). Other keys pass through in `model`.
//! Model values reach Typst only as data, never as source text.

use std::collections::HashMap;
use std::path::PathBuf;

use toolaah_ports::{DocKind, RenderErr, Template};
use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_pdf::PdfOptions;

/// Largest PDF `DoDoc::render` returns: 10 MB (FR-100; 03-hld-modules §2 M15;
/// 04-lld/01-budgets-pure M15).
pub const MAX_PDF_BYTES: usize = 10 * 1024 * 1024;

const MAIN_PATH: &str = "/main.typ";
const PRELUDE_PATH: &str = "/do_doc.typ";
const TEMPLATE_PATH: &str = "/template.typ";
const MODEL_PATH: &str = "/model.json";
const ASSET_DIR: &str = "/assets/";

/// Runs the prelude (model check) first, then the template.
const MAIN_SRC: &str = "#import \"/do_doc.typ\"\n#include \"/template.typ\"\n";

/// Model check and the FR-100 DO no. default.
const PRELUDE_SRC: &str = r#"#let model = json("/model.json")
#assert(type(model) == dictionary, message: "DO model must be a JSON object")
#let invoice_no = model.at("invoice_no", default: none)
#assert(
  type(invoice_no) == str and invoice_no.trim() != "",
  message: "DO model invoice_no must be a non-blank string",
)
#let do_no = {
  let given = model.at("do_no", default: none)
  if given == none { invoice_no.split("/").last() } else { given }
}
#assert(type(do_no) == str and do_no != "", message: "DO no. must be a non-empty string")
"#;

/// Returns `Err(TooLarge)` when `pdf` is over `MAX_PDF_BYTES`, else `pdf`
/// (FR-100; 03-hld-modules §2 M15; 04-lld/01-budgets-pure M15).
pub fn cap_output(pdf: Vec<u8>) -> Result<Vec<u8>, RenderErr> {
    if pdf.len() > MAX_PDF_BYTES {
        return Err(RenderErr::TooLarge);
    }
    Ok(pdf)
}

/// DO document renderer (FR-100; 03-hld-modules §2 M15). Holds the fonts,
/// assets, Typst library and font book, loaded once; no per-render state.
pub struct DoDoc {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
    assets: HashMap<[u8; 32], Bytes>,
}

impl DoDoc {
    /// Loads `fonts` once (blobs that are not a font are skipped) and keeps
    /// `assets` keyed by the sha256 the caller gives, without re-hashing
    /// (FR-100; 03-hld-modules §2 M15).
    pub fn new(fonts: Vec<Vec<u8>>, assets: Vec<([u8; 32], Vec<u8>)>) -> DoDoc {
        let fonts: Vec<Font> = fonts
            .into_iter()
            .flat_map(|blob| Font::iter(Bytes::new(blob)))
            .collect();
        DoDoc {
            library: LazyHash::new(Library::builder().build()),
            book: LazyHash::new(FontBook::from_fonts(&fonts)),
            fonts,
            assets: assets
                .into_iter()
                .map(|(sha, bytes)| (sha, Bytes::new(bytes)))
                .collect(),
        }
    }

    /// Renders a DO to PDF bytes under the template contract in the module
    /// docs; the M15 port signature (FR-100; 03-hld-modules §2 M15). Errors:
    /// a non-DO `kind` or template, no `body_typst`, a compile or model check
    /// failure, or a failed export give `Template`; the first listed asset
    /// not held gives `Asset(sha)`; output over `MAX_PDF_BYTES` gives
    /// `TooLarge`.
    pub fn render(
        &self,
        kind: DocKind,
        model: &str,
        template: &Template,
    ) -> Result<Vec<u8>, RenderErr> {
        if kind != DocKind::Do || template.kind != DocKind::Do {
            return Err(RenderErr::Template);
        }
        let Some(body) = template.body_typst.as_ref() else {
            return Err(RenderErr::Template);
        };
        let mut assets = Vec::with_capacity(template.asset_shas.len());
        for sha in &template.asset_shas {
            let bytes = self.assets.get(sha).ok_or(RenderErr::Asset(*sha))?;
            assets.push((file_id(&asset_path(sha))?, bytes.clone()));
        }
        let main = file_id(MAIN_PATH)?;
        let world = DoWorld {
            doc: self,
            main,
            sources: [
                Source::new(main, MAIN_SRC.to_owned()),
                Source::new(file_id(PRELUDE_PATH)?, PRELUDE_SRC.to_owned()),
                Source::new(file_id(TEMPLATE_PATH)?, body.clone()),
            ],
            model: (file_id(MODEL_PATH)?, Bytes::from_string(model.to_owned())),
            assets,
        };
        let document = typst::compile(&world)
            .output
            .map_err(|_| RenderErr::Template)?;
        let pdf =
            typst_pdf::pdf(&document, &PdfOptions::default()).map_err(|_| RenderErr::Template)?;
        cap_output(pdf)
    }
}

/// The per-render virtual world of the template contract.
struct DoWorld<'a> {
    doc: &'a DoDoc,
    main: FileId,
    sources: [Source; 3],
    model: (FileId, Bytes),
    assets: Vec<(FileId, Bytes)>,
}

impl World for DoWorld<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.doc.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.doc.book
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        self.sources
            .iter()
            .find(|source| source.id() == id)
            .cloned()
            .ok_or_else(|| not_found(id))
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        std::iter::once(&self.model)
            .chain(&self.assets)
            .find(|(file, _)| *file == id)
            .map(|(_, bytes)| bytes.clone())
            .ok_or_else(|| not_found(id))
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.doc.fonts.get(index).cloned()
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        None
    }
}

fn not_found(id: FileId) -> FileError {
    FileError::NotFound(PathBuf::from(id.vpath().get_with_slash()))
}

fn file_id(path: &str) -> Result<FileId, RenderErr> {
    VirtualPath::new(path)
        .map(|vpath| RootedPath::new(VirtualRoot::Project, vpath).intern())
        .map_err(|_| RenderErr::Template)
}

/// `/assets/` plus the 64 lowercase hex digits of `sha`.
fn asset_path(sha: &[u8; 32]) -> String {
    let mut path = String::with_capacity(ASSET_DIR.len() + 64);
    path.push_str(ASSET_DIR);
    for byte in sha {
        for nibble in [byte >> 4, byte & 0x0f] {
            path.extend(char::from_digit(u32::from(nibble), 16));
        }
    }
    path
}
