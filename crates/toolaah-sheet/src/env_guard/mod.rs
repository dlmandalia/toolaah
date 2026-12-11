//! M33 start-up env guard (U2.49; 04-lld/08-delta-v042-budgets.md §4, W6): outside
//! production the sheet mirror must be a TEST COPY, never the live sheet.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fmt;

/// Why start-up is refused. The message never names a sheet id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvGuardError {
    /// Non-production `sheet_mirror` id equals `live_sheet_id`.
    MirrorIsLiveSheet,
}

impl fmt::Display for EnvGuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EnvGuardError::MirrorIsLiveSheet => {
                f.write_str("non-production sheet mirror is the live sheet")
            }
        }
    }
}

impl std::error::Error for EnvGuardError {}

/// Refuses a non-production start whose mirror id equals the live sheet id (trimmed,
/// case-sensitive). Production is always allowed.
pub fn check_sheet_mirror(
    production: bool,
    sheet_mirror_id: &str,
    live_sheet_id: &str,
) -> Result<(), EnvGuardError> {
    if !production && sheet_mirror_id.trim() == live_sheet_id.trim() {
        return Err(EnvGuardError::MirrorIsLiveSheet);
    }
    Ok(())
}
