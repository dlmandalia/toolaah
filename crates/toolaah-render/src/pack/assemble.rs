//! Four-part DO pack check (FR-118).

use std::fmt;

use toolaah_ports::RenderErr;

/// One part of a DO pack (FR-118).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PackPart {
    /// The rendered DO (U1.30).
    Do,
    /// The rendered packing list.
    PackingList,
    /// The rendered authority letter.
    AuthorityLetter,
    /// The collector's stored ID image.
    CollectorId,
}

impl PackPart {
    /// The fixed pack order (FR-118).
    pub const ORDER: [PackPart; 4] = [
        PackPart::Do,
        PackPart::PackingList,
        PackPart::AuthorityLetter,
        PackPart::CollectorId,
    ];
}

/// A borrowed reference to one part: its sha256 and optionally its bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PartRef<'a> {
    /// sha256 of the part (03-hld-channels §1: media by sha256 ref).
    pub sha: [u8; 32],
    /// The part's bytes, when the caller has them.
    pub bytes: Option<&'a [u8]>,
}

/// Prints the sha and byte count only, never the bytes (ID image hygiene).
impl fmt::Debug for PartRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PartRef")
            .field("sha", &self.sha)
            .field("bytes_len", &self.bytes.map(<[u8]>::len))
            .finish()
    }
}

/// Pack input: one slot per part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PackInput<'a> {
    /// The DO.
    pub do_doc: Option<PartRef<'a>>,
    /// The packing list.
    pub packing_list: Option<PartRef<'a>>,
    /// The authority letter.
    pub authority_letter: Option<PartRef<'a>>,
    /// The collector ID image.
    pub collector_id: Option<PartRef<'a>>,
}

/// An assembled pack: exactly four parts in [`PackPart::ORDER`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pack<'a> {
    parts: [(PackPart, PartRef<'a>); 4],
}

impl<'a> Pack<'a> {
    /// The four parts in the fixed order DO, packing list, authority
    /// letter, collector ID.
    pub fn parts(&self) -> &[(PackPart, PartRef<'a>); 4] {
        &self.parts
    }
}

/// Pack assembly failure. Carries no names, ID numbers or image bytes.
///
/// M16 maps `Missing` to `BLOCKED_DO` (2006, 04-lld/00-error-codes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackErr {
    /// A part is missing: the first empty slot in [`PackPart::ORDER`].
    Missing(PackPart),
    /// A render failure; `Asset(sha)` when the collector ID image is unknown.
    Render(RenderErr),
}

/// Caller-supplied store of collector ID images, keyed by sha256.
pub trait AssetLookup {
    /// The image bytes for `sha`, or `None` if there is no such image.
    fn lookup(&self, sha: &[u8; 32]) -> Option<&[u8]>;
}

/// Checks all four parts are present and the collector ID image exists,
/// and returns them in the fixed order (FR-118).
pub fn assemble_pack<'a>(
    input: &PackInput<'a>,
    ids: &dyn AssetLookup,
) -> Result<Pack<'a>, PackErr> {
    let slot = |part, r: Option<PartRef<'a>>| r.map(|r| (part, r)).ok_or(PackErr::Missing(part));
    let do_doc = slot(PackPart::Do, input.do_doc)?;
    let packing_list = slot(PackPart::PackingList, input.packing_list)?;
    let authority_letter = slot(PackPart::AuthorityLetter, input.authority_letter)?;
    let collector_id = slot(PackPart::CollectorId, input.collector_id)?;
    let sha = collector_id.1.sha;
    ids.lookup(&sha)
        .ok_or(PackErr::Render(RenderErr::Asset(sha)))?;
    Ok(Pack {
        parts: [do_doc, packing_list, authority_letter, collector_id],
    })
}
