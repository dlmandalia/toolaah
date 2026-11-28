//! Store seam for `OpenAnswer`: the question-number series and the `ask` row
//! (contracts/sql/0005_ask.sql). The SQL impl comes with W2 wiring.

use async_trait::async_trait;
use toolaah_ports::{AskKind, Error};
use toolaah_types::AskId;

/// An `ask` row to insert in state `OPEN` (sql/0005 `ask`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewAsk {
    /// `q_no`, e.g. `Q-012`.
    pub q_no: String,
    /// `kind`; stored as `kind_str(kind)`.
    pub kind: AskKind,
    /// `chat_jid` of the group the question goes to.
    pub chat_jid: String,
    /// `payload` as JSON text, at most 4096 bytes.
    pub payload: String,
    /// `claim_key` the opening module resumes by.
    pub claim_key: Option<String>,
}

/// Result of `AskStore::answer_open`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerOutcome {
    /// The row was `OPEN` and is now `ANSWERED`.
    Answered,
    /// No row has this id; nothing is written.
    NotFound,
    /// The row is `ANSWERED` or `EXPIRED`; nothing is written.
    NotOpen,
}

/// Storage the M20 asks read and write through.
#[async_trait]
pub trait AskStore: Send + Sync {
    /// Next value of the question-number series, starting at 1. Each call returns a new value and
    /// values are never reused. Advancing the series is not a row write.
    async fn next_q_seq(&self) -> Result<u64, Error>;

    /// Inserts one `ask` row in state `OPEN` in its own txn and returns its id.
    async fn insert_open(&self, ask: NewAsk) -> Result<AskId, Error>;

    /// One atomic conditional update: sets `state = 'ANSWERED'`, `answer` and `answered_by` only
    /// if row `id` exists and is `OPEN` (check and write in one statement, e.g.
    /// `UPDATE ... WHERE id = $1 AND state = 'OPEN'`), so two concurrent answers cannot both win.
    /// Returns `Answered` if it changed the row, `NotFound` if there is no such id, and `NotOpen`
    /// if the row is not `OPEN`. It writes nothing unless it returns `Answered`.
    async fn answer_open(
        &self,
        id: AskId,
        answer: &str,
        answered_by: &str,
    ) -> Result<AnswerOutcome, Error>;
}
