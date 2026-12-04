//! WA entry: the four-token grammar (m3), help with no query, and the actor resolver on the same
//! transaction as the query with its party as `$1` (api.md §2; m2, R9-R11b, R15).

use std::time::Duration;

use toolaah_read::pending_delivery::{
    ACCEPTED_TOKENS, Entry, ReportError, Scope, WaReply, is_report_command, normalize_command,
};

use crate::{Plan, fixture_rows, resolver, service};

const WAIT: Duration = Duration::from_secs(2);
const SENDER: &str = "919876543210@s.whatsapp.net";
const CHAT: &str = "120363000000000001@g.us";

#[test]
fn pending_delivery_wa_grammar_accepts_four_tokens_and_variants() {
    assert_eq!(
        ACCEPTED_TOKENS,
        [
            "pending delivery",
            "pending-delivery",
            "pendingdelivery",
            "pending"
        ]
    );
    for text in [
        "pending delivery",
        "  Pending   DELIVERY ",
        "/pending delivery",
        "pending-delivery",
        "/Pending-Delivery",
        "PendingDelivery",
        "pending",
        "\tPENDING\n",
        "/pending",
    ] {
        assert!(is_report_command(text), "{text:?}");
    }
    assert_eq!(
        normalize_command("  /Pending \t Delivery "),
        "pending delivery"
    );
}

#[test]
fn pending_delivery_wa_grammar_rejects_extra_words() {
    for text in [
        "pending delivery 12/12",
        "pending 2026-12-10",
        "pending delivery Mehta",
        "pending for party A",
        "what is pending?",
        "pending.",
        "//pending",
        "pend",
        "",
        "   ",
    ] {
        assert!(!is_report_command(text), "{text:?}");
    }
}

#[tokio::test]
async fn pending_delivery_wa_help_runs_no_query_and_no_error() {
    for text in ["pending delivery 12/12", "pending Mehta", "hello", ""] {
        let (svc, log) = service(Plan::default(), WAIT);
        let r = resolver(&log, || Ok(Scope::AllParties));
        let reply = svc.wa(&r, text, SENDER, CHAT).await.unwrap();
        assert!(matches!(reply, WaReply::Help), "{text:?}");
        let log = log.lock().unwrap();
        assert_eq!((log.begins, log.queries.len(), log.audits.len()), (0, 0, 0));
        assert!(log.resolved_on.is_empty());
    }
}

#[tokio::test]
async fn pending_delivery_wa_resolver_shares_the_query_transaction_m2() {
    let (svc, log) = service(
        Plan {
            rows: fixture_rows(),
            ..Plan::default()
        },
        WAIT,
    );
    let r = resolver(&log, || Ok(Scope::Party(2)));
    let reply = svc.wa(&r, "pending", SENDER, CHAT).await.unwrap();
    let WaReply::Report(report) = reply else {
        panic!("expected a report");
    };
    assert!(!report.sections.is_empty());
    let log = log.lock().unwrap();
    assert_eq!((log.begins, log.commits, log.aborts), (1, 1, 0));
    assert_eq!(log.resolved_on, [1]);
    assert_eq!(log.actor_reads, [(1, format!("number {SENDER}"))]);
    assert_eq!(log.queries, [(1, Some(2))]);
}

#[tokio::test]
async fn pending_delivery_party_param_comes_only_from_resolver() {
    let (svc, log) = service(Plan::default(), WAIT);
    // Staff in lks_group: no filter, even if the text names a party it is help, not a filter.
    let staff = resolver(&log, || Ok(Scope::AllParties));
    svc.wa(&staff, "pending delivery", SENDER, CHAT)
        .await
        .unwrap();
    let help = svc
        .wa(&staff, "pending delivery party 7", SENDER, CHAT)
        .await
        .unwrap();
    assert!(matches!(help, WaReply::Help));
    let own = resolver(&log, || Ok(Scope::Party(7)));
    svc.wa(&own, "/pending", SENDER, CHAT).await.unwrap();
    svc.http("", &[], b"").await.unwrap();
    let log = log.lock().unwrap();
    assert_eq!(log.queries, [(1, None), (2, Some(7)), (3, None)]);
}

#[tokio::test]
async fn pending_delivery_wa_actor_denied_2027_no_query_no_commit() {
    let (svc, log) = service(
        Plan {
            rows: fixture_rows(),
            ..Plan::default()
        },
        WAIT,
    );
    let r = resolver(&log, || Err(ReportError::Actor));
    let err = svc.wa(&r, "pending", SENDER, CHAT).await.unwrap_err();
    assert_eq!(
        (err.code_num(), err.code(), err.http_status()),
        (2027, "PENDING_DELIVERY_ACTOR", 403)
    );
    let log = log.lock().unwrap();
    assert_eq!((log.begins, log.commits, log.aborts), (1, 0, 1));
    assert!(log.queries.is_empty());
    // The resolver audits its own 2027 (jid_lookup); the runner adds none.
    assert!(log.audits.iter().all(|(e, _)| *e != Entry::Wa));
}
