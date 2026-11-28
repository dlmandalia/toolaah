//! AT-NFR-2-a: re-allot results fan out over SSE to the contract in 04-lld/00-contracts-api §4.

use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use toolaah_ports::{ErrorCode, ReallotState};
use toolaah_read::status_sse::{
    HEARTBEAT, MAX_FRAME_BYTES, MAX_STREAMS, PING_FRAME, QUEUE_DEPTH, SseHub, SseStream,
};
use toolaah_types::{EventSeq, TradeId, Version};

use super::{TestClock, poll_once};

const A: TradeId = TradeId::new(41);
const B: TradeId = TradeId::new(42);

fn hub() -> (SseHub, TestClock) {
    let clock = TestClock::default();
    (SseHub::new(Arc::new(clock.clone())), clock)
}

fn publish(hub: &SseHub, trade: TradeId, seq: i64, state: ReallotState, version: i32) {
    hub.publish(trade, EventSeq::new(seq), state, Version::new(version))
        .unwrap();
}

/// The next frame if one is ready now; `None` if the stream would wait.
fn ready(stream: &mut SseStream) -> Option<String> {
    match poll_once(stream.next_frame()) {
        Poll::Ready(frame) => Some(frame.expect("hub alive")),
        Poll::Pending => None,
    }
}

fn frame(trade: i64, seq: i64, state: &str, version: i32) -> String {
    format!(
        "event: reallot\nid: {trade}:{seq}\ndata: {{\"trade_id\":{trade},\"reallot_state\":\"{state}\",\"version\":{version}}}\nretry: 2000\n\n"
    )
}

#[test]
fn status_sse_at_nfr_2_a_fan_out_and_frame_bytes() {
    let (hub, _clock) = hub();
    let mut a1 = hub.subscribe(A, None).unwrap();
    let mut a2 = hub.subscribe(A, None).unwrap();
    let mut b1 = hub.subscribe(B, None).unwrap();

    publish(&hub, A, 1, ReallotState::Pending, 4);
    let pending = "event: reallot\nid: 41:1\ndata: {\"trade_id\":41,\"reallot_state\":\"PENDING\",\"version\":4}\nretry: 2000\n\n";
    assert_eq!(ready(&mut a1).as_deref(), Some(pending));
    assert_eq!(ready(&mut a2).as_deref(), Some(pending));
    assert_eq!(ready(&mut b1), None, "trade B must not see trade A");

    publish(&hub, A, 2, ReallotState::Done, 5);
    let done = "event: reallot\nid: 41:2\ndata: {\"trade_id\":41,\"reallot_state\":\"DONE\",\"version\":5}\nretry: 2000\n\n";
    assert_eq!(ready(&mut a1).as_deref(), Some(done));
    assert_eq!(ready(&mut a2).as_deref(), Some(done));
    assert_eq!(ready(&mut b1), None);
    assert!(done.len() <= MAX_FRAME_BYTES && pending.len() <= MAX_FRAME_BYTES);

    publish(&hub, B, 9, ReallotState::Done, 1);
    assert_eq!(ready(&mut b1), Some(frame(42, 9, "DONE", 1)));
    assert_eq!(ready(&mut a1), None);

    // The widest possible frame still fits the 1 KB buffer.
    let widest = frame(i64::MIN, i64::MIN, "PENDING", i32::MIN);
    assert!(widest.len() <= MAX_FRAME_BYTES);
    publish(&hub, A, i64::MIN, ReallotState::Pending, i32::MIN);
    assert_eq!(
        ready(&mut a1),
        Some(frame(41, i64::MIN, "PENDING", i32::MIN))
    );
}

#[test]
fn status_sse_at_nfr_2_a_full_queue_drops_for_that_stream_only() {
    let (hub, _clock) = hub();
    let mut slow = hub.subscribe(A, None).unwrap();
    let mut fast = hub.subscribe(A, None).unwrap();
    let total = QUEUE_DEPTH as i64 + 3;
    for seq in 1..=total {
        // `publish` is a plain fn: it returns without awaiting even when `slow` is full.
        publish(&hub, A, seq, ReallotState::Pending, 1);
        assert_eq!(ready(&mut fast), Some(frame(41, seq, "PENDING", 1)));
    }
    for seq in 1..=QUEUE_DEPTH as i64 {
        assert_eq!(ready(&mut slow), Some(frame(41, seq, "PENDING", 1)));
    }
    assert_eq!(
        ready(&mut slow),
        None,
        "events past the queue of 8 are dropped for the slow stream"
    );
    publish(&hub, A, total + 1, ReallotState::Done, 2);
    assert_eq!(ready(&mut slow), Some(frame(41, total + 1, "DONE", 2)));
}

#[test]
fn status_sse_at_nfr_2_a_last_event_id_replay() {
    let (hub, _clock) = hub();
    let mut live = hub.subscribe(A, None).unwrap();
    for seq in 1..=4 {
        publish(&hub, A, seq, ReallotState::Pending, seq as i32);
    }
    publish(&hub, B, 3, ReallotState::Done, 1);
    let mut again = hub.subscribe(A, Some("41:2")).unwrap();
    assert_eq!(ready(&mut again), Some(frame(41, 3, "PENDING", 3)));
    assert_eq!(ready(&mut again), Some(frame(41, 4, "PENDING", 4)));
    assert_eq!(ready(&mut again), None);
    publish(&hub, A, 5, ReallotState::Done, 5);
    assert_eq!(ready(&mut again), Some(frame(41, 5, "DONE", 5)));
    for seq in 1..=5 {
        assert!(ready(&mut live).is_some(), "live stream frame {seq}");
    }

    // Only the last 8 events are held.
    for seq in 6..=20 {
        publish(&hub, A, seq, ReallotState::Pending, 1);
    }
    let mut late = hub.subscribe(A, Some("41:0")).unwrap();
    for seq in 13..=20 {
        assert_eq!(ready(&mut late), Some(frame(41, seq, "PENDING", 1)));
    }
    assert_eq!(ready(&mut late), None);

    // History is freed once the trade's last stream closes.
    drop((live, again, late));
    assert_eq!(hub.open_streams(), 0);
    let mut fresh = hub.subscribe(A, Some("41:0")).unwrap();
    assert_eq!(ready(&mut fresh), None);
}

#[test]
fn status_sse_at_nfr_2_a_heartbeat_every_15s() {
    assert_eq!(HEARTBEAT, Duration::from_secs(15));
    assert_eq!(PING_FRAME, ": ping\n\n");
    let (hub, clock) = hub();
    let mut s = hub.subscribe(A, None).unwrap();
    assert_eq!(ready(&mut s), None);
    clock.advance(Duration::from_millis(14_999));
    assert_eq!(ready(&mut s), None);
    clock.advance(Duration::from_millis(1));
    assert_eq!(ready(&mut s).as_deref(), Some(": ping\n\n"));
    assert_eq!(ready(&mut s), None);
    clock.advance(Duration::from_secs(15));
    assert_eq!(ready(&mut s).as_deref(), Some(PING_FRAME));
}

#[test]
fn status_sse_at_nfr_2_a_stream_cap() {
    assert_eq!(MAX_STREAMS, 32);
    let (hub, _clock) = hub();
    let mut streams: Vec<SseStream> = (0..MAX_STREAMS)
        .map(|i| hub.subscribe(TradeId::new(i as i64 % 3), None).unwrap())
        .collect();
    assert_eq!(hub.open_streams(), 32);
    let err = hub.subscribe(A, None).err().expect("33rd stream refused");
    assert_eq!(err.code, ErrorCode::Busy);
    assert_eq!(hub.open_streams(), 32);
    drop(streams.pop());
    assert_eq!(hub.open_streams(), 31);
    let mut s = hub.subscribe(A, None).unwrap();
    assert_eq!(hub.open_streams(), 32);
    publish(&hub, A, 1, ReallotState::Done, 2);
    assert_eq!(ready(&mut s), Some(frame(41, 1, "DONE", 2)));
}
