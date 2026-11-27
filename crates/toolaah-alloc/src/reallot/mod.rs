//! U1.24 re-allot (red skeleton).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::result_large_err)]

use std::future::Future;

use toolaah_ports::{AllocEngine, Clock, Error, ErrorCode, Plan, ReallotState, SolveInput};
use toolaah_types::{AllocationId, BarId, TradeId, Version};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowRef {
    Trade(TradeId),
    Bar(BarId),
    Allocation(AllocationId),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadSet {
    pub rows: Vec<(RowRef, Version)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub input: SolveInput,
    pub version: Version,
    pub state: ReallotState,
    pub read_set: ReadSet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    Applied,
    Stale,
}

pub trait ReallotStore: Send + Sync {
    fn snapshot(&self, trade_id: TradeId) -> impl Future<Output = Result<Snapshot, Error>> + Send;
    fn apply(
        &self,
        trade_id: TradeId,
        version: Version,
        read_set: &ReadSet,
        plan: &Plan,
    ) -> impl Future<Output = Result<ApplyOutcome, Error>> + Send;
}

pub struct Reallot<S, E, C> {
    store: S,
    engine: E,
    clock: C,
}

impl<S, E, C> Reallot<S, E, C>
where
    S: ReallotStore,
    E: AllocEngine,
    C: Clock,
{
    pub fn new(store: S, engine: E, clock: C) -> Reallot<S, E, C> {
        Reallot {
            store,
            engine,
            clock,
        }
    }

    pub async fn reallot(&self, _trade_id: TradeId, _version: Version) -> Result<(), Error> {
        let _ = (&self.store, &self.engine, &self.clock);
        Err(Error::new(ErrorCode::Internal, "not built"))
    }
}
