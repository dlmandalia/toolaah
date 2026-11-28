//! Every failure gives a typed `toolaah_ports::Error` and writes nothing (04-lld/00-error-codes §2).

use std::sync::atomic::{AtomicUsize, Ordering};

use toolaah_ports::{Error, ErrorCode, FieldErr};
use toolaah_recon::eod::{Eod, EodRow, EodUpload};

use crate::{DAY, FakeReader, FakeStore, MockStore, block_on, ctx, dor, file, inv};

fn calls(counter: &AtomicUsize) -> usize {
    counter.load(Ordering::SeqCst)
}

fn db() -> Vec<EodRow> {
    vec![inv("INV-1", "Usha", &[100], 100)]
}

/// A mock store that fails the test if called.
fn store_never() -> MockStore {
    let mut store = MockStore::new();
    store.expect_day_rows().never();
    store
}

/// A mock store that returns `out` once.
fn store_returning(out: Result<Vec<EodRow>, Error>) -> MockStore {
    let mut store = MockStore::new();
    store
        .expect_day_rows()
        .times(1)
        .returning(move |_| out.clone());
    store
}

/// Runs a case that must fail before the store, against a never-called mock store and against the
/// fake store (not asked, rows unchanged). Returns the error and how often the reader was called.
fn before_store(read: Result<EodUpload, Error>, file: Vec<u8>) -> (Error, usize) {
    let (reader, mock_reads) = FakeReader::new(read.clone());
    let eod = Eod::new(reader, store_never());
    let mock_err = block_on(eod.eod(&ctx(), file.clone())).unwrap_err();

    let (reader, fake_reads) = FakeReader::new(read);
    let store = FakeStore::day(db());
    let before = store.snapshot();
    let eod = Eod::new(reader, store.clone());
    let fake_err = block_on(eod.eod(&ctx(), file)).unwrap_err();
    assert_eq!(store.asked(), vec![]);
    assert_eq!(store.snapshot(), before);

    assert_eq!(mock_err, fake_err);
    assert_eq!(calls(&mock_reads), calls(&fake_reads));
    (fake_err, calls(&fake_reads))
}

fn upload(rows: Vec<EodRow>) -> Result<EodUpload, Error> {
    Ok(EodUpload { day: DAY, rows })
}

#[test]
fn eod_errors_typed_zero_writes() {
    // File over 10 MB: PAYLOAD_TOO_LARGE before the reader or the store.
    let (err, reads) = before_store(upload(db()), vec![0; 10_485_761]);
    assert_eq!(err.code, ErrorCode::PayloadTooLarge);
    assert_eq!(reads, 0);

    // Exactly 10 MB is accepted.
    let (reader, reads) = FakeReader::rows(db());
    let store = FakeStore::day(db());
    let before = store.snapshot();
    let eod = Eod::new(reader, store.clone());
    assert_eq!(
        block_on(eod.eod(&ctx(), vec![0; 10_485_760])).unwrap(),
        vec![]
    );
    assert_eq!(calls(&reads), 1);
    assert_eq!(store.snapshot(), before);

    // Empty file: VALIDATION before the reader.
    let (err, reads) = before_store(upload(db()), Vec::new());
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(err.fields.as_slice(), &[FieldErr::new("file", "empty")]);
    assert_eq!(reads, 0);

    // Reader error: returned unchanged, store not called.
    let mut read_err = Error::new(ErrorCode::Validation, "not an EOD sheet");
    read_err.fields.push(FieldErr::new("file", "format"));
    let (err, reads) = before_store(Err(read_err.clone()), file());
    assert_eq!(err, read_err);
    assert_eq!(reads, 1);

    // Upload with no rows: VALIDATION, store not called.
    let (err, _) = before_store(upload(vec![]), file());
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(err.fields.as_slice(), &[FieldErr::new("rows", "empty")]);

    // Duplicate (kind, number) in the upload: VALIDATION naming the later row, store not called.
    // A DO and an invoice with the same number are not duplicates.
    let rows = vec![
        inv("A", "Usha", &[], 0),
        dor("A", "Usha", &[], 0),
        inv("B", "Usha", &[], 0),
        inv("A", "Usha", &[], 0),
    ];
    let (err, _) = before_store(upload(rows), file());
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(
        err.fields.as_slice(),
        &[FieldErr::new("rows[3].number", "duplicate")]
    );

    // With two duplicated documents, the first row that repeats an earlier one is named.
    let rows = vec![
        inv("A", "Usha", &[], 0),
        inv("B", "Usha", &[], 0),
        inv("B", "Usha", &[], 0),
        inv("A", "Usha", &[], 0),
    ];
    let (err, _) = before_store(upload(rows), file());
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(
        err.fields.as_slice(),
        &[FieldErr::new("rows[2].number", "duplicate")]
    );

    // Store INTERNAL: returned unchanged.
    let store_err = Error::new(ErrorCode::Internal, "db down");
    let (reader, _) = FakeReader::rows(db());
    let eod = Eod::new(reader, store_returning(Err(store_err.clone())));
    assert_eq!(block_on(eod.eod(&ctx(), file())).unwrap_err(), store_err);

    // Store BUSY: returned unchanged, not mapped to INTERNAL.
    let store_err = Error::new(ErrorCode::Busy, "permit full");
    let (reader, _) = FakeReader::rows(db());
    let eod = Eod::new(reader, store_returning(Err(store_err.clone())));
    assert_eq!(block_on(eod.eod(&ctx(), file())).unwrap_err(), store_err);

    // Store returns the same document twice: contract broken, INTERNAL; the fake store is unchanged.
    let dup = vec![
        inv("INV-1", "Usha", &[100], 100),
        dor("INV-1", "Usha", &[100], 100),
        inv("INV-1", "Usha", &[100], 100),
    ];
    let (reader, _) = FakeReader::rows(db());
    let eod = Eod::new(reader, store_returning(Ok(dup.clone())));
    assert_eq!(
        block_on(eod.eod(&ctx(), file())).unwrap_err().code,
        ErrorCode::Internal
    );
    let (reader, _) = FakeReader::rows(db());
    let store = FakeStore::day(dup);
    let before = store.snapshot();
    let eod = Eod::new(reader, store.clone());
    assert_eq!(
        block_on(eod.eod(&ctx(), file())).unwrap_err().code,
        ErrorCode::Internal
    );
    assert_eq!(store.asked(), vec![DAY]);
    assert_eq!(store.snapshot(), before);
}
