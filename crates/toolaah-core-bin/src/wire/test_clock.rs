//! Wires `POST /v1/test/clock`, the fake-clock control of the e2e run (CR-120, D-603; 03-hld-test
//! §4, ADR-019; contracts/openapi/paths/test.yaml).
//!
//! - **Gates.** The route is compiled only with the cargo feature `test-clock` (off by default,
//!   so a default or prod build has no route and answers 404). At run time `app::run_test_clock`
//!   serves it only when the loaded `site.toml` has `site = "test"`; any other site runs on
//!   `SystemClock` with no route (404).
//! - **Clock.** With both gates on, the binary runs on the one `FakeClock` built in `main`, and
//!   `routes` moves that same clock. Time then stands still until a caller moves it: every
//!   in-binary wait (the 30 s DB-down limit, request deadlines, the shutdown drain and COMMIT
//!   waits, worker sleeps) passes only when the clock is advanced.
//! - **Body.** Read as raw bytes and parsed here, so no extractor rejection picks the status. A
//!   JSON object with exactly one key: `{"set": "<RFC 3339 UTC>"}` (`FakeClock::set`, wall time
//!   only; only `Z`/`z` and `+00:00` count as UTC, fractions past microseconds are truncated) or
//!   `{"advance_ms": <u64>}` (`FakeClock::advance`, wall and monotonic, wakes due sleepers).
//! - **Replies.** 200 `application/json` `{"now_utc_micros": <i64>, "monotonic_ms": <u64>}`,
//!   read from the clock after the move. Anything else is 400 `application/problem+json` with
//!   `VALIDATION` (1001) and the clock untouched. `edge::Problem` would send 1001 as 422
//!   (errors.toml), so the 400 body is built here with the same fields.
//! - **Mount.** `app::start_test_clock` mounts `routes` at `PATH` outside every `edge::wrap`:
//!   no `X-Source`, idempotency, load-shed or deadline layer applies. No `wire` fn; the U0.9 seed
//!   covers this file.
//! - **Default build.** The generated `wire_all` names every registry module, so this module must
//!   exist without the feature (an inner `#![cfg]` would remove it and break `wire_all`); every
//!   item sits in the feature-gated `route` below, and the module is empty in a default build.

#[cfg(feature = "test-clock")]
pub use route::{PATH, routes};

#[cfg(feature = "test-clock")]
mod route {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use axum::Router;
    use axum::body::to_bytes;
    use axum::extract::Request;
    use axum::http::header::CONTENT_TYPE;
    use axum::http::{HeaderValue, StatusCode};
    use axum::response::{IntoResponse, Response};
    use axum::routing::post;
    use serde_json::{Value, json};
    use toolaah_clock::{Clock, FakeClock, UtcTime};
    use toolaah_ports::ErrorCode;

    /// The route path.
    pub const PATH: &str = "/v1/test/clock";

    /// Largest body read; a longer one is 400.
    const BODY_CAP: usize = 4096;

    /// `POST` [`PATH`] moving `clock`; not edge-wrapped.
    pub fn routes(clock: FakeClock) -> Router {
        Router::new().route(
            PATH,
            post(move |req: Request| {
                let clock = clock.clone();
                async move { handle(&clock, req).await }
            }),
        )
    }

    /// One accepted move.
    #[derive(Debug, PartialEq, Eq)]
    enum Move {
        Set(UtcTime),
        Advance(u64),
    }

    async fn handle(clock: &FakeClock, req: Request) -> Response {
        let Ok(body) = to_bytes(req.into_body(), BODY_CAP).await else {
            return invalid("body could not be read or is too long");
        };
        match parse_body(&body) {
            Ok(Move::Set(t)) => clock.set(t),
            Ok(Move::Advance(ms)) => clock.advance(Duration::from_millis(ms)),
            Err(detail) => return invalid(detail),
        }
        let mono = u64::try_from(clock.monotonic().as_duration().as_millis()).unwrap_or(u64::MAX);
        let body = json!({"now_utc_micros": clock.now_utc().unix_micros(), "monotonic_ms": mono});
        let mut res = (StatusCode::OK, body.to_string()).into_response();
        res.headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        res
    }

    /// The body as one [`Move`], or the 400 detail.
    fn parse_body(body: &[u8]) -> Result<Move, &'static str> {
        let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(body) else {
            return Err("body must be a JSON object");
        };
        let mut keys = obj.iter();
        let (Some((key, value)), None) = (keys.next(), keys.next()) else {
            return Err("body must have exactly one key: set or advance_ms");
        };
        match key.as_str() {
            "set" => value
                .as_str()
                .and_then(parse_rfc3339)
                .map(Move::Set)
                .ok_or("set must be an RFC 3339 timestamp in UTC (Z or +00:00)"),
            "advance_ms" => value
                .as_u64()
                .map(Move::Advance)
                .ok_or("advance_ms must be a non-negative integer that fits in u64"),
            _ => Err("body must have exactly one key: set or advance_ms"),
        }
    }

    /// Per-process counter for the `trace_id` of the problems built here.
    static TRACE: AtomicU64 = AtomicU64::new(1);

    /// 400 problem+json with `VALIDATION` (1001) on `body`, in the `edge::Problem` shape.
    fn invalid(detail: &'static str) -> Response {
        let code = ErrorCode::Validation;
        let body = json!({
            "type": format!("urn:toolaah:err:{}", code.as_str()),
            "title": code.as_str(),
            "status": 400,
            "code": code.as_str(),
            "code_num": code.num(),
            "detail": detail,
            "fields": [{"path": "body", "rule": "test_clock"}],
            "trace_id": TRACE.fetch_add(1, Ordering::Relaxed).to_string(),
        });
        let mut res = (StatusCode::BAD_REQUEST, body.to_string()).into_response();
        res.headers_mut().insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        res
    }

    // ---- RFC 3339 ------------------------------------------------------------------------------

    /// Parses `YYYY-MM-DDTHH:MM:SS[.frac](Z|z|+00:00)`, as `toolaah-api` `routes/wa.rs` does but
    /// UTC only: every other offset, `-00:00` included, is `None`. Fractions past microseconds
    /// are truncated.
    fn parse_rfc3339(s: &str) -> Option<UtcTime> {
        let b = s.as_bytes();
        let year = digits(s, 0, 4)?;
        let month = digits(s, 5, 2)?;
        let day = digits(s, 8, 2)?;
        let hour = digits(s, 11, 2)?;
        let min = digits(s, 14, 2)?;
        let sec = digits(s, 17, 2)?;
        if b.get(4) != Some(&b'-')
            || b.get(7) != Some(&b'-')
            || !matches!(b.get(10), Some(b'T' | b't'))
            || b.get(13) != Some(&b':')
            || b.get(16) != Some(&b':')
        {
            return None;
        }
        if !(1..=12).contains(&month)
            || day < 1
            || day > days_in_month(year, month)
            || hour > 23
            || min > 59
            || sec > 59
        {
            return None;
        }
        let mut rest = s.get(19..)?;
        let mut micros = 0_i64;
        if let Some(frac) = rest.strip_prefix('.') {
            let n = frac.bytes().take_while(u8::is_ascii_digit).count();
            if n == 0 {
                return None;
            }
            for (i, d) in frac
                .bytes()
                .take(6)
                .take_while(u8::is_ascii_digit)
                .enumerate()
            {
                let place = 10_i64.pow(5 - u32::try_from(i).ok()?);
                micros += i64::from(d - b'0') * place;
            }
            rest = frac.get(n..)?;
        }
        if !matches!(rest, "Z" | "z" | "+00:00") {
            return None;
        }
        let days = days_from_civil(year, month, day);
        let secs = days * 86_400 + hour * 3600 + min * 60 + sec;
        Some(UtcTime::from_unix_micros(secs * 1_000_000 + micros))
    }

    /// `len` ASCII digits at byte `at` as a number.
    fn digits(s: &str, at: usize, len: usize) -> Option<i64> {
        let part = s.get(at..at + len)?;
        if !part.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    }

    fn days_in_month(year: i64, month: i64) -> i64 {
        match month {
            2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    /// Days since 1970-01-01 for a proleptic Gregorian date (H. Hinnant, `days_from_civil`).
    fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
        let y = if month <= 2 { year - 1 } else { year };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = (month + 9) % 12;
        let doy = (153 * mp + 2) / 5 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    #[cfg(test)]
    mod tests {
        use super::{Move, UtcTime, parse_body, parse_rfc3339};

        /// 2027-03-01T00:00:00Z in microseconds since the Unix epoch.
        const MAR_1: i64 = 1_803_859_200_000_000;

        fn at(micros: i64) -> Option<UtcTime> {
            Some(UtcTime::from_unix_micros(micros))
        }

        #[test]
        fn parses_the_utc_forms() {
            assert_eq!(parse_rfc3339("2027-03-01T00:00:00Z"), at(MAR_1));
            assert_eq!(parse_rfc3339("2027-03-01t00:00:00z"), at(MAR_1));
            assert_eq!(parse_rfc3339("2027-03-01T00:00:00+00:00"), at(MAR_1));
            assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), at(0));
            assert_eq!(
                parse_rfc3339("2027-03-01T00:00:01.5Z"),
                at(MAR_1 + 1_500_000)
            );
            assert_eq!(
                parse_rfc3339("2028-02-29T23:59:59.123456+00:00"),
                at(1_835_481_599_123_456)
            );
        }

        #[test]
        fn truncates_fractions_past_micros() {
            assert_eq!(
                parse_rfc3339("2027-03-01T00:00:00.1234569Z"),
                at(MAR_1 + 123_456)
            );
        }

        #[test]
        fn rejects_non_utc_offsets() {
            for s in [
                "2027-03-01T05:30:00+05:30",
                "2027-03-01T00:00:00-00:00",
                "2027-03-01T00:00:00+01:00",
                "2027-03-01T00:00:00-05:00",
                "2027-03-01T00:00:00+0000",
                "2027-03-01T00:00:00",
            ] {
                assert_eq!(parse_rfc3339(s), None, "{s}");
            }
        }

        #[test]
        fn rejects_bad_dates_and_shapes() {
            for s in [
                "2027-02-30T00:00:00Z",
                "2027-02-29T00:00:00Z",
                "2027-13-01T00:00:00Z",
                "2027-00-01T00:00:00Z",
                "2027-03-00T00:00:00Z",
                "2027-03-01T24:00:00Z",
                "2027-03-01T00:60:00Z",
                "2027-03-01T00:00:60Z",
                "2027-03-01 00:00:00Z",
                "2027-03-01T00:00:00.Z",
                "2027-03-01",
                "",
                "+2027-03-01T00:00:00Z",
                "2027-03-01T00:00:00ZZ",
            ] {
                assert_eq!(parse_rfc3339(s), None, "{s}");
            }
        }

        #[test]
        fn body_accepts_exactly_one_key() {
            assert_eq!(
                parse_body(br#"{"set":"2027-03-01T00:00:00Z"}"#),
                Ok(Move::Set(UtcTime::from_unix_micros(MAR_1)))
            );
            assert_eq!(parse_body(br#"{"advance_ms":0}"#), Ok(Move::Advance(0)));
            assert_eq!(
                parse_body(br#"{"advance_ms":18446744073709551615}"#),
                Ok(Move::Advance(u64::MAX))
            );
        }

        #[test]
        fn body_rejects_the_rest() {
            for b in [
                &b"not json"[..],
                b"",
                b"[]",
                b"null",
                b"{}",
                br#"{"set":"2027-03-01T00:00:00Z","advance_ms":1}"#,
                br#"{"reset":true}"#,
                br#"{"set":null}"#,
                br#"{"advance_ms":null}"#,
                br#"{"set":1}"#,
                br#"{"set":"2027-03-01T05:30:00+05:30"}"#,
                br#"{"advance_ms":-1}"#,
                br#"{"advance_ms":1.5}"#,
                br#"{"advance_ms":"10"}"#,
                br#"{"advance_ms":18446744073709551616}"#,
            ] {
                assert!(parse_body(b).is_err(), "{}", String::from_utf8_lossy(b));
            }
        }
    }
}
