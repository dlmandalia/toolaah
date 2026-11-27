//! In-memory `Storage` fake, a manual clock and a std-only executor for the U1.27 tests.
//!
//! The fake enforces the sql/0004 rules the store relies on (chunk <= 65 536 bytes, chunk needs its
//! asset row, unique `(doc_id, ver)`, a version needs a COMPLETE asset) and records every write with
//! the clock's monotonic time.
// `Result<_, Error>` helpers: the Error shape is fixed by 04-lld/00-error-codes §1.
#![allow(clippy::result_large_err)]

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use sha2::{Digest, Sha256};
use toolaah_docs::docstore::{
    AssetState, NewAsset, Storage, StorageFuture, VersionOutcome, VersionPlan,
};
use toolaah_ports::{Clock, DocState, Error, ErrorCode, IstDate, Mono, UtcTime};
use toolaah_types::{DocId, DocVersionId};

pub type Sha = [u8; 32];

pub fn sha(bytes: &[u8]) -> Sha {
    Sha256::digest(bytes).into()
}

/// Bytes of `len` that differ per `salt`, so different payloads hash differently.
pub fn payload(len: usize, salt: u8) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8 ^ salt).collect()
}

/// Test clock moved only by `advance`; `sleep_until` is ready once the deadline has passed.
/// The contract `FakeClock` is not reachable from this crate (no `toolaah-clock` dev-dependency).
#[derive(Clone, Default)]
pub struct TestClock {
    mono: Arc<Mutex<Duration>>,
}

impl TestClock {
    pub fn advance(&self, d: Duration) {
        let mut m = self.mono.lock().unwrap_or_else(PoisonError::into_inner);
        *m += d;
    }

    pub fn now(&self) -> Duration {
        *self.mono.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Clock for TestClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(self.now().as_micros() as i64)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(self.now())
    }

    fn sleep_until(&self, deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        let mono = Arc::clone(&self.mono);
        Box::pin(std::future::poll_fn(move |_| {
            let now = *mono.lock().unwrap_or_else(PoisonError::into_inner);
            if now >= deadline.as_duration() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        }))
    }
}

/// Std-only block-on (contracts/ports/tests/ports.rs pattern) that advances the clock 1 ms whenever
/// the future is pending, so paced sleeps finish without real time passing.
pub fn block_on<F: Future>(clock: &TestClock, fut: F) -> F::Output {
    let mut fut = std::pin::pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
        clock.advance(Duration::from_millis(1));
    }
}

/// Polls every future until all are done; outputs in input order.
pub async fn join_all<T>(futs: Vec<Pin<Box<dyn Future<Output = T> + Send + '_>>>) -> Vec<T> {
    let mut futs: Vec<_> = futs.into_iter().map(Some).collect();
    let mut outs: Vec<Option<T>> = futs.iter().map(|_| None).collect();
    std::future::poll_fn(move |cx| {
        for (slot, out) in futs.iter_mut().zip(outs.iter_mut()) {
            if let Some(f) = slot
                && let Poll::Ready(v) = f.as_mut().poll(cx)
            {
                *out = Some(v);
                *slot = None;
            }
        }
        if futs.iter().all(Option::is_none) {
            Poll::Ready(outs.iter_mut().filter_map(Option::take).collect())
        } else {
            Poll::Pending
        }
    })
    .await
}

/// Pending on the first poll, ready on the next: holds a chunk write open across one executor turn.
struct YieldOnce(bool);

impl Future for YieldOnce {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            Poll::Ready(())
        } else {
            self.0 = true;
            Poll::Pending
        }
    }
}

/// A recorded write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Write {
    Asset {
        sha: Sha,
        size: i32,
        chunks: i32,
        mime: &'static str,
    },
    Chunk {
        sha: Sha,
        seq: i32,
        len: usize,
    },
    Complete {
        sha: Sha,
    },
    Version {
        doc: i64,
        ver: i32,
    },
}

/// A seam operation the fake can be told to fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    CurrentVer,
    AssetState,
    UpsertAsset,
    WriteChunk,
    MarkComplete,
    VersionTx,
    VersionSha,
    Chunks,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetRow {
    pub size: i32,
    pub chunks: i32,
    pub mime: &'static str,
    pub state: AssetState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionRow {
    pub id: i64,
    pub sha: Sha,
    pub state: DocState,
    pub template_ver: i32,
    pub snapshot: String,
    pub supersedes_ver: Option<i32>,
}

#[derive(Default)]
struct State {
    docs: BTreeMap<i64, i32>,
    assets: BTreeMap<Sha, AssetRow>,
    chunks: BTreeMap<(Sha, i32), Vec<u8>>,
    versions: BTreeMap<(i64, i32), VersionRow>,
    writes: Vec<(Duration, Write)>,
    fail: Option<Op>,
    hold: bool,
    in_flight: usize,
    max_in_flight: usize,
    next_id: i64,
}

pub struct FakeStorage {
    clock: TestClock,
    state: Mutex<State>,
}

fn broken(rule: &'static str) -> Error {
    Error::new(ErrorCode::Internal, rule)
}

impl FakeStorage {
    pub fn new(clock: &TestClock) -> Arc<FakeStorage> {
        Arc::new(FakeStorage {
            clock: clock.clone(),
            state: Mutex::new(State::default()),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Creates a `doc` row with `current_ver` (doc rows are created outside M14).
    pub fn add_doc(&self, doc: i64, current_ver: i32) {
        self.lock().docs.insert(doc, current_ver);
    }

    /// Seeds a stored version (asset in `asset_state`, chunks, row) without recording writes.
    /// `bump` also moves `doc.current_ver` up to `ver`.
    pub fn seed_version(
        &self,
        doc: i64,
        ver: i32,
        bytes: &[u8],
        state: DocState,
        asset_state: AssetState,
        bump: bool,
    ) -> Sha {
        let mut s = self.lock();
        let h = sha(bytes);
        let mut n = 0;
        for (seq, c) in (0..).zip(bytes.chunks(65_536)) {
            s.chunks.insert((h, seq), c.to_vec());
            n += 1;
        }
        s.assets.insert(
            h,
            AssetRow {
                size: bytes.len() as i32,
                chunks: n,
                mime: "application/octet-stream",
                state: asset_state,
            },
        );
        s.next_id += 1;
        let id = s.next_id;
        s.versions.insert(
            (doc, ver),
            VersionRow {
                id,
                sha: h,
                state,
                template_ver: 1,
                snapshot: "{}".into(),
                supersedes_ver: None,
            },
        );
        let cur = s.docs.entry(doc).or_insert(0);
        if bump && *cur < ver {
            *cur = ver;
        }
        h
    }

    /// Seeds an `UPLOADING` asset with only its first chunk, as an interrupted upload leaves it.
    pub fn seed_partial_asset(&self, bytes: &[u8]) {
        let mut s = self.lock();
        let h = sha(bytes);
        s.assets.insert(
            h,
            AssetRow {
                size: bytes.len() as i32,
                chunks: bytes.len().div_ceil(65_536) as i32,
                mime: "application/octet-stream",
                state: AssetState::Uploading,
            },
        );
        s.chunks
            .insert((h, 0), bytes[..65_536.min(bytes.len())].to_vec());
    }

    pub fn fail(&self, op: Op) {
        self.lock().fail = Some(op);
    }

    pub fn hold_chunks(&self) {
        self.lock().hold = true;
    }

    pub fn writes(&self) -> Vec<Write> {
        self.lock().writes.iter().map(|(_, w)| w.clone()).collect()
    }

    pub fn timed_writes(&self) -> Vec<(Duration, Write)> {
        self.lock().writes.clone()
    }

    pub fn clear_writes(&self) {
        self.lock().writes.clear();
    }

    pub fn version(&self, doc: i64, ver: i32) -> Option<VersionRow> {
        self.lock().versions.get(&(doc, ver)).cloned()
    }

    pub fn doc_ver(&self, doc: i64) -> Option<i32> {
        self.lock().docs.get(&doc).copied()
    }

    pub fn asset(&self, h: Sha) -> Option<AssetRow> {
        self.lock().assets.get(&h).cloned()
    }

    pub fn max_in_flight(&self) -> usize {
        self.lock().max_in_flight
    }

    fn check(&self, s: &State, op: Op) -> Result<(), Error> {
        if s.fail == Some(op) {
            return Err(broken("injected failure"));
        }
        Ok(())
    }

    fn record(&self, s: &mut State, w: Write) {
        s.writes.push((self.clock.now(), w));
    }

    fn do_upsert(&self, a: NewAsset) -> Result<(), Error> {
        let mut s = self.lock();
        self.check(&s, Op::UpsertAsset)?;
        if a.size > 10_485_760 {
            return Err(broken("asset.size check"));
        }
        if s.assets.get(&a.sha256).map(|r| r.state) == Some(AssetState::Complete) {
            return Err(broken("COMPLETE asset is never rewritten"));
        }
        s.assets.insert(
            a.sha256,
            AssetRow {
                size: a.size,
                chunks: a.chunks,
                mime: a.mime,
                state: AssetState::Uploading,
            },
        );
        s.in_flight += 1;
        s.max_in_flight = s.max_in_flight.max(s.in_flight);
        self.record(
            &mut s,
            Write::Asset {
                sha: a.sha256,
                size: a.size,
                chunks: a.chunks,
                mime: a.mime,
            },
        );
        Ok(())
    }

    fn do_chunk(&self, h: Sha, seq: i32, bytes: Vec<u8>) -> Result<(), Error> {
        let mut s = self.lock();
        self.check(&s, Op::WriteChunk)?;
        if bytes.len() > 65_536 {
            return Err(broken("asset_chunk.bytes check"));
        }
        if !s.assets.contains_key(&h) {
            return Err(broken("asset_chunk.sha256 fkey"));
        }
        let len = bytes.len();
        s.chunks.insert((h, seq), bytes);
        self.record(&mut s, Write::Chunk { sha: h, seq, len });
        Ok(())
    }

    fn do_complete(&self, h: Sha) -> Result<(), Error> {
        let mut s = self.lock();
        self.check(&s, Op::MarkComplete)?;
        let stored = s.chunks.range((h, 0)..=(h, i32::MAX)).count() as i32;
        match s.assets.get_mut(&h) {
            Some(a) if a.chunks == stored => a.state = AssetState::Complete,
            _ => return Err(broken("COMPLETE needs every chunk")),
        }
        s.in_flight -= 1;
        self.record(&mut s, Write::Complete { sha: h });
        Ok(())
    }

    fn do_version(&self, doc_id: DocId, plan: VersionPlan<'_>) -> Result<VersionOutcome, Error> {
        let mut s = self.lock();
        self.check(&s, Op::VersionTx)?;
        let doc = doc_id.get();
        let Some(&current) = s.docs.get(&doc) else {
            return Err(Error::new(ErrorCode::NotFound, "doc"));
        };
        let w = plan(current);
        if s.versions.contains_key(&(doc, w.ver)) {
            return Ok(VersionOutcome::Clash);
        }
        if s.assets.get(&w.asset_sha256).map(|a| a.state) != Some(AssetState::Complete) {
            return Err(broken("doc_version needs a COMPLETE asset"));
        }
        if let Some(prev) = w.supersedes_ver {
            match s.versions.get_mut(&(doc, prev)) {
                Some(row) => row.state = DocState::Superseded,
                None => return Err(broken("supersedes_ver names no version")),
            }
        }
        s.next_id += 1;
        let id = s.next_id;
        s.versions.insert(
            (doc, w.ver),
            VersionRow {
                id,
                sha: w.asset_sha256,
                state: w.state,
                template_ver: w.template_ver,
                snapshot: w.snapshot,
                supersedes_ver: w.supersedes_ver,
            },
        );
        s.docs.insert(doc, w.ver);
        self.record(&mut s, Write::Version { doc, ver: w.ver });
        Ok(VersionOutcome::Inserted {
            id: DocVersionId::new(id),
            ver: w.ver,
        })
    }
}

impl Storage for FakeStorage {
    fn current_ver(&self, doc_id: DocId) -> StorageFuture<'_, Option<i32>> {
        let s = self.lock();
        let r = self
            .check(&s, Op::CurrentVer)
            .map(|()| s.docs.get(&doc_id.get()).copied());
        Box::pin(std::future::ready(r))
    }

    fn asset_state(&self, sha256: Sha) -> StorageFuture<'_, Option<AssetState>> {
        let s = self.lock();
        let r = self
            .check(&s, Op::AssetState)
            .map(|()| s.assets.get(&sha256).map(|a| a.state));
        Box::pin(std::future::ready(r))
    }

    fn upsert_asset(&self, asset: NewAsset) -> StorageFuture<'_, ()> {
        Box::pin(std::future::ready(self.do_upsert(asset)))
    }

    fn write_chunk(&self, sha256: Sha, seq: i32, bytes: Vec<u8>) -> StorageFuture<'_, ()> {
        Box::pin(async move {
            let hold = self.lock().hold;
            if hold {
                YieldOnce(false).await;
            }
            self.do_chunk(sha256, seq, bytes)
        })
    }

    fn mark_complete(&self, sha256: Sha) -> StorageFuture<'_, ()> {
        Box::pin(std::future::ready(self.do_complete(sha256)))
    }

    fn version_tx<'a>(
        &'a self,
        doc_id: DocId,
        plan: VersionPlan<'a>,
    ) -> StorageFuture<'a, VersionOutcome> {
        Box::pin(std::future::ready(self.do_version(doc_id, plan)))
    }

    fn version_sha(&self, doc_id: DocId, ver: i32) -> StorageFuture<'_, Option<Sha>> {
        let s = self.lock();
        let r = self
            .check(&s, Op::VersionSha)
            .map(|()| s.versions.get(&(doc_id.get(), ver)).map(|v| v.sha));
        Box::pin(std::future::ready(r))
    }

    /// Returns chunks in reverse `seq` order so the store has to sort them.
    fn chunks(&self, sha256: Sha) -> StorageFuture<'_, Vec<(i32, Vec<u8>)>> {
        let s = self.lock();
        let r = self.check(&s, Op::Chunks).map(|()| {
            s.chunks
                .range((sha256, 0)..=(sha256, i32::MAX))
                .rev()
                .map(|((_, seq), b)| (*seq, b.clone()))
                .collect()
        });
        Box::pin(std::future::ready(r))
    }
}
