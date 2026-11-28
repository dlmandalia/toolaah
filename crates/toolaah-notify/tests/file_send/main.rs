//! U1.50 (M22): one-party file ask, caption and send plan (FR-116, FR-117; 03-hld-modules §2 M22).
//! Every test name contains `file_send`, so `-E 'test(/file_send/)'` selects them all.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use toolaah_notify::file_send::{
    FileSend, FileSendInput, SendPlan, file_ask, file_caption, is_yes, send_plan,
};
use toolaah_ports::{AskKind, DocState, DocVersion, Error, ErrorCode};
use toolaah_types::{DocId, DocVersionId, PartyId};

fn version(ver: i32, state: DocState) -> DocVersion {
    DocVersion::new(DocVersionId::new(11), DocId::new(7), ver, [0; 32], state)
}

fn input<'a>(doc: &'a DocVersion, party_name: &'a str, chat_jid: &'a str) -> FileSendInput<'a> {
    FileSendInput {
        doc,
        party_id: PartyId::new(42),
        party_name,
        chat_jid,
    }
}

fn send(number: &str) -> FileSend {
    FileSend {
        number: number.to_string(),
        caption: "File v3".to_string(),
        doc_version_id: DocVersionId::new(11),
    }
}

fn validation<T: std::fmt::Debug>(out: Result<T, Error>) {
    match out {
        Err(e) => assert_eq!(e.code, ErrorCode::Validation, "{e}"),
        Ok(v) => panic!("expected VALIDATION, got Ok({v:?})"),
    }
}

/// AT-FR-116-a: a ready one-party file asks the group and sends nothing before a yes.
#[test]
fn at_fr_116_a_file_send() {
    let doc = version(3, DocState::Issued);
    let inp = input(&doc, "Acme Traders", "120363@g.us");
    let (ask, text) = file_ask(&inp).expect("file_ask");
    assert_eq!(ask.kind, AskKind::File);
    assert_eq!(ask.chat_jid, "120363@g.us");
    assert_eq!(ask.claim_key, None);
    assert_eq!(
        ask.payload,
        r#"{"doc_version_id":11,"doc_id":7,"ver":3,"party_id":42}"#
    );
    assert_eq!(
        text,
        "File v3 for Acme Traders is ready. Send it to their saved WhatsApp numbers? Reply yes to send."
    );
    for answer in [None, Some("no"), Some("y")] {
        assert_eq!(
            send_plan(&inp, answer, &["+911", "+912"]),
            Ok(SendPlan::NotApproved),
            "{answer:?}"
        );
    }
}

/// AT-FR-117-a: a yes from any member sends the file to every saved number of the party.
#[test]
fn at_fr_117_a_file_send() {
    let doc = version(3, DocState::Issued);
    let inp = input(&doc, "Acme Traders", "120363@g.us");
    let expected = Ok(SendPlan::Send(vec![send("+911"), send("+912")]));
    assert_eq!(
        send_plan(&inp, Some("YES"), &["+911", " +912 ", "+911"]),
        expected
    );
    assert_eq!(
        send_plan(&inp, Some("\"yes\""), &["+911", " +912 ", "+911"]),
        expected
    );
    assert_eq!(send_plan(&inp, Some("yes"), &[]), Ok(SendPlan::NoNumber));
}

/// The `Notify::file_send` port signature is met by `file_caption`.
#[test]
fn file_send_implements_port_against_mock() {
    // `toolaah-ports` feature `mock` is not a dev-dependency of this crate, so
    // the port shape is checked through a fn-pointer binding (spec criterion 5).
    let port: fn(&DocVersion) -> Result<String, Error> = file_caption;
    assert_eq!(
        port(&version(3, DocState::Issued)),
        Ok("File v3".to_string())
    );
    validation(port(&version(3, DocState::Draft)));
}

/// Every failure is a typed VALIDATION error and produces no output.
#[test]
fn file_send_errors_typed_zero_writes() {
    let bad_versions = [
        version(3, DocState::Draft),
        version(3, DocState::Superseded),
        version(0, DocState::Issued),
    ];
    for doc in &bad_versions {
        let inp = input(doc, "Acme Traders", "120363@g.us");
        validation(file_caption(doc));
        validation(file_ask(&inp));
        validation(send_plan(&inp, Some("yes"), &["+911"]));
    }

    let doc = version(3, DocState::Issued);
    for inp in [
        input(&doc, "  ", "120363@g.us"),
        input(&doc, "Acme Traders", ""),
    ] {
        validation(file_ask(&inp));
        validation(send_plan(&inp, Some("yes"), &["+911"]));
        validation(send_plan(&inp, None, &["+911"]));
    }

    let long_name = "A".repeat(4096);
    let inp = input(&doc, &long_name, "120363@g.us");
    validation(file_ask(&inp));

    let inp = input(&doc, "Acme Traders", "120363@g.us");
    validation(send_plan(&inp, Some("yes"), &["+911", " "]));
    validation(send_plan(&inp, None, &["+911", " "]));
}

#[test]
fn file_send_is_yes_examples() {
    for yes in ["yes", "YES", " Yes ", "\"yes\"", "\"YES\""] {
        assert!(is_yes(yes), "{yes:?}");
    }
    for no in ["no", "y", "yes please", "\"\"", "", "{\"answer\":\"yes\"}"] {
        assert!(!is_yes(no), "{no:?}");
    }
}

#[test]
fn file_send_caption_sent_v1_resend() {
    assert_eq!(
        file_caption(&version(1, DocState::Sent)),
        Ok("File v1".to_string())
    );
}
