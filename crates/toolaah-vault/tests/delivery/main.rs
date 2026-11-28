//! U1.37 M17 `delivery` tests: `Delivery` against hand-written `VaultLookup` and `PackSender`
//! fakes that record every call (AT-FR-92-a).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake
// signatures trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_92;
mod errors;
mod port;

use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};

use toolaah_ports::{Error, ErrorCode, VaultPack};
use toolaah_types::{DocVersionId, VaultId};
use toolaah_vault::delivery::{
    Delivery, MethodCfg, PackSender, SendRequest, VaultLookup, VaultRecord,
};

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

/// In-memory vault table; records every looked-up id.
#[derive(Clone, Default)]
pub struct FakeLookup {
    vaults: HashMap<VaultId, VaultRecord>,
    fail: bool,
    calls: Arc<Mutex<Vec<VaultId>>>,
}

impl FakeLookup {
    pub fn with(records: &[VaultRecord]) -> FakeLookup {
        FakeLookup {
            vaults: records.iter().map(|r| (r.id, r.clone())).collect(),
            ..FakeLookup::default()
        }
    }

    pub fn failing() -> FakeLookup {
        FakeLookup {
            fail: true,
            ..FakeLookup::default()
        }
    }

    pub fn calls(&self) -> Vec<VaultId> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl VaultLookup for FakeLookup {
    async fn vault(&self, id: VaultId) -> Result<Option<VaultRecord>, Error> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(id);
        if self.fail {
            return Err(Error::new(ErrorCode::Busy, "db down"));
        }
        Ok(self.vaults.get(&id).cloned())
    }
}

/// Sender that records every request; fails each call when `fail` is set.
#[derive(Clone, Default)]
pub struct FakeSender {
    fail: bool,
    calls: Arc<Mutex<Vec<SendRequest>>>,
}

impl FakeSender {
    pub fn failing() -> FakeSender {
        FakeSender {
            fail: true,
            ..FakeSender::default()
        }
    }

    pub fn calls(&self) -> Vec<SendRequest> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl PackSender for FakeSender {
    async fn send(&self, req: SendRequest) -> Result<(), Error> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(req);
        if self.fail {
            return Err(Error::new(ErrorCode::Busy, "smtp refused"));
        }
        Ok(())
    }
}

/// A delivery wired to `lookup` and three senders, plus handles to read their calls.
pub struct Rig {
    pub delivery: Delivery<FakeLookup, FakeSender>,
    pub lookup: FakeLookup,
    pub email: FakeSender,
    pub whatsapp: FakeSender,
    pub manual: FakeSender,
}

impl Rig {
    pub fn new(lookup: FakeLookup) -> Rig {
        Rig::with_senders(
            lookup,
            FakeSender::default(),
            FakeSender::default(),
            FakeSender::default(),
        )
    }

    pub fn with_senders(
        lookup: FakeLookup,
        email: FakeSender,
        whatsapp: FakeSender,
        manual: FakeSender,
    ) -> Rig {
        Rig {
            delivery: Delivery::new(
                lookup.clone(),
                email.clone(),
                whatsapp.clone(),
                manual.clone(),
            ),
            lookup,
            email,
            whatsapp,
            manual,
        }
    }

    /// Total calls across the three senders.
    pub fn sends(&self) -> usize {
        self.email.calls().len() + self.whatsapp.calls().len() + self.manual.calls().len()
    }
}

/// An active vault row.
pub fn vault(id: i64, method: Option<&str>, to: Option<&str>, chat: Option<&str>) -> VaultRecord {
    VaultRecord {
        id: VaultId::new(id),
        active: true,
        delivery_method: method.map(str::to_owned),
        method_cfg: MethodCfg {
            to: to.map(str::to_owned),
            chat: chat.map(str::to_owned),
        },
    }
}

pub fn docs(ids: &[i64]) -> Vec<DocVersionId> {
    ids.iter().copied().map(DocVersionId::new).collect()
}

pub fn pack(vault: i64, ids: &[i64]) -> VaultPack {
    VaultPack::new(VaultId::new(vault), docs(ids))
}
