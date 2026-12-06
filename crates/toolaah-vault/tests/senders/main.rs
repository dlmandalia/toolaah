//! CR-071 M17 `senders` tests: `VaultSender` against hand-written `MailTransport`, `Db`, `Tx`
//! and `Outbox` fakes that record every call. No network, no database.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake
// signatures trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod email;
mod errors;
mod no_secret;
mod outbox;
mod routing;

use std::fmt;
use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_ports::{Db, Error, ErrorCode, Outbox, OutboxKind, Tx};
use toolaah_types::{DocVersionId, OutboxId, VaultId};
use toolaah_vault::delivery::SendRequest;
use toolaah_vault::senders::{Mail, MailTransport, VaultSender};

/// Marker in the fake transport's fields, `Debug` and error text; must never leak.
pub const SECRET: &str = "SECRET-PW";

/// Runs a future that never waits; the fakes are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// Mail transport that records every mail; fails each call with `fail` when set.
#[derive(Clone, Default)]
pub struct FakeMail {
    password: String,
    fail: Option<ErrorCode>,
    calls: Arc<Mutex<Vec<Mail>>>,
}

impl FakeMail {
    pub fn new() -> FakeMail {
        FakeMail {
            password: SECRET.to_owned(),
            ..FakeMail::default()
        }
    }

    pub fn failing(code: ErrorCode) -> FakeMail {
        FakeMail {
            fail: Some(code),
            ..FakeMail::new()
        }
    }

    pub fn calls(&self) -> Vec<Mail> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl fmt::Debug for FakeMail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FakeMail {{ password: {} }}", self.password)
    }
}

impl MailTransport for FakeMail {
    async fn send(&self, mail: Mail) -> Result<(), Error> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(mail);
        match self.fail {
            Some(code) => Err(Error::new(
                code,
                format!("smtp auth failed for password {}", self.password),
            )),
            None => Ok(()),
        }
    }
}

/// What the `Db`/`Tx`/`Outbox` fakes saw.
#[derive(Clone, Debug, Default)]
pub struct Log {
    pub txs: usize,
    pub enqueues: Vec<(OutboxKind, String)>,
    pub commits: usize,
    /// Transactions dropped without commit (rolled back).
    pub rollbacks: usize,
}

/// Which outbox step fails, with which code.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fail {
    pub tx: Option<ErrorCode>,
    pub enqueue: Option<ErrorCode>,
    pub commit: Option<ErrorCode>,
}

/// Shared `Db` + `Outbox` fake; one `Log` across both.
#[derive(Clone, Default)]
pub struct FakeStore {
    fail: Fail,
    log: Arc<Mutex<Log>>,
}

impl FakeStore {
    pub fn new() -> FakeStore {
        FakeStore::default()
    }

    pub fn failing(fail: Fail) -> FakeStore {
        FakeStore {
            fail,
            ..FakeStore::default()
        }
    }

    pub fn log(&self) -> Log {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn with_log<R>(&self, f: impl FnOnce(&mut Log) -> R) -> R {
        f(&mut self.log.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn db(&self) -> Arc<dyn Db> {
        Arc::new(self.clone())
    }

    pub fn outbox(&self) -> Arc<dyn Outbox> {
        Arc::new(self.clone())
    }

    pub fn whatsapp<M: MailTransport>(&self) -> VaultSender<M> {
        VaultSender::whatsapp(self.db(), self.outbox())
    }

    pub fn manual<M: MailTransport>(&self) -> VaultSender<M> {
        VaultSender::manual(self.db(), self.outbox())
    }
}

/// A transaction that records commit, or rollback on drop without commit.
struct FakeTx {
    store: FakeStore,
    done: bool,
}

#[async_trait]
impl Tx for FakeTx {
    async fn commit(mut self: Box<Self>) -> Result<(), Error> {
        self.done = true;
        self.store.with_log(|l| l.commits += 1);
        match self.store.fail.commit {
            Some(code) => Err(Error::new(code, format!("commit failed: {SECRET}"))),
            None => Ok(()),
        }
    }
}

impl Drop for FakeTx {
    fn drop(&mut self) {
        if !self.done {
            self.store.with_log(|l| l.rollbacks += 1);
        }
    }
}

#[async_trait]
impl Db for FakeStore {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        self.with_log(|l| l.txs += 1);
        if let Some(code) = self.fail.tx {
            return Err(Error::new(code, format!("pool down: {SECRET}")));
        }
        Ok(Box::new(FakeTx {
            store: self.clone(),
            done: false,
        }))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

#[async_trait]
impl Outbox for FakeStore {
    async fn enqueue(
        &self,
        _tx: &mut Box<dyn Tx>,
        kind: OutboxKind,
        payload: String,
    ) -> Result<OutboxId, Error> {
        self.with_log(|l| l.enqueues.push((kind, payload.clone())));
        if let Some(code) = self.fail.enqueue {
            return Err(Error::new(code, format!("insert failed: {payload}")));
        }
        Ok(OutboxId::new(1))
    }
}

pub fn docs(ids: &[i64]) -> Vec<DocVersionId> {
    ids.iter().copied().map(DocVersionId::new).collect()
}

pub fn request(vault: i64, target: &str, ids: &[i64]) -> SendRequest {
    SendRequest {
        vault_id: VaultId::new(vault),
        target: target.to_owned(),
        docs: docs(ids),
    }
}

/// Parses a `wa_file` payload as a JSON object.
pub fn payload(text: &str) -> serde_json::Map<String, serde_json::Value> {
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(serde_json::Value::Object(map)) => map,
        other => panic!("payload is not a JSON object: {other:?} from {text}"),
    }
}
