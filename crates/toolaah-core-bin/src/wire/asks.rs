//! ORDER: 35
//! Wires the M20 `Asks` slot (CR-141; evidence/U2.07/defects.md row 2). With `Deps.pg` present
//! and a valid Settings `default_issuer`, `Asks` is `OpenAnswer<PgAskStore>` (CR-068) on the
//! `PgDb` reads pool, with the ASK question-number series of that issuer, as `wire/docs.rs` builds
//! it for `DoService`. The issuer is read from the snapshot at wire time (no I/O; a change needs a
//! restart). Without a valid key, without a `PgDb` or without the `postgres` feature the slot stays
//! unset (exit 4 in prod), never on a fallback issuer.
//! `Recon` and `Sheet` stay unset: neither impl can be built from `Deps`/`PgDb` (no `UploadReader`
//! and no sheet-side stores), see evidence/CR-141/defects.md.

#[cfg(feature = "postgres")]
use std::sync::Arc;

#[cfg(feature = "postgres")]
use toolaah_asks::open_answer::OpenAnswer;
#[cfg(feature = "postgres")]
use toolaah_asks::pg::PgAskStore;
#[cfg(feature = "postgres")]
use toolaah_delivery::pg::DEFAULT_ISSUER_KEY;
#[cfg(feature = "postgres")]
use toolaah_ports::Settings;
#[cfg(feature = "postgres")]
use toolaah_types::IssuerId;

use crate::state::{Deps, StateBuilder};

/// Sets `Asks` from `d` (module doc); no I/O, the pools are lazy.
pub fn wire(b: &mut StateBuilder, d: &Deps) {
    #[cfg(feature = "postgres")]
    if let Some(pg) = &d.pg {
        match default_issuer(d.settings.as_ref()) {
            Some(issuer) => {
                b.set_asks(Arc::new(OpenAnswer::new(PgAskStore::new(
                    pg.reads().clone(),
                    issuer,
                ))));
            }
            None => eprintln!("toolaah-core-bin: Asks unset: no valid default_issuer setting"),
        }
    }
    // Without the `postgres` feature there is no `PgAskStore`: the slot stays unset.
    #[cfg(not(feature = "postgres"))]
    let _ = (d, b);
}

/// The Settings `default_issuer` by the `wire/docs.rs` rule: a JSON integer or a JSON string of
/// digits, above 0. `None` when missing or not an issuer id.
#[cfg(feature = "postgres")]
fn default_issuer(settings: &dyn Settings) -> Option<IssuerId> {
    let text = settings.get(DEFAULT_ISSUER_KEY).ok()?.value;
    let text = text.trim();
    let raw = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(text);
    raw.parse::<i64>()
        .ok()
        .filter(|i| *i > 0)
        .map(IssuerId::new)
}
