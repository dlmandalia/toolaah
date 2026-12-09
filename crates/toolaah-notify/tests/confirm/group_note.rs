//! Fixed group-note text per error code; WA never shows the code (04-lld/00-error-codes §3).

use toolaah_notify::confirm::group_note;
use toolaah_ports::ErrorCode;

const TABLE: &[(ErrorCode, &str)] = &[
    (
        ErrorCode::Validation,
        "Some details are missing or wrong. Please check and send again.",
    ),
    (
        ErrorCode::Ambiguous,
        "This can be read two ways. Please answer the question asked.",
    ),
    (
        ErrorCode::NotFound,
        "That item was not found. Please check the ref.",
    ),
    (
        ErrorCode::PayloadTooLarge,
        "The file is too large. Please send a file under 10 MB.",
    ),
    (
        ErrorCode::Unauthorized,
        "This message could not be accepted. Please tell the admin.",
    ),
    (
        ErrorCode::PreconditionRequired,
        "Please open the latest version and edit again.",
    ),
    (
        ErrorCode::VersionStale,
        "Someone changed this just now. Please check the latest version and send again.",
    ),
    (
        ErrorCode::DuplicateHeld,
        "This looks like a repeat of an earlier trade. Please confirm before it is saved.",
    ),
    (
        ErrorCode::BarAllocated,
        "That bar is already allotted to another trade.",
    ),
    (
        ErrorCode::WeightTolerance,
        "The bar weight is outside the allowed range for this commodity.",
    ),
    (
        ErrorCode::ReleasedLocked,
        "This cannot be changed because part of it is already delivered.",
    ),
    (
        ErrorCode::BlockedDo,
        "The DO cannot go ahead: a check or pack part is missing.",
    ),
    (
        ErrorCode::SeriesConflict,
        "That number is already used. Please use the next number.",
    ),
    (
        ErrorCode::ClaimLeaseLost,
        "This message is already being handled. No change was made.",
    ),
    (
        ErrorCode::SettleDupHeld,
        "Something went wrong. Please check the screen.",
    ),
    (
        ErrorCode::AskCasFailed,
        "Something went wrong. Please check the screen.",
    ),
    (
        ErrorCode::GateStillClosed,
        "Something went wrong. Please check the screen.",
    ),
    (
        ErrorCode::ApprovalRequired,
        "Something went wrong. Please check the screen.",
    ),
    (
        ErrorCode::InvoiceState,
        "Something went wrong. Please check the screen.",
    ),
    (
        ErrorCode::QuorumLost,
        "The system cannot save right now. It will retry; nothing was saved.",
    ),
    (
        ErrorCode::AiExhausted,
        "The message could not be read. Please answer the question asked.",
    ),
    (
        ErrorCode::Deadline,
        "This took too long and was not saved. Please send again.",
    ),
    (
        ErrorCode::Busy,
        "The system is busy. It will retry shortly.",
    ),
    (
        ErrorCode::RetryExhausted,
        "This could not be saved. Please send again.",
    ),
    (
        ErrorCode::Held,
        "This is not confirmed yet. Please wait for the confirmation.",
    ),
    (
        ErrorCode::Internal,
        "Something went wrong and nothing was saved. Please tell the admin.",
    ),
];

#[test]
fn confirm_group_note_exact_text_per_code() {
    assert_eq!(TABLE.len(), 26);
    for (code, text) in TABLE {
        assert_eq!(group_note(*code).unwrap(), *text, "{code:?}");
    }
}

#[test]
fn confirm_group_note_never_shows_a_code() {
    assert_eq!(ErrorCode::ALL.len(), TABLE.len());
    for &c in ErrorCode::ALL {
        let text = group_note(c).unwrap();
        assert!(!text.is_empty(), "{c:?}");
        assert!(text.len() <= 4096, "{c:?}");
        for &any in ErrorCode::ALL {
            assert!(!text.contains(any.as_str()), "{c:?} shows {}", any.as_str());
            assert!(
                !text.contains(&any.num().to_string()),
                "{c:?} shows {}",
                any.num()
            );
        }
    }
}
