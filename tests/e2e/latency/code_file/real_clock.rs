//! Real-clock driver for the U3.02a code path on the PC stack (CR-172).
//!
//! For each sample, [`RealClockDriver`] posts one GOWA-shaped inbound to
//! the LKS Bullion group through `toolaah-gowa-stub` (`POST /test/webhook`)
//! and polls `GET /test/sends` until the stub records a send that targets
//! that message and is not the 👀 claim reaction. t0 is the stub's webhook
//! `t0` and t7 is that send's `received_at`, both stub wall times in µs
//! (`replay/timing.rs`). t1..t6 stay unset: no per-message hop stamps
//! exist on the stack. The driver reads real time only through
//! [`Stopwatch`] and never sets or moves a fake clock.
//!
//! The file path returns `Unsupported(File)`: the bridge's GOWA mapper
//! forwards no `media_ref` and the WA flow reads none, so the stack has no
//! file-path inbound (`evidence/CR-172/defects.md`). Code-path messages
//! are never labelled as file.

use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use super::super::lib::{LatencyPath, Sample};
use super::driver::{DriveError, PathDriver};
use crate::replay::stub::{SendRecord, Stub, StubError, WebhookReply};
use crate::replay::timing::Stopwatch;

/// The 👀 "seen" reaction (FR-76 claim ack); never a reply.
pub const EYES: &str = "\u{1F440}";
/// The stack's LKS Bullion group: Settings `fr60_bullion_jid`, on the
/// `lks_jid_allowlist` in `tests/site/seed.sql`. The golden corpus group
/// `120363000000000000@g.us` is not on that allowlist, so core claims and
/// drops its messages with no reply (`evidence/CR-172/defects.md`).
pub const LKS_GROUP: &str = "120363000000000101@g.us";
/// Sender of every sample: an LKS member number no golden case uses.
pub const SENDER: &str = "919800000172@s.whatsapp.net";
/// Default wait for one reply, real time. Longer than the NFR-1 60 s
/// maximum, so a slow reply is measured and failed by the gate instead of
/// being cut off here.
pub const DEFAULT_WAIT: Duration = Duration::from_secs(65);
/// Default real pause between `GET /test/sends` polls.
pub const DEFAULT_POLL_PAUSE: Duration = Duration::from_millis(20);

/// The two stub calls the driver makes.
pub trait StubPort {
    /// `POST /test/webhook` with a GOWA webhook object.
    fn webhook(&mut self, payload: &Value) -> Result<WebhookReply, StubError>;
    /// `GET /test/sends`, records with `seq > after`.
    fn sends_after(&mut self, after: u64) -> Result<Vec<SendRecord>, StubError>;
}

/// The stack's stub over HTTP (`replay::stub::Stub`, unchanged).
impl StubPort for Stub {
    fn webhook(&mut self, payload: &Value) -> Result<WebhookReply, StubError> {
        Stub::webhook(self, payload)
    }

    fn sends_after(&mut self, after: u64) -> Result<Vec<SendRecord>, StubError> {
        Stub::sends_after(self, after)
    }
}

/// Wait knobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// Real time to wait for the reply after the post.
    pub wait: Duration,
    /// Real pause between polls.
    pub poll_pause: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            wait: DEFAULT_WAIT,
            poll_pause: DEFAULT_POLL_PAUSE,
        }
    }
}

/// Distinguishes drivers built in the same process and microsecond.
static INSTANCES: AtomicU64 = AtomicU64::new(0);

/// Real-clock [`PathDriver`] for the code path.
#[derive(Debug)]
pub struct RealClockDriver<S> {
    stub: S,
    cfg: Config,
    sw: Stopwatch,
    nonce: String,
    counter: u64,
}

impl<S: StubPort> RealClockDriver<S> {
    pub fn new(stub: S, cfg: Config) -> Self {
        let sw = Stopwatch::new();
        let instance = INSTANCES.fetch_add(1, Ordering::Relaxed);
        let nonce = format!(
            "{:X}P{:X}I{instance:X}",
            sw.wall_micros(),
            std::process::id()
        );
        Self {
            stub,
            cfg,
            sw,
            nonce,
            counter: 0,
        }
    }

    pub fn stub(&self) -> &S {
        &self.stub
    }

    /// A message id new for every sample and every run, built like the
    /// replay harness's `fresh_id`: wall-time nonce, process id, instance,
    /// counter and seq.
    fn fresh_id(&mut self, seq: usize) -> String {
        self.counter += 1;
        format!("LAT{}N{}S{seq}", self.nonce, self.counter)
    }

    /// Highest `seq` in the stub log now (0 when empty).
    fn baseline(&mut self) -> u64 {
        match self.stub.sends_after(0) {
            Ok(recs) => recs.iter().map(|r| r.seq).max().unwrap_or(0),
            Err(e) => {
                eprintln!("real_clock: baseline read failed: {e}");
                0
            }
        }
    }

    fn drive_code(&mut self, seq: usize) -> Result<Sample, DriveError> {
        let id = self.fresh_id(seq);
        let timeout = || DriveError::Timeout { msg_id: id.clone() };
        let after = self.baseline();
        let sent_at = iso_utc(self.sw.wall_micros());
        let hook = match self.stub.webhook(&code_message(&id, seq, &sent_at)) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("real_clock: {id}: webhook failed: {e}");
                return Err(timeout());
            }
        };
        if !(200..300).contains(&hook.bridge_status) {
            eprintln!(
                "real_clock: {id}: bridge answered the webhook with {}",
                hook.bridge_status
            );
            return Err(timeout());
        }
        let start = self.sw.now();
        let mut logged = false;
        loop {
            match self.stub.sends_after(after) {
                Ok(recs) => {
                    if let Some(r) = recs.iter().find(|r| is_reply_to(r, &id)) {
                        let mut s = Sample::new(LatencyPath::Code, id.clone())
                            .with_point(0, hook.t0_micros)
                            .with_point(7, r.received_at_micros);
                        s.outcome = "ok".into();
                        return Ok(s);
                    }
                }
                Err(e) if !logged => {
                    eprintln!("real_clock: {id}: sends read failed: {e}");
                    logged = true;
                }
                Err(_) => {}
            }
            if self.sw.now().saturating_sub(start) >= self.cfg.wait {
                return Err(timeout());
            }
            thread::sleep(self.cfg.poll_pause);
        }
    }
}

impl<S: StubPort> PathDriver for RealClockDriver<S> {
    fn drive(&mut self, path: LatencyPath, seq: usize) -> Result<Sample, DriveError> {
        match path {
            LatencyPath::Code => self.drive_code(seq),
            other => Err(DriveError::Unsupported(other)),
        }
    }
}

/// The send is this message's reply: it targets `msg_id` exactly and is
/// not the 👀 claim reaction.
pub fn is_reply_to(send: &SendRecord, msg_id: &str) -> bool {
    send.target_msg_id() == Some(msg_id) && !(send.kind == "reaction" && send.emoji() == Some(EYES))
}

/// Code-path (no AI) body for sample `seq`: the golden GC-01d outright
/// booking (`path: code`) with the price stepped by `seq`, so no two
/// bodies match (NFR-25 duplicate hold). On the test stack core answers it
/// with a text reply quoting the message (claim `http_status` 422, "Some
/// details are missing or wrong"): the stack has no Ledger wired and no
/// party seed, so the measured round trip ends in that refusal reply, not
/// a booking (`evidence/CR-172/defects.md`). "Total <n>" (GC-02e) and the
/// S111 booking get no reply there at all.
pub fn code_body(seq: usize) -> String {
    format!(
        "2 peti with GST price {} Parekh brothers Rajkot",
        180_301 + seq
    )
}

/// The GOWA webhook object for sample `seq` with message id `msg_id`,
/// stamped `timestamp` (ISO-8601 UTC).
pub fn code_message(msg_id: &str, seq: usize, timestamp: &str) -> Value {
    json!({
        "event": "message",
        "device_id": "628000000000@s.whatsapp.net",
        "payload": {
            "id": msg_id,
            "chat_id": LKS_GROUP,
            "from": SENDER,
            "from_name": "LKS member",
            "timestamp": timestamp,
            "is_from_me": false,
            "body": code_body(seq),
        }
    })
}

/// Comma-separated image digests (`U302A_IMAGE_DIGESTS`), blanks dropped.
pub fn digest_list(s: &str) -> Vec<String> {
    s.split(',')
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_string)
        .collect()
}

/// `us` since the epoch as ISO-8601 UTC with whole seconds
/// (`2026-12-17T08:15:00Z`), the GOWA `timestamp` shape.
pub fn iso_utc(us: i64) -> String {
    let secs = us.div_euclid(1_000_000);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // H. Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}
