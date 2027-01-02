//! Every failure is a typed `toolaah_ports::Error` with an existing code, and changes nothing.

use std::sync::Arc;

use toolaah_ports::{Error, ErrorCode, PageReq};
use toolaah_read::status_sse::{MAX_STREAMS, SseHub, StatusReader};
use toolaah_types::TradeId;

use super::{MemStore, TestClock, block_on, row};

const A: TradeId = TradeId::new(41);

fn code(r: Result<toolaah_ports::Page, Error>) -> ErrorCode {
    r.expect_err("an error").code
}

#[test]
fn status_sse_errors_typed_zero_writes() {
    let store = MemStore::new(vec![row(1, "R", 1, 0)]);
    let reader = StatusReader::new(store.clone());

    assert_eq!(
        code(block_on(reader.status(PageReq::new(0)))),
        ErrorCode::Validation
    );
    assert_eq!(
        code(block_on(reader.status(PageReq::new(201)))),
        ErrorCode::Validation
    );
    assert_eq!(
        code(block_on(reader.status(PageReq::new(u16::MAX)))),
        ErrorCode::Validation
    );
    for bad in [
        "",
        "x",
        "not-a-cursor",
        "-1",
        "99999999999999999999999",
        "p",
        "p01",
        "p+1",
        "1",
        // CR-224: non-canonical summary cursors and the pending view's cursors.
        "o:0",
        "o:4",
        "o:01",
        "o:",
        "p:o:1",
        "p:1",
        "a:r",
        "a:d:1",
        "a:s",
    ] {
        let mut req = PageReq::new(10);
        req.cursor = Some(bad.to_owned());
        assert_eq!(
            code(block_on(reader.status(req))),
            ErrorCode::Validation,
            "cursor {bad:?}"
        );
    }
    assert_eq!(store.reads(), 0, "invalid requests never reach storage");
    assert_eq!(store.writes(), 0);

    let failing = MemStore::failing(Error::new(ErrorCode::Busy, "read pool full"));
    let err = block_on(StatusReader::new(failing.clone()).status(PageReq::new(10)))
        .expect_err("an error");
    assert_eq!(err, Error::new(ErrorCode::Busy, "read pool full"));
    let failing = MemStore::failing(Error::new(ErrorCode::Internal, "boom"));
    assert_eq!(
        code(block_on(
            StatusReader::new(failing.clone()).status(PageReq::new(10))
        )),
        ErrorCode::Internal
    );
    assert_eq!(failing.writes(), 0);

    let hub = SseHub::new(Arc::new(TestClock::default()));
    let _held = hub.subscribe(A, None).unwrap();
    for bad in [
        "", "41", "41:", ":1", "41:x", "41:1:2", " 41:1", "41:01", "x:1",
    ] {
        let err = hub
            .subscribe(A, Some(bad))
            .err()
            .expect("malformed Last-Event-ID");
        assert_eq!(err.code, ErrorCode::Validation, "Last-Event-ID {bad:?}");
        assert_eq!(hub.open_streams(), 1);
    }
    let err = hub
        .subscribe(A, Some("42:1"))
        .err()
        .expect("other trade's Last-Event-ID");
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(hub.open_streams(), 1);

    let _rest: Vec<_> = (1..MAX_STREAMS)
        .map(|_| hub.subscribe(A, None).unwrap())
        .collect();
    assert_eq!(hub.open_streams(), MAX_STREAMS);
    let err = hub.subscribe(A, None).err().expect("cap");
    assert_eq!(err.code, ErrorCode::Busy);
    assert_eq!(hub.open_streams(), MAX_STREAMS);
    let err = hub
        .subscribe(A, Some("41:x"))
        .err()
        .expect("malformed at cap");
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(hub.open_streams(), MAX_STREAMS);
}
