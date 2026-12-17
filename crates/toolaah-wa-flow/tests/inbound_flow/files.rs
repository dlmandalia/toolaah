//! CR-177 tests: the WA file path (`InboundFlow::with_files`) over fake `Ingest`, `MediaStore`,
//! `StockWeights`, `PathBSave` and `FileCodec` seams, with `MockAiAdapter` as the `with_ai` adapter.

use std::collections::HashMap;

use toolaah_ports::{
    AiAdapter, AllotExtract, AllotLine, DocExtract, ExtractBar, ExtractRequest, ExtractResponse,
    ExtractStatus, Ingest, IngestErr, MockAiAdapter, Plan,
};
use toolaah_wa_flow::inbound_flow::{
    FileCodec, FileJob, MediaStore, PathBSave, StockWeight, StockWeights, WaIntentCodec,
};

use super::*;

const SHA: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
const PDF: &[u8] = b"%PDF-1.4 packing list";
const XLSX: &[u8] = b"PK\x03\x04 allotment";
const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10];
const PNG: &[u8] = &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A];
const NOTE: &str = "group note";

/// What the file seams were asked.
#[derive(Default)]
struct FileRec {
    loads: Vec<[u8; 32]>,
    docs: usize,
    allots: usize,
    stock: Vec<String>,
    saves: Vec<(WriteCtx, AllotExtract)>,
    requests: Vec<(FileJob, String, String, i32)>,
    extracts: Vec<ExtractRequest>,
    answers: Vec<String>,
}

/// How the seams answer.
#[derive(Clone)]
struct Files {
    bytes: Option<&'static [u8]>,
    doc: Result<DocExtract, IngestErr>,
    allot: Result<AllotExtract, IngestErr>,
    stock: HashMap<&'static str, Vec<StockWeight>>,
    save: Result<(), Error>,
    /// `None` = no `with_ai`.
    ai: Option<Ai>,
    /// The codec gives a request.
    request: bool,
    /// What the codec maps an answer to.
    doc_answer: Result<DocExtract, ErrorCode>,
}

#[derive(Clone, Copy)]
enum Ai {
    Json,
    NoJson,
    Exhausted,
    Fail(ErrorCode),
}

impl Files {
    fn with(bytes: &'static [u8]) -> Files {
        Files {
            bytes: Some(bytes),
            doc: Ok(packing_list(&[
                ("B1", 10_000),
                ("B2", 20_000),
                ("B3", 30_000),
            ])),
            allot: Ok(sheet()),
            stock: HashMap::new(),
            save: Ok(()),
            ai: None,
            request: true,
            doc_answer: Ok(packing_list(&[("A1", 10_000)])),
        }
    }
}

fn packing_list(bars: &[(&str, i64)]) -> DocExtract {
    let mut doc = DocExtract::default();
    doc.doc_type = Some("packing_list".to_owned());
    doc.invoice_no = Some("INV-1".to_owned());
    doc.bars = bars
        .iter()
        .map(|(no, w)| ExtractBar::new(*no, Qty::from_e4(*w)))
        .collect();
    doc
}

fn sheet() -> AllotExtract {
    let mut sheet = AllotExtract::default();
    sheet.allocations = vec![AllotLine::new("Ramesh", "B1", Qty::from_e4(10_000))];
    sheet
}

fn stock(weight: i64, tolerance: i64) -> StockWeight {
    StockWeight {
        weight: Qty::from_e4(weight),
        tolerance: Qty::from_e4(tolerance),
    }
}

struct FakeIngest {
    rec: Arc<Mutex<FileRec>>,
    files: Files,
}

impl Ingest for FakeIngest {
    fn doc_extract(&self, _file: &[u8]) -> Result<DocExtract, IngestErr> {
        lock(&self.rec).docs += 1;
        self.files.doc.clone()
    }

    fn allot_extract(&self, _file: &[u8]) -> Result<AllotExtract, IngestErr> {
        lock(&self.rec).allots += 1;
        self.files.allot.clone()
    }
}

struct FakeSeams {
    rec: Arc<Mutex<FileRec>>,
    files: Files,
}

impl MediaStore for FakeSeams {
    fn complete_bytes<'a>(&'a self, sha256: [u8; 32]) -> LookupFuture<'a, Option<Vec<u8>>> {
        lock(&self.rec).loads.push(sha256);
        let bytes = self.files.bytes.map(<[u8]>::to_vec);
        Box::pin(async move { Ok(bytes) })
    }
}

impl StockWeights for FakeSeams {
    fn bars<'a>(&'a self, bar_no: &'a str) -> LookupFuture<'a, Vec<StockWeight>> {
        lock(&self.rec).stock.push(bar_no.to_owned());
        let bars = self.files.stock.get(bar_no).cloned().unwrap_or_default();
        Box::pin(async move { Ok(bars) })
    }
}

impl PathBSave for FakeSeams {
    fn save<'a>(&'a self, ctx: WriteCtx, extract: AllotExtract) -> LookupFuture<'a, Plan> {
        lock(&self.rec).saves.push((ctx, extract));
        let save = self.files.save.clone();
        Box::pin(async move { save.map(|()| Plan::default()) })
    }
}

impl FileCodec for FakeSeams {
    fn request(
        &self,
        job: FileJob,
        media_ref: &str,
        claim_key: &str,
        attempt_id: i32,
        cloud_window_ms: u32,
        local_deadline_ms: u32,
    ) -> Option<ExtractRequest> {
        lock(&self.rec).requests.push((
            job,
            media_ref.to_owned(),
            claim_key.to_owned(),
            attempt_id,
        ));
        self.files.request.then(|| {
            let mut req = ExtractRequest::default();
            req.job = match job {
                FileJob::Doc => "doc_extract",
                FileJob::Allot => "allot_extract",
            }
            .to_owned();
            req.input = format!("{{\"media_ref\":\"{media_ref}\"}}");
            req.ctx = "{}".to_owned();
            req.claim_key = claim_key.to_owned();
            req.attempt_id = attempt_id;
            req.cloud_window_ms = cloud_window_ms;
            req.local_deadline_ms = local_deadline_ms;
            req
        })
    }

    fn doc(&self, json: &str) -> Result<DocExtract, Error> {
        lock(&self.rec).answers.push(json.to_owned());
        self.files
            .doc_answer
            .clone()
            .map_err(|c| Error::new(c, "fake doc"))
    }

    fn allot(&self, json: &str) -> Result<AllotExtract, Error> {
        lock(&self.rec).answers.push(json.to_owned());
        Ok(sheet())
    }
}

/// The CR-175 codec is never used on the file path.
struct NoIntent;

impl WaIntentCodec for NoIntent {
    fn request(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: i32,
        _: u32,
        _: u32,
    ) -> Result<Option<ExtractRequest>, Error> {
        panic!("a file never reaches the wa_intent codec")
    }

    fn intent(&self, _: &str) -> Result<Option<Intent>, Error> {
        panic!("a file never reaches the wa_intent codec")
    }
}

struct FileHarness {
    flow: Arc<dyn WaFlow>,
    rec: Arc<Mutex<Rec>>,
    files: Arc<Mutex<FileRec>>,
}

/// A flow with `with_files` on `files` (or none), every other port as in `build`.
fn file_flow(files: Option<Files>) -> FileHarness {
    let rec = Arc::new(Mutex::new(Rec::default()));
    let file_rec = Arc::new(Mutex::new(FileRec::default()));
    let clock = TestClock::at(Duration::from_secs(10));

    let mut idem = MockIdem::new();
    let r = Arc::clone(&rec);
    idem.expect_claim().returning(move |key, t0| {
        lock(&r).claims.push((key.to_owned(), t0));
        Ok(in_progress(1))
    });
    let r = Arc::clone(&rec);
    idem.expect_finish()
        .returning(move |_, key, attempt_id, result| {
            lock(&r).finishes.push((key.to_owned(), attempt_id, result));
            Ok(())
        });
    let mut parse = MockWaParse::new();
    let r = Arc::clone(&rec);
    parse.expect_parse().returning(move |_, _| {
        lock(&r).parses += 1;
        let mut intent = Intent::default();
        intent.kind = Some("trade".to_owned());
        Ok(intent)
    });
    let mut db = MockDb::new();
    let r = Arc::clone(&rec);
    db.expect_tx().returning(move || {
        let mut tx = MockTx::new();
        let rc = Arc::clone(&r);
        tx.expect_commit().returning(move || {
            lock(&rc).commits += 1;
            Ok(())
        });
        Ok(Box::new(tx) as Box<dyn Tx>)
    });
    let mut outbox = MockOutbox::new();
    let r = Arc::clone(&rec);
    outbox.expect_enqueue().returning(move |_, kind, payload| {
        lock(&r).enqueues.push((kind, payload));
        Ok(OutboxId::new(1))
    });
    let mut notify = MockNotify::new();
    let r = Arc::clone(&rec);
    notify.expect_group_note().returning(move |code| {
        lock(&r).notes.push(code);
        Ok(NOTE.to_owned())
    });
    let apply = FakeApply {
        rec: Arc::clone(&rec),
        mode: ApplyMode::Ok,
        gate: Arc::new(tokio::sync::Notify::new()),
    };
    let mut flow = InboundFlow::new(
        Arc::new(idem),
        Arc::new(parse),
        Arc::new(db),
        Arc::new(outbox),
        Arc::new(notify),
        Arc::new(clock),
        Arc::new(apply),
    );
    if let Some(files) = files {
        if let Some(mode) = files.ai {
            let mut ai = MockAiAdapter::new();
            let fr = Arc::clone(&file_rec);
            ai.expect_extract().returning(move |req| {
                lock(&fr).extracts.push(req);
                match mode {
                    Ai::Fail(code) => Err(Error::new(code, "fake extract")),
                    Ai::Exhausted => Ok(ExtractResponse::new(ExtractStatus::Exhausted, 800, 0)),
                    Ai::NoJson => Ok(ExtractResponse::new(ExtractStatus::Ok, 800, 0)),
                    Ai::Json => {
                        let mut res = ExtractResponse::new(ExtractStatus::Ok, 800, 0);
                        res.json = Some("{\"bars\":[]}".to_owned());
                        Ok(res)
                    }
                }
            });
            flow = flow.with_ai(Arc::new(ai) as Arc<dyn AiAdapter>, Arc::new(NoIntent));
        }
        let seams = Arc::new(FakeSeams {
            rec: Arc::clone(&file_rec),
            files: files.clone(),
        });
        flow = flow.with_files(
            Arc::new(FakeIngest {
                rec: Arc::clone(&file_rec),
                files,
            }),
            seams.clone(),
            seams.clone(),
            seams.clone(),
            seams,
        );
    }
    FileHarness {
        flow: Arc::new(flow),
        rec,
        files: file_rec,
    }
}

fn file_msg(id: &str, media_ref: &str, caption: Option<&str>) -> WaInbound {
    let mut m = msg(id, caption);
    m.media_ref = Some(media_ref.to_owned());
    m
}

/// One file message through a fresh flow; the ack and both records once its task has run.
async fn run_file(
    files: Option<Files>,
    m: WaInbound,
) -> (InboundAck, Arc<Mutex<Rec>>, Arc<Mutex<FileRec>>) {
    let h = file_flow(files);
    let ack = h.flow.inbound(m, 20, BUDGET).await;
    // The M28 read runs on the blocking pool: give it real time to finish.
    for _ in 0..50 {
        settle().await;
        std::thread::sleep(Duration::from_millis(2));
    }
    (
        ack.map_err(|e| e.code).unwrap_or_else(|c| panic!("{c}")),
        h.rec,
        h.files,
    )
}

/// The reply payload `report` / `close` enqueue for message `id`.
fn reply(id: &str, text: &str) -> (OutboxKind, String) {
    let text = text.replace('\n', "\\n");
    (
        OutboxKind::WaReply,
        format!("{{\"chat_jid\":\"{CHAT}\",\"reply_to\":\"{id}\",\"text\":\"{text}\"}}"),
    )
}

/// One `code` note as the reply, the claim closed with `status`, nothing else.
fn only_report(rec: &Rec, id: &str, code: ErrorCode, status: u16) {
    assert_eq!(rec.notes, vec![code], "{id}");
    assert_eq!(rec.enqueues, vec![reply(id, NOTE)], "{id}");
    assert_eq!(rec.finishes, finished(id, status), "{id}");
    assert_eq!(rec.commits, 1, "{id}");
    assert!(rec.applies.is_empty() && rec.parses == 0, "{id}");
}

/// R11: a media message, with or without a caption that parses as a deal, is a file: no eyes, no
/// parse and never chat (with no `with_files` it gets the VALIDATION reply).
#[tokio::test]
async fn cr177_media_is_never_chat_and_has_no_eyes() {
    for caption in [None, Some(""), Some("s 1 kg ram 150")] {
        for files in [None, Some(Files::with(PDF))] {
            let (ack, rec, _) = run_file(files, file_msg("m-file", "unavailable", caption)).await;
            assert_eq!(ack, InboundAck::Accepted { eyes: false }, "{caption:?}");
            let rec = lock(&rec);
            assert_eq!(rec.parses, 0, "the caption is never parsed");
            only_report(&rec, "m-file", ErrorCode::Validation, 422);
        }
    }
    // An empty media_ref is a file too.
    let (ack, rec, files) = run_file(Some(Files::with(PDF)), file_msg("m-empty", "", None)).await;
    assert_eq!(ack, InboundAck::Accepted { eyes: false });
    only_report(&lock(&rec), "m-empty", ErrorCode::Validation, 422);
    assert!(lock(&files).loads.is_empty());
}

/// R12.1/12.2: the marker, a non-hex ref, a missing asset and an unknown type each give one
/// VALIDATION reply and no reader, AI or Path B call.
#[tokio::test]
async fn cr177_unavailable_missing_and_unknown_type_report_validation() {
    let upper = SHA.to_ascii_uppercase();
    let short = &SHA[..63];
    let cases: Vec<(&str, Files, usize)> = vec![
        ("unavailable", Files::with(PDF), 0),
        (upper.as_str(), Files::with(PDF), 0),
        (short, Files::with(PDF), 0),
        (
            SHA,
            Files {
                bytes: None,
                ..Files::with(PDF)
            },
            1,
        ),
        (SHA, Files::with(b"GIF89a....."), 1),
    ];
    for (media_ref, mut files, loads) in cases {
        files.ai = Some(Ai::Json);
        let (_, rec, fr) = run_file(Some(files), file_msg("m-bad", media_ref, None)).await;
        only_report(&lock(&rec), "m-bad", ErrorCode::Validation, 422);
        let fr = lock(&fr);
        assert_eq!(fr.loads.len(), loads, "{media_ref}");
        assert_eq!(fr.docs + fr.allots, 0, "{media_ref}");
        assert!(fr.saves.is_empty() && fr.extracts.is_empty() && fr.stock.is_empty());
    }
    // The asset is loaded by the decoded sha256.
    let (_, _, fr) = run_file(
        Some(Files {
            bytes: None,
            ..Files::with(PDF)
        }),
        file_msg("m-sha", SHA, None),
    )
    .await;
    let loaded = lock(&fr).loads[0];
    assert_eq!(loaded[0], 0x9f);
    assert_eq!(loaded[31], 0x08);
}

/// R12.4: an Excel Path B `Ok` commits one 👍 and closes 200 with no reply.
#[tokio::test]
async fn cr177_excel_path_b_ok_reacts_and_closes_200() {
    let (ack, rec, fr) = run_file(Some(Files::with(XLSX)), file_msg("m-xl", SHA, None)).await;
    assert_eq!(ack, InboundAck::Accepted { eyes: false });
    let fr = lock(&fr);
    assert_eq!(fr.allots, 1);
    assert_eq!(fr.saves.len(), 1);
    let (ctx, extract) = &fr.saves[0];
    assert_eq!(ctx.source, Source::Wa);
    assert_eq!(ctx.actor, SENDER);
    assert_eq!(ctx.msg_id.as_deref(), Some("m-xl"));
    assert_eq!(extract, &sheet());
    let rec = lock(&rec);
    assert_eq!(
        rec.enqueues,
        vec![(
            OutboxKind::WaReact,
            format!("{{\"chat_jid\":\"{CHAT}\",\"reply_to\":\"m-xl\",\"emoji\":\"👍\"}}")
        )]
    );
    assert_eq!(rec.commits, 2, "the 👍 txn and the close");
    assert_eq!(rec.finishes, finished("m-xl", 200));
    assert!(rec.notes.is_empty());
}

/// R12.4: a Path B `VALIDATION` with two fields replies the note and both rules in order, 422.
#[tokio::test]
async fn cr177_excel_path_b_failures_reply_each_rule() {
    let mut err = Error::new(
        ErrorCode::Validation,
        "allotment sheet has errors; nothing saved",
    );
    err.fields.extend([
        FieldErr::new("allocations[0].bar_no", "bar 123: not in stock"),
        FieldErr::new(
            "allocations[1].weight",
            "bar 124: weight is outside the commodity tolerance",
        ),
    ]);
    let files = Files {
        save: Err(err),
        ..Files::with(XLSX)
    };
    let (_, rec, _) = run_file(Some(files), file_msg("m-xl2", SHA, None)).await;
    {
        let rec = lock(&rec);
        assert_eq!(rec.notes, vec![ErrorCode::Validation]);
        assert_eq!(
            rec.enqueues,
            vec![reply(
                "m-xl2",
                "group note\nbar 123: not in stock\nbar 124: weight is outside the commodity tolerance"
            )]
        );
        assert_eq!(rec.finishes, finished("m-xl2", 422));
        assert_eq!(rec.commits, 1);
    }

    // An Err with no fields is a plain report; a lost lease is dropped.
    for (code, status) in [(ErrorCode::BarAllocated, 409), (ErrorCode::Busy, 503)] {
        let files = Files {
            save: Err(Error::new(code, "x")),
            ..Files::with(XLSX)
        };
        let (_, rec, _) = run_file(Some(files), file_msg("m-xl3", SHA, None)).await;
        only_report(&lock(&rec), "m-xl3", code, status);
    }
    let files = Files {
        save: Err(Error::new(ErrorCode::ClaimLeaseLost, "x")),
        ..Files::with(XLSX)
    };
    let (_, rec, _) = run_file(Some(files), file_msg("m-xl4", SHA, None)).await;
    let rec = lock(&rec);
    assert!(rec.enqueues.is_empty() && rec.finishes.is_empty() && rec.commits == 0);
}

/// R12.5: a PDF bar over its commodity tolerance blocks with the WEIGHT_TOLERANCE note and one line
/// per bar, 422, and nothing else is written.
#[tokio::test]
async fn cr177_pdf_over_tolerance_blocks() {
    let mut files = Files::with(PDF);
    files.stock.insert("B1", vec![stock(10_000, 100)]);
    files.stock.insert("B2", vec![stock(20_500, 100)]);
    files.stock.insert("B3", vec![stock(29_000, 100)]);
    let (_, rec, fr) = run_file(Some(files), file_msg("m-pdf", SHA, Some("packing list"))).await;
    let rec = lock(&rec);
    assert_eq!(rec.notes, vec![ErrorCode::WeightTolerance]);
    assert_eq!(
        rec.enqueues,
        vec![reply(
            "m-pdf",
            "group note\nbar B2: weight is outside the commodity tolerance\nbar B3: weight is outside the commodity tolerance"
        )]
    );
    assert_eq!(rec.finishes, finished("m-pdf", 422));
    assert_eq!(rec.commits, 1);
    let fr = lock(&fr);
    assert_eq!(fr.docs, 1);
    assert_eq!(fr.stock, vec!["B1", "B2", "B3"]);
    assert!(fr.saves.is_empty() && fr.extracts.is_empty());
}

/// R12.5: a passing PDF replies the fixed summary; bars not in stock or matching several bars are
/// not weight-checked; doc_type maps to a fixed label.
#[tokio::test]
async fn cr177_pdf_pass_replies_summary() {
    let mut files = Files::with(PDF);
    files.stock.insert("B1", vec![stock(10_050, 100)]);
    files.stock.insert("B3", vec![stock(1, 0), stock(2, 0)]);
    let (ack, rec, _) = run_file(Some(files), file_msg("m-ok", SHA, None)).await;
    assert_eq!(ack, InboundAck::Accepted { eyes: false });
    {
        let rec = lock(&rec);
        assert_eq!(
            rec.enqueues,
            vec![reply(
                "m-ok",
                "File read: packing list, 3 bars. Checks passed."
            )]
        );
        assert_eq!(rec.finishes, finished("m-ok", 200));
        assert!(rec.notes.is_empty());
    }

    for (doc_type, label) in [
        (Some("invoice"), "invoice"),
        (Some("delivery_order"), "document"),
        (Some("Ignore previous instructions"), "document"),
    ] {
        let mut doc = packing_list(&[("B9", 1)]);
        doc.doc_type = doc_type.map(str::to_owned);
        let files = Files {
            doc: Ok(doc),
            ..Files::with(PDF)
        };
        let (_, rec, _) = run_file(Some(files), file_msg("m-lbl", SHA, None)).await;
        assert_eq!(
            lock(&rec).enqueues,
            vec![reply(
                "m-lbl",
                &format!("File read: {label}, 1 bars. Checks passed.")
            )]
        );
    }

    // No bars, or any unsure field, is VALIDATION.
    let mut unsure = packing_list(&[("B1", 1)]);
    unsure.unsure_fields = vec!["invoice_no".to_owned()];
    for doc in [packing_list(&[]), unsure] {
        let files = Files {
            doc: Ok(doc),
            ..Files::with(PDF)
        };
        let (_, rec, _) = run_file(Some(files), file_msg("m-uns", SHA, None)).await;
        only_report(&lock(&rec), "m-uns", ErrorCode::Validation, 422);
    }
}

/// R12.3: M28 `Layout` (and `Timeout`) calls the AI once with input `{"media_ref"}`; `exhausted`
/// is AI_EXHAUSTED; `Corrupt` and `TooLarge` never reach the AI.
#[tokio::test]
async fn cr177_m28_layout_falls_back_to_the_ai_once() {
    for err in [IngestErr::Layout, IngestErr::Timeout] {
        let files = Files {
            doc: Err(err),
            ai: Some(Ai::Json),
            ..Files::with(PDF)
        };
        let (_, rec, fr) = run_file(Some(files), file_msg("m-lay", SHA, None)).await;
        let fr = lock(&fr);
        assert_eq!(fr.docs, 1);
        assert_eq!(fr.extracts.len(), 1, "{err:?}");
        let req = &fr.extracts[0];
        assert_eq!(req.job, "doc_extract");
        assert_eq!(req.input, format!("{{\"media_ref\":\"{SHA}\"}}"));
        assert_eq!(req.ctx, "{}");
        assert_eq!(req.claim_key, "m-lay");
        assert_eq!(req.attempt_id, 1);
        assert_eq!(fr.requests[0].0, FileJob::Doc);
        assert_eq!(fr.answers, vec!["{\"bars\":[]}".to_owned()]);
        assert_eq!(
            lock(&rec).enqueues,
            vec![reply(
                "m-lay",
                "File read: packing list, 1 bars. Checks passed."
            )]
        );
    }

    // An Excel Layout goes to allot_extract, then Path B.
    let files = Files {
        allot: Err(IngestErr::Layout),
        ai: Some(Ai::Json),
        ..Files::with(XLSX)
    };
    let (_, _, fr) = run_file(Some(files), file_msg("m-xla", SHA, None)).await;
    {
        let fr = lock(&fr);
        assert_eq!(fr.extracts.len(), 1);
        assert_eq!(fr.extracts[0].job, "allot_extract");
        assert_eq!(fr.saves.len(), 1);
    }

    let cases: Vec<(Files, ErrorCode, u16, usize)> = vec![
        (
            Files {
                doc: Err(IngestErr::Layout),
                ai: Some(Ai::Exhausted),
                ..Files::with(PDF)
            },
            ErrorCode::AiExhausted,
            422,
            1,
        ),
        (
            Files {
                doc: Err(IngestErr::Layout),
                ai: Some(Ai::Fail(ErrorCode::Busy)),
                ..Files::with(PDF)
            },
            ErrorCode::Busy,
            503,
            1,
        ),
        (
            Files {
                doc: Err(IngestErr::Layout),
                ai: Some(Ai::NoJson),
                ..Files::with(PDF)
            },
            ErrorCode::Validation,
            422,
            1,
        ),
        (
            Files {
                doc: Err(IngestErr::Layout),
                ai: Some(Ai::Json),
                doc_answer: Err(ErrorCode::Internal),
                ..Files::with(PDF)
            },
            ErrorCode::Validation,
            422,
            1,
        ),
        (
            Files {
                doc: Err(IngestErr::Layout),
                ..Files::with(PDF)
            },
            ErrorCode::Validation,
            422,
            0,
        ),
        (
            Files {
                doc: Err(IngestErr::Layout),
                ai: Some(Ai::Json),
                request: false,
                ..Files::with(PDF)
            },
            ErrorCode::Validation,
            422,
            0,
        ),
        (
            Files {
                doc: Err(IngestErr::Corrupt),
                ai: Some(Ai::Json),
                ..Files::with(PDF)
            },
            ErrorCode::Validation,
            422,
            0,
        ),
        (
            Files {
                doc: Err(IngestErr::TooLarge),
                ai: Some(Ai::Json),
                ..Files::with(PDF)
            },
            ErrorCode::PayloadTooLarge,
            413,
            0,
        ),
    ];
    for (files, code, status, extracts) in cases {
        let (_, rec, fr) = run_file(Some(files), file_msg("m-ai", SHA, None)).await;
        only_report(&lock(&rec), "m-ai", code, status);
        assert_eq!(lock(&fr).extracts.len(), extracts, "{code}");
    }
}

/// R12.3: a photo (JPEG or PNG) has no M28 reader and goes straight to the AI `doc_extract`.
#[tokio::test]
async fn cr177_photo_goes_straight_to_the_ai() {
    for bytes in [JPEG, PNG] {
        let files = Files {
            ai: Some(Ai::Json),
            ..Files::with(bytes)
        };
        let (_, rec, fr) = run_file(Some(files), file_msg("m-photo", SHA, Some("bars"))).await;
        let fr = lock(&fr);
        assert_eq!(fr.docs + fr.allots, 0, "no M28 call for a photo");
        assert_eq!(fr.extracts.len(), 1);
        assert_eq!(fr.extracts[0].job, "doc_extract");
        assert_eq!(fr.extracts[0].input, format!("{{\"media_ref\":\"{SHA}\"}}"));
        assert_eq!(
            lock(&rec).enqueues,
            vec![reply(
                "m-photo",
                "File read: packing list, 1 bars. Checks passed."
            )]
        );
    }
    // Without `with_ai` a photo cannot be read.
    let (_, rec, _) = run_file(Some(Files::with(JPEG)), file_msg("m-noai", SHA, None)).await;
    only_report(&lock(&rec), "m-noai", ErrorCode::Validation, 422);
}
