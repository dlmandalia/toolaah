//! U2.54 M05 `jid_lookup` tests: JID normalisation and `resolve_actor` over an in-memory
//! `JidReader` (04-lld/10-delta-v053-api.md §2; FR-74, FR-157, FR-2; 2027, R11b).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the reader signatures
// trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

use toolaah_party::jid_lookup::{
    ActorScope, DEST_CLASS_SQL, Denial, DenialAudit, JidReader, PARTY_IDS_FOR_NUMBER_SQL,
    ResolveError, normalize_jid, resolve_actor,
};
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::PartyId;

/// Runs a future that never waits; reader and audit futures are ready on the first poll.
fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// `party_contact` numbers and `dest_jid` classes, with a log of every read.
#[derive(Default)]
struct FakeReader {
    numbers: HashMap<String, Vec<i64>>,
    classes: HashMap<String, String>,
    reads: Vec<String>,
    fail: bool,
}

impl FakeReader {
    fn number(mut self, number: &str, parties: &[i64]) -> FakeReader {
        self.numbers.insert(number.to_string(), parties.to_vec());
        self
    }

    fn class(mut self, jid: &str, class: &str) -> FakeReader {
        self.classes.insert(jid.to_string(), class.to_string());
        self
    }
}

impl JidReader for FakeReader {
    async fn party_ids_for_number(&mut self, number: &str) -> Result<Vec<PartyId>, Error> {
        self.reads.push(format!("number {number}"));
        if self.fail {
            return Err(Error::new(ErrorCode::Internal, "reader down"));
        }
        let ids = self.numbers.get(number).cloned().unwrap_or_default();
        Ok(ids.into_iter().map(PartyId::new).collect())
    }

    async fn dest_class(&mut self, chat_jid: &str) -> Result<Option<String>, Error> {
        self.reads.push(format!("class {chat_jid}"));
        Ok(self.classes.get(chat_jid).cloned())
    }
}

#[derive(Default)]
struct FakeAudit {
    calls: Mutex<Vec<Denial>>,
}

impl FakeAudit {
    fn calls(&self) -> Vec<Denial> {
        self.calls.lock().unwrap().clone()
    }
}

impl DenialAudit for FakeAudit {
    async fn actor_denied(&self, _sender_jid: &str, _chat_jid: &str, denial: Denial) {
        self.calls.lock().unwrap().push(denial);
    }
}

const SENDER: &str = "919876543210@s.whatsapp.net";
const NUMBER: &str = "919876543210";
const LKS: &str = "120363000000000001@g.us";
const ADMIN: &str = "919000000001@s.whatsapp.net";
const OTHER: &str = "120363000000000099@g.us";

fn lookup(
    reader: &mut FakeReader,
    audit: &FakeAudit,
    chat: &str,
) -> Result<ActorScope, ResolveError> {
    block_on(resolve_actor(reader, audit, SENDER, chat))
}

#[test]
fn jid_lookup_normalize_strips_server_and_device() {
    assert_eq!(normalize_jid(SENDER).as_deref(), Some(NUMBER));
    assert_eq!(
        normalize_jid("919876543210:12@s.whatsapp.net").as_deref(),
        Some(NUMBER)
    );
    assert_eq!(normalize_jid("+91 98765-43210").as_deref(), Some(NUMBER));
    assert_eq!(normalize_jid("abc@s.whatsapp.net"), None);
    assert_eq!(normalize_jid("@s.whatsapp.net"), None);
    assert_eq!(normalize_jid(""), None);
}

#[test]
fn jid_lookup_zero_hits_in_lks_group_is_all_parties() {
    let mut reader = FakeReader::default().class(LKS, "lks_group");
    let audit = FakeAudit::default();
    assert_eq!(
        lookup(&mut reader, &audit, LKS).unwrap(),
        ActorScope::AllParties
    );
    assert!(audit.calls().is_empty());
}

#[test]
fn jid_lookup_zero_hits_elsewhere_is_2027_with_one_audit() {
    for (chat, class) in [(OTHER, None), (ADMIN, Some("dipen_admin"))] {
        let mut reader = FakeReader::default();
        if let Some(class) = class {
            reader = reader.class(chat, class);
        }
        let audit = FakeAudit::default();
        let err = lookup(&mut reader, &audit, chat).unwrap_err();
        assert!(
            matches!(err, ResolveError::Denied(Denial::NoParty)),
            "{err:?}"
        );
        assert_eq!(audit.calls(), [Denial::NoParty]);
    }
}

#[test]
fn jid_lookup_unparsable_sender_counts_as_zero_hits() {
    let mut reader = FakeReader::default().class(LKS, "lks_group");
    let audit = FakeAudit::default();
    let scope = block_on(resolve_actor(&mut reader, &audit, "bot@lid", LKS)).unwrap();
    assert_eq!(scope, ActorScope::AllParties);
    assert_eq!(reader.reads, [format!("class {LKS}")]);

    let mut reader = FakeReader::default();
    let err = block_on(resolve_actor(&mut reader, &audit, "bot@lid", OTHER)).unwrap_err();
    assert!(matches!(err, ResolveError::Denied(Denial::NoParty)));
    assert_eq!(audit.calls(), [Denial::NoParty]);
}

#[test]
fn jid_lookup_one_hit_is_that_party() {
    let mut reader = FakeReader::default().number(NUMBER, &[7]);
    let audit = FakeAudit::default();
    assert_eq!(
        lookup(&mut reader, &audit, OTHER).unwrap(),
        ActorScope::Party(PartyId::new(7))
    );
    assert!(audit.calls().is_empty());
}

#[test]
fn jid_lookup_one_hit_in_lks_group_is_own_party_r11b() {
    let mut reader = FakeReader::default()
        .number(NUMBER, &[7])
        .class(LKS, "lks_group");
    let audit = FakeAudit::default();
    assert_eq!(
        lookup(&mut reader, &audit, LKS).unwrap(),
        ActorScope::Party(PartyId::new(7))
    );
    assert!(audit.calls().is_empty());
}

#[test]
fn jid_lookup_two_or_more_hits_is_2027_even_in_lks_group() {
    for chat in [LKS, OTHER] {
        let mut reader = FakeReader::default()
            .number(NUMBER, &[7, 9])
            .class(LKS, "lks_group");
        let audit = FakeAudit::default();
        let err = lookup(&mut reader, &audit, chat).unwrap_err();
        assert!(
            matches!(err, ResolveError::Denied(Denial::ManyParties)),
            "{err:?}"
        );
        assert_eq!(audit.calls(), [Denial::ManyParties]);
    }
}

#[test]
fn jid_lookup_reads_only_through_the_supplied_reader() {
    let mut reader = FakeReader::default().class(LKS, "lks_group");
    let audit = FakeAudit::default();
    lookup(&mut reader, &audit, LKS).unwrap();
    assert_eq!(
        reader.reads,
        [format!("number {NUMBER}"), format!("class {LKS}")]
    );
}

#[test]
fn jid_lookup_reader_error_passes_through_without_audit() {
    let mut reader = FakeReader {
        fail: true,
        ..FakeReader::default()
    };
    let audit = FakeAudit::default();
    let err = lookup(&mut reader, &audit, LKS).unwrap_err();
    assert!(matches!(err, ResolveError::Store(e) if e.code == ErrorCode::Internal));
    assert!(audit.calls().is_empty());
}

#[test]
fn jid_lookup_sql_has_no_row_lock_clause() {
    for sql in [PARTY_IDS_FOR_NUMBER_SQL, DEST_CLASS_SQL] {
        let lower = sql.to_lowercase();
        assert!(
            !lower.contains("for update") && !lower.contains("for share"),
            "{sql}"
        );
    }
    assert!(PARTY_IDS_FOR_NUMBER_SQL.contains("party_contact"));
    assert!(DEST_CLASS_SQL.contains("dest_jid"));
}
