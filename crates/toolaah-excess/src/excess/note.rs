//! FR-87 old-sheet excess note: text only, no quantity or money, cleared by hand.
//! It is not persisted yet and never reaches the ledger (evidence/U1.26/defects.md).

use toolaah_types::{CommodityId, LegalEntityId};

/// An excess figure imported from an old sheet, kept as a note only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldSheetNote {
    legal_entity_id: LegalEntityId,
    commodity_id: CommodityId,
    text: String,
    cleared: bool,
}

impl OldSheetNote {
    /// An uncleared note.
    pub fn new(legal_entity_id: LegalEntityId, commodity_id: CommodityId, text: String) -> Self {
        OldSheetNote {
            legal_entity_id,
            commodity_id,
            text,
            cleared: false,
        }
    }

    /// Marks the note cleared by hand; the only way `cleared` changes.
    pub fn clear(&mut self) {
        self.cleared = true;
    }

    /// The legal company the note is for.
    pub fn legal_entity_id(&self) -> LegalEntityId {
        self.legal_entity_id
    }

    /// The commodity the note is for.
    pub fn commodity_id(&self) -> CommodityId {
        self.commodity_id
    }

    /// The note text as imported.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the note has been cleared.
    pub fn cleared(&self) -> bool {
        self.cleared
    }
}
