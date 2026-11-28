//! U1.38 M17 `TemplateStore`: templates per kind, vault and issuer, append-only
//! versions (FR-119, FR-121; sql/0004 `template`; 03-hld-modules §2 M17).
//!
//! A change is a new `ver`; stored versions are never edited or removed, so an
//! issued doc keeps resolving the `ver` it was pinned to. `None` vault or issuer
//! is its own key (`unique nulls not distinct`), never a fallback.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::collections::HashMap;
use std::sync::RwLock;

use toolaah_ports::{DocKind, Error, ErrorCode, Template, TemplateStore};
use toolaah_types::{IssuerId, TemplateId, VaultId};

/// Lookup key: (`kind`, `vault_id`, `issuer_id`), exact match only.
type Key = (DocKind, Option<VaultId>, Option<IssuerId>);

/// Fields of a new template version; the store assigns `id` and `ver`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateDraft {
    /// `kind` (sql/0004 `template`).
    pub kind: DocKind,
    /// `vault_id` (sql/0004 `template`).
    pub vault_id: Option<VaultId>,
    /// `issuer_id` (sql/0004 `template`).
    pub issuer_id: Option<IssuerId>,
    /// `body_typst` (sql/0004 `template`).
    pub body_typst: Option<String>,
    /// `xlsx_layout` as JSON text (sql/0004 `template`).
    pub xlsx_layout: Option<String>,
    /// `asset_shas`: opaque image hashes (logo, letterhead, stamp, signature), order kept.
    pub asset_shas: Vec<[u8; 32]>,
}

impl TemplateDraft {
    /// Draft with no body, layout or assets.
    pub fn new(
        kind: DocKind,
        vault_id: Option<VaultId>,
        issuer_id: Option<IssuerId>,
    ) -> TemplateDraft {
        TemplateDraft {
            kind,
            vault_id,
            issuer_id,
            body_typst: None,
            xlsx_layout: None,
            asset_shas: Vec::new(),
        }
    }
}

#[derive(Debug, Default)]
struct Inner {
    /// Versions per key in `ver` order (index `i` holds `ver = i + 1`).
    versions: HashMap<Key, Vec<Template>>,
    /// Last `TemplateId` handed out; 0 before the first append.
    last_id: i64,
}

/// In-memory, append-only template store behind a `RwLock`.
#[derive(Debug, Default)]
pub struct TemplateRepo {
    inner: RwLock<Inner>,
}

fn poisoned() -> Error {
    Error::new(ErrorCode::Internal, "template store lock poisoned")
}

fn not_found() -> Error {
    Error::new(ErrorCode::NotFound, "template not found")
}

impl TemplateRepo {
    /// Empty store.
    pub fn new() -> TemplateRepo {
        TemplateRepo::default()
    }

    /// Adds the next version of the draft's key and returns it.
    ///
    /// `expected_ver` is the optimistic lock: `None` means the key must not
    /// exist yet, `Some(v)` means its current max `ver` must be `v`; a mismatch
    /// is `VERSION_STALE`. Every `Err` leaves the store unchanged.
    pub fn append(
        &self,
        draft: TemplateDraft,
        expected_ver: Option<i32>,
    ) -> Result<Template, Error> {
        let mut inner = self.inner.write().map_err(|_| poisoned())?;
        let key = (draft.kind, draft.vault_id, draft.issuer_id);
        let current = inner
            .versions
            .get(&key)
            .and_then(|v| v.last())
            .map(|t| t.ver);
        if current != expected_ver {
            return Err(Error::new(
                ErrorCode::VersionStale,
                format!("template ver is {current:?}, expected {expected_ver:?}"),
            ));
        }
        let ver = match current {
            Some(v) => v
                .checked_add(1)
                .ok_or_else(|| Error::new(ErrorCode::Internal, "template ver overflow"))?,
            None => 1,
        };
        let id = inner
            .last_id
            .checked_add(1)
            .ok_or_else(|| Error::new(ErrorCode::Internal, "template id overflow"))?;

        let mut template = Template::new(TemplateId::new(id), draft.kind, ver);
        template.vault_id = draft.vault_id;
        template.issuer_id = draft.issuer_id;
        template.body_typst = draft.body_typst;
        template.xlsx_layout = draft.xlsx_layout;
        template.asset_shas = draft.asset_shas;

        inner.last_id = id;
        inner
            .versions
            .entry(key)
            .or_default()
            .push(template.clone());
        Ok(template)
    }

    /// The stored version `ver` of a key, active or older; `NOT_FOUND` if absent.
    pub fn version(
        &self,
        kind: DocKind,
        vault_id: Option<VaultId>,
        issuer_id: Option<IssuerId>,
        ver: i32,
    ) -> Result<Template, Error> {
        let inner = self.inner.read().map_err(|_| poisoned())?;
        inner
            .versions
            .get(&(kind, vault_id, issuer_id))
            .and_then(|v| v.iter().find(|t| t.ver == ver))
            .cloned()
            .ok_or_else(not_found)
    }
}

impl TemplateStore for TemplateRepo {
    fn active(
        &self,
        kind: DocKind,
        vault_id: Option<VaultId>,
        issuer_id: Option<IssuerId>,
    ) -> Result<Template, Error> {
        let inner = self.inner.read().map_err(|_| poisoned())?;
        inner
            .versions
            .get(&(kind, vault_id, issuer_id))
            .and_then(|v| v.last())
            .cloned()
            .ok_or_else(not_found)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn templates_poisoned_lock_is_internal() {
        let repo = Arc::new(TemplateRepo::new());
        let draft = TemplateDraft::new(DocKind::Do, None, None);
        assert!(repo.append(draft.clone(), None).is_ok());
        let held = Arc::clone(&repo);
        let joined = std::thread::spawn(move || {
            let _guard = held.inner.write();
            std::panic::resume_unwind(Box::new("poison the lock"));
        })
        .join();
        assert!(joined.is_err());

        let code = |r: Result<Template, Error>| r.err().map(|e| e.code);
        assert_eq!(
            code(repo.active(DocKind::Do, None, None)),
            Some(ErrorCode::Internal)
        );
        assert_eq!(
            code(repo.version(DocKind::Do, None, None, 1)),
            Some(ErrorCode::Internal)
        );
        assert_eq!(code(repo.append(draft, Some(1))), Some(ErrorCode::Internal));
    }
}
