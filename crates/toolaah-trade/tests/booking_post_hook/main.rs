//! U2.47 `booking_post_hook` tests: the M09 confirm seam is object-safe and propagates its result.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake's signature
// trips result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::sync::Mutex;

use async_trait::async_trait;
use toolaah_ports::{Error, ErrorCode, IstDate, MockTx, Tx};
use toolaah_trade::booking_post_hook::{BookingIntent, BookingPostHook, BookingPostRef};

/// Records each intent; answers with `answer`.
struct FakeHook {
    seen: Mutex<Vec<BookingIntent>>,
    answer: Result<BookingPostRef, Error>,
}

#[async_trait]
impl BookingPostHook for FakeHook {
    async fn on_confirm(
        &self,
        _tx: &mut Box<dyn Tx>,
        intent: BookingIntent,
    ) -> Result<BookingPostRef, Error> {
        self.seen.lock().unwrap().push(intent);
        self.answer.clone()
    }
}

fn intent() -> BookingIntent {
    BookingIntent {
        idem_key: "claim-1:confirm-1".to_owned(),
        dup_key: b"dup-1".to_vec(),
        chat_jid: "120363000000000001@g.us".to_owned(),
        payload: "{\"trade\":1}".to_owned(),
        trade_day: IstDate {
            year: 2026,
            month: 11,
            day: 27,
        },
    }
}

fn tx() -> Box<dyn Tx> {
    Box::new(MockTx::new())
}

#[tokio::test]
async fn booking_post_hook_error_propagates_through_dyn() {
    let fake = FakeHook {
        seen: Mutex::new(Vec::new()),
        answer: Err(Error::new(ErrorCode::QuorumLost, "no standby ack")),
    };
    let hook: &dyn BookingPostHook = &fake;
    let mut tx = tx();
    let err = hook.on_confirm(&mut tx, intent()).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::QuorumLost);
    assert_eq!(fake.seen.lock().unwrap().as_slice(), &[intent()]);
}

#[tokio::test]
async fn booking_post_hook_returns_id_and_state_through_boxed_dyn() {
    let hook: Box<dyn BookingPostHook> = Box::new(FakeHook {
        seen: Mutex::new(Vec::new()),
        answer: Ok(BookingPostRef {
            booking_post_id: 7,
            state: "SENDING".to_owned(),
        }),
    });
    let mut tx = tx();
    let got = hook.on_confirm(&mut tx, intent()).await.unwrap();
    assert_eq!(got.booking_post_id, 7);
    assert_eq!(got.state, "SENDING");
}
