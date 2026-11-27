//! Canonical payload v1 pinned byte for byte, and pinned `event_hash_v1` digests.

use bumpalo::Bump;
use bumpalo::collections::Vec as BumpVec;
use toolaah_ledger::append::{GENESIS_HASH, canonical_payload_v1, event_hash_v1};
use toolaah_ports::{ParseMethod, ParseStamp, Source};
use toolaah_types::EventSeq;

use crate::fake::{full_event, minimal_event};

/// `event_hash_v1(GENESIS_HASH, seq 1, None, minimal_event())`. Never change.
const DIGEST_MINIMAL_GENESIS: &str =
    "2eb2cd93049a8be61d4152e9f1fbf70042d17154618aef37508626925ad612ce";
/// `event_hash_v1([0x11; 32], seq 9, Some(4), full_event())`. Never change.
const DIGEST_FULL_PREV_11: &str =
    "44471a01b88db8aff90025f9158a3e00839004f5ed09176fef13c9bffab74ef1";

fn payload(seq: i64, reverses: Option<i64>, event: &toolaah_ports::NewEvent) -> Vec<u8> {
    let arena = Bump::new();
    let mut out = BumpVec::new_in(&arena);
    canonical_payload_v1(
        EventSeq::new(seq),
        reverses.map(EventSeq::new),
        event,
        &mut out,
    )
    .unwrap();
    out.to_vec()
}

fn hash(
    prev: &[u8; 32],
    seq: i64,
    reverses: Option<i64>,
    event: &toolaah_ports::NewEvent,
) -> [u8; 32] {
    let arena = Bump::new();
    event_hash_v1(
        prev,
        EventSeq::new(seq),
        reverses.map(EventSeq::new),
        event,
        &arena,
    )
    .unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn payload_v1_minimal_layout() {
    #[rustfmt::skip]
    let expected: Vec<u8> = [
        &b"toolaah.event.v1"[..],
        &[0, 0, 0, 0, 0, 0, 0, 1],           // seq
        &[0x00],                             // reverses_seq absent
        &[0, 6, 68, 89, 65, 98, 64, 0],      // at = 1_764_000_000_000_000 us
        &[0, 0, 0, 0, 0, 0, 0, 3], b"op1",   // actor
        &[0, 0, 0, 0, 0, 0, 0, 2], b"ui",    // source
        &[0, 0, 0, 0, 0, 0, 0, 12], b"trade.create",
        &[0, 0, 0, 0, 0, 0, 0, 5], b"trade", // object_type
        &[0, 0, 0, 0, 0, 0, 0, 2], b"42",    // object_id
        &[0x00],                             // before
        &[0x00],                             // after
        &[0, 0, 0, 1],                       // version
        &[0x00],                             // msg_id
        &[0x00],                             // parse
        &[0x00],                             // unit_snapshot
        &[0x00],                             // asset_sha256
    ]
    .concat();
    assert_eq!(expected.len(), 107);
    assert_eq!(payload(1, None, &minimal_event()), expected);
}

#[test]
fn payload_v1_full_layout() {
    #[rustfmt::skip]
    let expected: Vec<u8> = [
        &b"toolaah.event.v1"[..],
        &[0, 0, 0, 0, 0, 0, 0, 9],                               // seq
        &[0x01, 0, 0, 0, 0, 0, 0, 0, 4],                         // reverses_seq = 4
        &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xfb],       // at = -5 us
        &[0, 0, 0, 0, 0, 0, 0, 7], b"wa:9198",                   // actor
        &[0, 0, 0, 0, 0, 0, 0, 2], b"wa",                        // source
        &[0, 0, 0, 0, 0, 0, 0, 11], b"trade.patch",              // action
        &[0, 0, 0, 0, 0, 0, 0, 5], b"trade",                     // object_type
        &[0, 0, 0, 0, 0, 0, 0, 1], b"7",                         // object_id
        &[0x01, 0, 0, 0, 0, 0, 0, 0, 9], br#"{"qty":1}"#,         // before
        &[0x01, 0, 0, 0, 0, 0, 0, 0, 9], br#"{"qty":2}"#,         // after
        &[0, 0, 0, 3],                                           // version
        &[0x01, 0, 0, 0, 0, 0, 0, 0, 7], b"wamid.1",             // msg_id
        &[0x01],                                                 // parse present
        &[0, 0, 0, 0, 0, 0, 0, 2], b"ai",                        //   method
        &[0x01, 0, 0, 0, 0, 0, 0, 0, 4], b"prov",                //   provider
        &[0x01, 0, 0, 0, 0, 0, 0, 0, 2], b"m1",                  //   model
        &[0x01, 0, 0, 0, 0, 0, 0, 0, 2], b"p3",                  //   prompt_ver
        &[0x01, 0, 0, 0, 0, 0, 0, 0, 2], b"s2",                  //   schema_ver
        &[0x01, 0, 0, 0, 0, 0, 0, 0, 2], b"r1",                  //   rules_ver
        &[0, 0, 3, 44],                                          //   latency_ms = 812
        &[0x01, 0, 0, 0, 0, 0, 0, 0, 10], br#"{"g":"10"}"#,       // unit_snapshot
        &[0x01],                                                 // asset_sha256
        &[0xab; 32],
    ]
    .concat();
    assert_eq!(expected.len(), 287);
    assert_eq!(payload(9, Some(4), &full_event()), expected);
}

#[test]
fn payload_v1_tags_system_and_code() {
    let mut event = minimal_event();
    event.source = Source::System;
    event.parse = Some(ParseStamp::new(ParseMethod::Code, 0));
    let bytes = payload(1, None, &event);
    #[rustfmt::skip]
    let tail: Vec<u8> = [
        &[0, 0, 0, 0, 0, 0, 0, 2][..], b"42",
        &[0x00, 0x00, 0, 0, 0, 1, 0x00],                 // before, after, version, msg_id
        &[0x01, 0, 0, 0, 0, 0, 0, 0, 4], b"code",        // parse.method
        &[0x00, 0x00, 0x00, 0x00, 0x00, 0, 0, 0, 0],     // five absent strs, latency 0
        &[0x00, 0x00],                                   // unit_snapshot, asset_sha256
    ]
    .concat();
    let system: Vec<u8> = [&[0, 0, 0, 0, 0, 0, 0, 6][..], b"system"].concat();
    assert!(bytes.windows(system.len()).any(|w| w == system.as_slice()));
    assert!(bytes.ends_with(&tail));
}

#[test]
fn append_hash_v1_pinned_digests() {
    assert_eq!(
        hex(&hash(&GENESIS_HASH, 1, None, &minimal_event())),
        DIGEST_MINIMAL_GENESIS
    );
    assert_eq!(
        hex(&hash(&[0x11; 32], 9, Some(4), &full_event())),
        DIGEST_FULL_PREV_11
    );
    assert_eq!(GENESIS_HASH, [0u8; 32]);
}

#[test]
fn append_hash_v1_none_differs_from_empty() {
    let base = minimal_event();
    let none = hash(&GENESIS_HASH, 1, None, &base);
    let mut empty = base.clone();
    empty.before = Some(String::new());
    assert_ne!(none, hash(&GENESIS_HASH, 1, None, &empty));
    let mut empty = base.clone();
    empty.msg_id = Some(String::new());
    assert_ne!(none, hash(&GENESIS_HASH, 1, None, &empty));
    assert_ne!(none, hash(&GENESIS_HASH, 1, Some(0), &base));
}

#[test]
fn append_hash_v1_swapped_fields_differ() {
    let base = minimal_event();
    let mut swapped = base.clone();
    std::mem::swap(&mut swapped.object_type, &mut swapped.object_id);
    assert_ne!(
        hash(&GENESIS_HASH, 1, None, &base),
        hash(&GENESIS_HASH, 1, None, &swapped)
    );
    let mut a = base.clone();
    a.before = Some("{}".into());
    let mut b = base.clone();
    b.after = Some("{}".into());
    assert_ne!(
        hash(&GENESIS_HASH, 1, None, &a),
        hash(&GENESIS_HASH, 1, None, &b)
    );
    assert_ne!(
        hash(&GENESIS_HASH, 1, None, &base),
        hash(&[1; 32], 1, None, &base)
    );
}
