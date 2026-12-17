//! U1.6 M04 `settings_store` tests: `SettingsStore` against `toolaah-ports` mocks of `Db`, `Tx` and
//! `Ledger`, a mockall mock of the `SettingRows` seam and `FakeClock` (AT-FR-96-a).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_96;
mod cr_083;
mod cr_182;
mod errors;
mod port;
mod snapshot;

use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use mockall::mock;
use toolaah_clock::FakeClock;
use toolaah_ports::{
    Error, ErrorCode, MockDb, MockLedger, MockTx, NewEvent, Setting, Source, Tx, UtcTime, WriteCtx,
};
use toolaah_settings::settings_store::{SettingRow, SettingRows, SettingsStore};
use toolaah_types::{EventSeq, Version};

mock! {
    pub Rows {}

    #[async_trait]
    impl SettingRows for Rows {
        async fn latest_all(&self) -> Result<Vec<SettingRow>, Error>;
        async fn current_version(&self, tx: &mut Box<dyn Tx>, key: &str) -> Result<Option<Version>, Error>;
        async fn insert(&self, tx: &mut Box<dyn Tx>, row: &SettingRow) -> Result<(), Error>;
    }
}

/// Runs a future that never waits; every mock future is ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// Fixed time the fake clock reports.
pub const NOW: UtcTime = UtcTime::from_unix_micros(1_764_000_000_000_000);
/// WA number of the sender in write contexts.
pub const ACTOR: &str = "919800000001";
/// A valid 3-step chain ending in `local`: two cloud steps, then `local`.
pub const CHAIN3: &str = r#"[{"provider":"openai:gpt-6-luna","cap_ms":3000},{"provider":"claude:haiku","cap_ms":null},{"provider":"local","cap_ms":null}]"#;

pub fn v(n: i32) -> Version {
    Version::new(n)
}

pub fn row(key: &str, ver: i32, value: &str) -> SettingRow {
    SettingRow {
        key: key.to_owned(),
        ver: v(ver),
        value: value.to_owned(),
        set_by: "ui".to_owned(),
        set_at: NOW,
    }
}

pub fn wa_ctx() -> WriteCtx {
    let mut ctx = WriteCtx::new(Source::Wa, ACTOR);
    ctx.msg_id = Some("wamid.HBgM001".to_owned());
    ctx
}

pub fn ui_ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

pub fn err(code: ErrorCode) -> Error {
    Error::new(code, "injected")
}

pub fn json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap()
}

pub fn assert_setting(got: Result<Setting, Error>, key: &str, ver: i32, value: &str) {
    let got = got.unwrap();
    assert_eq!(got.key, key);
    assert_eq!(got.version, v(ver));
    assert_eq!(json(&got.value), json(value));
}

/// What the mocks saw, in call order.
#[derive(Default)]
pub struct Seen {
    pub calls: Mutex<Vec<&'static str>>,
    pub inserts: Mutex<Vec<SettingRow>>,
    pub events: Mutex<Vec<NewEvent>>,
    pub commits: AtomicUsize,
}

impl Seen {
    fn push(&self, call: &'static str) {
        self.calls.lock().unwrap().push(call);
    }

    pub fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }

    pub fn inserts(&self) -> Vec<SettingRow> {
        self.inserts.lock().unwrap().clone()
    }

    pub fn events(&self) -> Vec<NewEvent> {
        self.events.lock().unwrap().clone()
    }

    pub fn commits(&self) -> usize {
        self.commits.load(Ordering::SeqCst)
    }
}

/// The result of one port call; `None` means the call must never happen.
pub type Step<T> = Option<Result<T, Error>>;

/// Mock answers for one `set`. Every `Some` step is expected exactly once.
pub struct Plan {
    pub tx: Step<()>,
    pub current: Step<Option<Version>>,
    pub insert: Step<()>,
    pub append: Step<()>,
    pub commit: Step<()>,
}

impl Plan {
    /// Every step succeeds; the key is at `current` in the DB.
    pub fn ok(current: Option<Version>) -> Plan {
        Plan {
            tx: Some(Ok(())),
            current: Some(Ok(current)),
            insert: Some(Ok(())),
            append: Some(Ok(())),
            commit: Some(Ok(())),
        }
    }

    /// No port is called at all.
    pub fn none() -> Plan {
        Plan {
            tx: None,
            current: None,
            insert: None,
            append: None,
            commit: None,
        }
    }
}

/// Loads a store over `initial` whose ports follow `plan` and record into the returned `Seen`.
pub fn store(initial: Vec<SettingRow>, plan: Plan) -> (SettingsStore, Arc<Seen>) {
    let seen = Arc::new(Seen::default());
    let mut db = MockDb::new();
    let mut rows = MockRows::new();
    let mut ledger = MockLedger::new();
    db.expect_quorum_probe().never();
    ledger.expect_reverse().never();
    ledger.expect_verify_chain().never();
    rows.expect_latest_all()
        .times(1)
        .return_once(move || Ok(initial));

    match plan.tx {
        None => {
            db.expect_tx().never();
        }
        Some(Err(e)) => {
            let s = Arc::clone(&seen);
            db.expect_tx().times(1).return_once(move || {
                s.push("tx");
                Err(e)
            });
        }
        Some(Ok(())) => {
            let mut tx = MockTx::new();
            match plan.commit {
                None => {
                    tx.expect_commit().never();
                }
                Some(r) => {
                    let s = Arc::clone(&seen);
                    tx.expect_commit().times(1).return_once(move || {
                        s.push("commit");
                        if r.is_ok() {
                            s.commits.fetch_add(1, Ordering::SeqCst);
                        }
                        r
                    });
                }
            }
            let s = Arc::clone(&seen);
            db.expect_tx().times(1).return_once(move || {
                s.push("tx");
                Ok(Box::new(tx))
            });
        }
    }
    match plan.current {
        None => {
            rows.expect_current_version().never();
        }
        Some(r) => {
            let s = Arc::clone(&seen);
            rows.expect_current_version()
                .times(1)
                .return_once(move |_, _| {
                    s.push("current_version");
                    r
                });
        }
    }
    match plan.insert {
        None => {
            rows.expect_insert().never();
        }
        Some(r) => {
            let s = Arc::clone(&seen);
            rows.expect_insert().times(1).return_once(move |_, row| {
                s.push("insert");
                s.inserts.lock().unwrap().push(row.clone());
                r
            });
        }
    }
    match plan.append {
        None => {
            ledger.expect_append().never();
        }
        Some(r) => {
            let s = Arc::clone(&seen);
            ledger
                .expect_append()
                .times(1)
                .return_once(move |_, event| {
                    s.push("append");
                    s.events.lock().unwrap().push(event);
                    r.map(|()| EventSeq::new(1))
                });
        }
    }

    let store = block_on(SettingsStore::load(
        Arc::new(db),
        Arc::new(rows),
        Arc::new(ledger),
        Arc::new(FakeClock::new(NOW)),
    ))
    .unwrap();
    (store, seen)
}
