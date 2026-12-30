//! CR-212 (ADR-051 rulings 1-5): the features prod runs disabled, and the one error they answer.
//!
//! - **Error.** [`not_enabled`] is 1001 `VALIDATION` (HTTP 422) with a fixed detail and exactly one
//!   `FieldErr` `<path>` / `not_enabled`; [`is_not_enabled`] matches it for one path. It is never
//!   `BUSY` (3004), which the outbox retries, and it adds no error code. Paths: [`SHEET`],
//!   [`RECON_EOD`] and [`VAULT_EMAIL`].
//! - **Settings.** [`disabled`] is true only when `Settings::get(key)` is `Ok` and its value parses
//!   as the JSON string `"disabled"`; a missing key, an `Err`, other JSON or any other string is
//!   false. The keys are `features.sheet` and `features.recon_eod`, the same text as their paths.
//! - **[`DisabledSheet`]** (M27): every method is the [`SHEET`] error, never `Ok`.
//! - **[`DisabledMail`]** (M17): the vault `MailTransport`; it sends nothing and is the
//!   [`VAULT_EMAIL`] error, which `toolaah-vault` passes through `PgVaultDelivery` unchanged.
//!
//! `wire/recon_sheet_vault.rs` wires them; the Recon over the nightly checks lives there too.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

use serde_json::Value;
use toolaah_ports::{Error, ErrorCode, FieldErr, Settings, Sheet, WriteCtx};
use toolaah_vault::senders::{Mail, MailTransport};

use crate::state::BoxFut;

/// Path and Settings key of the disabled Sheet (M27).
pub const SHEET: &str = "features.sheet";
/// Path and Settings key of the disabled EOD recon upload (M19).
pub const RECON_EOD: &str = "features.recon_eod";
/// Path of the disabled vault email delivery (M17).
pub const VAULT_EMAIL: &str = "vault.email";
/// Detail of the [`SHEET`] error.
pub const SHEET_DETAIL: &str = "not enabled: Sheet (M27) is disabled";
/// Detail of the [`RECON_EOD`] error.
pub const EOD_DETAIL: &str = "not enabled: EOD recon upload is disabled";
/// Detail of the [`VAULT_EMAIL`] error.
pub const EMAIL_DETAIL: &str = "not enabled: vault email delivery (no approved mail crate)";
/// The `fields[].rule` of the error.
const RULE: &str = "not_enabled";

/// 1001 `VALIDATION` with `detail` and one field `path` / `not_enabled`.
pub fn not_enabled(path: &'static str, detail: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, detail);
    err.fields.push(FieldErr::new(path, RULE));
    err
}

/// Whether `e` is the [`not_enabled`] error of `path`: code `VALIDATION` and a field `path` /
/// `not_enabled`.
pub fn is_not_enabled(e: &Error, path: &str) -> bool {
    e.code == ErrorCode::Validation && e.fields.iter().any(|f| f.path == path && f.rule == RULE)
}

/// Whether Settings key `key` holds exactly the JSON string `"disabled"`.
pub fn disabled(settings: &dyn Settings, key: &str) -> bool {
    settings
        .get(key)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s.value).ok())
        .is_some_and(|v| v.as_str() == Some("disabled"))
}

/// The disabled M27 Sheet: every call is the [`SHEET`] error.
#[derive(Clone, Copy, Debug, Default)]
pub struct DisabledSheet;

fn sheet_off<'a, T>() -> BoxFut<'a, T> {
    Box::pin(async { Err(not_enabled(SHEET, SHEET_DETAIL)) })
}

// Hand-written `async_trait` shape: `async-trait` is a dev-dependency of core-bin only.
impl Sheet for DisabledSheet {
    fn mirror<'life0, 'async_trait>(&'life0 self, _payload: String) -> BoxFut<'async_trait, ()>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        sheet_off()
    }

    fn import<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _ctx: &'life1 WriteCtx,
    ) -> BoxFut<'async_trait, ()>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        sheet_off()
    }

    fn shadow_diff<'life0, 'async_trait>(&'life0 self) -> BoxFut<'async_trait, u32>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        sheet_off()
    }

    fn rollback<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _ctx: &'life1 WriteCtx,
    ) -> BoxFut<'async_trait, ()>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        sheet_off()
    }
}

/// The vault mail transport while no mail crate is approved: sends nothing, [`VAULT_EMAIL`] error.
#[derive(Clone, Copy, Debug, Default)]
pub struct DisabledMail;

impl MailTransport for DisabledMail {
    async fn send(&self, _mail: Mail) -> Result<(), Error> {
        Err(not_enabled(VAULT_EMAIL, EMAIL_DETAIL))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use std::collections::HashMap;

    use toolaah_ports::Setting;
    use toolaah_types::Version;

    use super::*;

    /// Settings over a fixed map of JSON texts; a missing key is `NOT_FOUND`.
    struct Map(HashMap<&'static str, &'static str>);

    impl Settings for Map {
        fn get(&self, key: &str) -> Result<Setting, Error> {
            self.0
                .get(key)
                .map(|v| Setting::new(key, Version::INITIAL, *v))
                .ok_or_else(|| Error::new(ErrorCode::NotFound, "setting key not found"))
        }

        fn set<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _ctx: &'life1 WriteCtx,
            _key: &'life2 str,
            _expected: Version,
            _value: String,
        ) -> BoxFut<'async_trait, Setting>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async { Err(Error::new(ErrorCode::Internal, "read-only")) })
        }
    }

    fn with(value: &'static str) -> Map {
        Map(HashMap::from([(SHEET, value)]))
    }

    #[test]
    fn disabled_is_only_the_json_string_disabled() {
        assert!(disabled(&with(r#""disabled""#), SHEET));
        assert!(disabled(&with(" \"disabled\"\n"), SHEET), "JSON whitespace");
        for other in [
            r#""enabled""#,
            r#""Disabled""#,
            r#""disabled ""#,
            r#"{"v": "disabled"}"#,
            r#"["disabled"]"#,
            "disabled",
            "true",
            "null",
            "",
        ] {
            assert!(!disabled(&with(other), SHEET), "{other:?}");
        }
        assert!(!disabled(&with(r#""disabled""#), RECON_EOD), "missing key");
        assert!(!disabled(&Map(HashMap::new()), SHEET), "Err");
    }

    #[test]
    fn not_enabled_matches_its_path_only() {
        let e = not_enabled(SHEET, SHEET_DETAIL);
        assert_eq!(
            (e.code, e.detail.as_ref()),
            (ErrorCode::Validation, SHEET_DETAIL)
        );
        assert_eq!(e.fields.len(), 1);
        assert!(is_not_enabled(&e, SHEET));
        assert!(!is_not_enabled(&e, RECON_EOD));
        let mut busy = Error::new(ErrorCode::Busy, SHEET_DETAIL);
        busy.fields.push(FieldErr::new(SHEET, RULE));
        assert!(!is_not_enabled(&busy, SHEET), "BUSY is never not-enabled");
        let mut other_rule = Error::new(ErrorCode::Validation, SHEET_DETAIL);
        other_rule.fields.push(FieldErr::new(SHEET, "required"));
        assert!(!is_not_enabled(&other_rule, SHEET));
        assert!(!is_not_enabled(
            &Error::new(ErrorCode::Validation, "x"),
            SHEET
        ));
    }
}
