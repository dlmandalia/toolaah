//! Global send gate: fail closed, approval text to open, each open/close bumps `gate_version`
//! (FR-133; AT-FR-133-a; ADR-021 V13; 04-lld/06-delta-v032-data.md §3).

use toolaah_ports::{Error, ErrorCode};
use toolaah_settings::outbound_gate::{
    DEFAULT_GATE, Gate, GateState, OUTBOUND_GATE_KEY, close_gate, open_gate, read_gate,
};

use crate::{
    FakeSettings, TestResult, block_on, check_validation, ctx, eq, expect_err, ok, seed_line,
    sql_0203, v,
};

fn state_of(value: &str) -> Result<Gate, String> {
    let fake = FakeSettings::default();
    fake.put(OUTBOUND_GATE_KEY, 4, value)?;
    ok(read_gate(&fake))
}

#[test]
fn at_fr_133_a_gate_reads_closed_with_no_row_or_garbage() -> TestResult {
    let fake = FakeSettings::default();
    eq("no row", ok(read_gate(&fake))?, DEFAULT_GATE)?;
    eq("default", DEFAULT_GATE.state, GateState::Closed)?;
    eq("default version", DEFAULT_GATE.gate_version, None)?;

    for garbage in [
        "not json",
        "",
        r#"{"state":"open"}"#,
        r#"{"state":"Open"}"#,
        r#""OPEN""#,
        r#"["OPEN"]"#,
        r#"{"state":true}"#,
        r#"{"gate":"OPEN"}"#,
        r#"{"state":"CLOSED"}"#,
        "null",
    ] {
        let gate = state_of(garbage)?;
        eq(garbage, gate.state, GateState::Closed)?;
        eq(garbage, gate.gate_version, Some(v(4)))?;
    }
    let open = state_of(r#"{"state":"OPEN","approval_text":"ok"}"#)?;
    eq("open", open.state, GateState::Open)?;
    Ok(())
}

#[test]
fn outbound_gate_read_error_is_err_never_open() -> TestResult {
    let fake = FakeSettings::default();
    fake.put(
        OUTBOUND_GATE_KEY,
        2,
        r#"{"state":"OPEN","approval_text":"ok"}"#,
    )?;
    fake.fail_get(Error::new(ErrorCode::Busy, "db down"))?;
    let err = expect_err(read_gate(&fake))?;
    eq("code", err.code, ErrorCode::Busy)
}

#[test]
fn outbound_gate_default_closed_open_close_bumps_gate_version() -> TestResult {
    let fake = FakeSettings::default();
    fake.put(OUTBOUND_GATE_KEY, 1, r#"{"state":"CLOSED"}"#)?;
    let before = ok(read_gate(&fake))?;
    eq("seeded", before.state, GateState::Closed)?;
    let ver = before.gate_version.ok_or("seeded row has no version")?;

    for blank in ["", "   ", "\t\n"] {
        let err = expect_err(block_on(open_gate(&fake, &ctx(), ver, blank)))?;
        check_validation(&err, OUTBOUND_GATE_KEY)?;
    }
    eq("set calls after blank opens", fake.sets()?.len(), 0)?;

    let opened = ok(block_on(open_gate(
        &fake,
        &ctx(),
        ver,
        "  Dipen ok 04-12  ",
    )))?;
    eq("open version", opened, v(2))?;
    let gate = ok(read_gate(&fake))?;
    eq(
        "after open",
        gate,
        Gate {
            state: GateState::Open,
            gate_version: Some(v(2)),
        },
    )?;
    let stored = fake.value(OUTBOUND_GATE_KEY)?.ok_or("no stored value")?;
    let json: serde_json::Value =
        serde_json::from_str(&stored).map_err(|e| format!("stored {stored:?}: {e}"))?;
    eq("stored state", json["state"].as_str(), Some("OPEN"))?;
    eq(
        "stored approval",
        json["approval_text"].as_str(),
        Some("Dipen ok 04-12"),
    )?;

    let closed = ok(block_on(close_gate(&fake, &ctx(), opened)))?;
    eq("close version", closed, v(3))?;
    eq(
        "after close",
        ok(read_gate(&fake))?.state,
        GateState::Closed,
    )?;
    eq(
        "stored close",
        fake.value(OUTBOUND_GATE_KEY)?,
        Some(r#"{"state":"CLOSED"}"#.to_owned()),
    )?;
    eq("set calls", fake.sets()?.len(), 2)?;

    // A stale expected version comes back from the port unchanged.
    let err = expect_err(block_on(open_gate(&fake, &ctx(), v(1), "again")))?;
    eq("stale", err.code, ErrorCode::VersionStale)
}

#[test]
fn outbound_gate_0203_seed_reads_closed() -> TestResult {
    let sql = sql_0203()?;
    let line = seed_line(&sql, OUTBOUND_GATE_KEY)?;
    let start = line.find("'{").ok_or("gate seed is not a JSON object")?;
    let end = line.rfind("}'").ok_or("gate seed is not a JSON object")?;
    let value = line.get(start + 1..end + 1).ok_or("gate seed slice")?;
    if !value.contains("CLOSED") {
        return Err(format!("outbound_gate seed {value} is not CLOSED"));
    }
    let gate = state_of(value)?;
    eq("seed state", gate.state, GateState::Closed)
}
