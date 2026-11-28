//! U1.29: the sealed Typst world and the generic `TypstRenderer` (M15,
//! 04-lld/01-budgets-pure M15, ADR-016, FR-121).
//!
//! # Naming contract (used by U1.30, U1.31 and U1.33)
//! - The main source is `template.body_typst`.
//! - The model JSON text (the port's `model` argument) is the virtual file
//!   `/model.json`; templates read it with `json("/model.json")`.
//! - Asset `n` (0-based index into `template.asset_shas`) is the virtual file
//!   `/assets/<n>`, with no extension; templates place it with
//!   `image("/assets/<n>")`. Typst detects the format from the bytes, so SVG,
//!   PNG and JPEG all work.
//! - The template body never names a sha. An image change only changes
//!   `asset_shas` (a new template version), so the body stays the same and old
//!   versions keep rendering their own images.
//!
//! # Sealed
//! The world answers `source` and `file` only from memory: the body, the model
//! and the listed assets. It has no disk, network, environment, clock or
//! package access. `today()` is `None`, `@preview/...` imports and every other
//! path are file errors, and the PDF carries no timestamp, so the same inputs
//! give byte-identical output.
//!
//! # Errors (`RenderErr` only)
//! - `Asset(sha)`: a listed sha is missing from the asset set, or its bytes are
//!   not a format Typst detects. Checked before compiling, in list order; the
//!   first offending sha is reported.
//! - `Template`: no `body_typst`, a compile or layout failure, an invalid
//!   `/model.json` read, an unknown path or an out-of-range `/assets/<n>`.
//! - `TooLarge`: the PDF is over [`MAX_PDF_BYTES`] ([`check_size`], applied to
//!   every render).

use std::collections::HashMap;

use toolaah_ports::{DocKind, Render, RenderErr, Template};
use typst::diag::{FileError, FileResult, SourceResult, Warned};
use typst::foundations::{Bytes, Datetime, Duration, Output};
use typst::layout::{Frame, FrameItem};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::visualize::{ImageFormat, ImageKind};
use typst::{Library, LibraryExt, World};
use typst_pdf::PdfOptions;

/// Output cap: a PDF over 10 MB is `RenderErr::TooLarge` (04-lld/01-budgets-pure M15).
pub const MAX_PDF_BYTES: usize = 10 * 1024 * 1024;

/// Virtual path of the main source.
const MAIN_PATH: &str = "/template.typ";
/// Virtual path of the model JSON.
const MODEL_PATH: &str = "/model.json";
/// Virtual directory of the positional assets.
const ASSETS_DIR: &str = "/assets/";

/// Renders any template with a `body_typst` to PDF. The Typst library, font
/// book and fonts are built once and reused by every render.
pub struct TypstRenderer {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
    assets: HashMap<[u8; 32], Bytes>,
}

impl TypstRenderer {
    /// Builds the renderer from font files and a sha-to-bytes asset set.
    /// Unparseable fonts are skipped; asset shas are trusted, not re-hashed.
    pub fn new(fonts: Vec<Vec<u8>>, assets: HashMap<[u8; 32], Vec<u8>>) -> TypstRenderer {
        let fonts: Vec<Font> = fonts
            .into_iter()
            .flat_map(|data| Font::iter(Bytes::new(data)))
            .collect();
        TypstRenderer {
            library: LazyHash::new(Library::default()),
            book: LazyHash::new(FontBook::from_fonts(&fonts)),
            fonts,
            assets: assets
                .into_iter()
                .map(|(sha, data)| (sha, Bytes::new(data)))
                .collect(),
        }
    }

    /// Source bytes of every image the compiled document places, in page and
    /// frame order. PDF-page images, whose source Typst does not expose, are
    /// listed as empty.
    pub fn placed_images(
        &self,
        model: &str,
        template: &Template,
    ) -> Result<Vec<Vec<u8>>, RenderErr> {
        let world = self.world(model, template)?;
        let doc = document(typst_pdf::pdf, &world)
            .output
            .map_err(|_| RenderErr::Template)?;
        let mut images = Vec::new();
        for page in doc.pages() {
            collect_images(&page.frame, &mut images);
        }
        Ok(images)
    }

    /// The per-render world: checks the listed assets, then seals the body,
    /// the model and the assets in memory.
    fn world(&self, model: &str, template: &Template) -> Result<Sealed<'_>, RenderErr> {
        let mut assets = Vec::with_capacity(template.asset_shas.len());
        for sha in &template.asset_shas {
            let data = self.assets.get(sha).ok_or(RenderErr::Asset(*sha))?;
            if ImageFormat::detect(data).is_none() {
                return Err(RenderErr::Asset(*sha));
            }
            assets.push(data.clone());
        }
        let body = template.body_typst.clone().ok_or(RenderErr::Template)?;
        let main = file_id(MAIN_PATH)?;
        Ok(Sealed {
            base: self,
            main,
            source: Source::new(main, body),
            model: Bytes::from_string(model.to_owned()),
            assets,
        })
    }
}

impl Render for TypstRenderer {
    fn render(
        &self,
        _kind: DocKind,
        model: &str,
        template: &Template,
    ) -> Result<Vec<u8>, RenderErr> {
        let world = self.world(model, template)?;
        let doc = document(typst_pdf::pdf, &world)
            .output
            .map_err(|_| RenderErr::Template)?;
        let pdf = typst_pdf::pdf(&doc, &PdfOptions::default()).map_err(|_| RenderErr::Template)?;
        check_size(pdf)
    }
}

/// Returns the PDF unchanged, or `TooLarge` when it is over [`MAX_PDF_BYTES`].
pub fn check_size(pdf: Vec<u8>) -> Result<Vec<u8>, RenderErr> {
    if pdf.len() > MAX_PDF_BYTES {
        return Err(RenderErr::TooLarge);
    }
    Ok(pdf)
}

/// Compiles the world to the document type `export` takes. The paged
/// document type lives in `typst-layout`, which this crate does not depend
/// on, so it is inferred from `typst_pdf::pdf` instead of named.
fn document<T: Output>(
    _export: fn(&T, &PdfOptions) -> SourceResult<Vec<u8>>,
    world: &dyn World,
) -> Warned<SourceResult<T>> {
    typst::compile::<T>(world)
}

fn collect_images(frame: &Frame, images: &mut Vec<Vec<u8>>) {
    for (_, item) in frame.items() {
        match item {
            FrameItem::Group(group) => collect_images(&group.frame, images),
            FrameItem::Image(image, _, _) => images.push(match image.kind() {
                ImageKind::Raster(raster) => raster.data().to_vec(),
                ImageKind::Svg(svg) => svg.data().to_vec(),
                ImageKind::Pdf(_) => Vec::new(),
            }),
            _ => {}
        }
    }
}

fn file_id(path: &str) -> Result<FileId, RenderErr> {
    let vpath = VirtualPath::new(path).map_err(|_| RenderErr::Template)?;
    Ok(RootedPath::new(VirtualRoot::Project, vpath).intern())
}

/// One render's world. It reads nothing outside itself and the base.
struct Sealed<'a> {
    base: &'a TypstRenderer,
    main: FileId,
    source: Source,
    model: Bytes,
    assets: Vec<Bytes>,
}

impl Sealed<'_> {
    fn lookup(&self, id: FileId) -> Option<Bytes> {
        if id == self.main {
            return Some(Bytes::from_string(self.source.text().to_owned()));
        }
        if !matches!(id.root(), VirtualRoot::Project) {
            return None;
        }
        let path = id.vpath().get_with_slash();
        if path == MODEL_PATH {
            return Some(self.model.clone());
        }
        let digits = path.strip_prefix(ASSETS_DIR)?;
        let n: usize = digits.parse().ok()?;
        if n.to_string() != digits {
            return None;
        }
        self.assets.get(n).cloned()
    }
}

impl World for Sealed<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.base.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.base.book
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main {
            return Ok(self.source.clone());
        }
        Err(not_found(id))
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.lookup(id).ok_or_else(|| not_found(id))
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.base.fonts.get(index).cloned()
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        None
    }
}

fn not_found(id: FileId) -> FileError {
    FileError::NotFound(id.vpath().get_with_slash().into())
}
