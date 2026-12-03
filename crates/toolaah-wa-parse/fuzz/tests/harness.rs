//! U1.56 harness tests (spec Req 10): no fuzzer engine, run with `cargo +nightly test`
//! from `crates/toolaah-wa-parse/fuzz`.

use std::fs;
use std::path::{Path, PathBuf};

use toolaah_ports::{Intent, MockWaParse, ParseCtx, ParseErr, WaParse};
use toolaah_wa_parse_fuzz::readers::Group;
use toolaah_wa_parse_fuzz::{Case, GroupConfig, check_case, check_port, readers, run};

const BULLION: &str = "120363000000000001@g.us";
const DELIVERY: &str = "120363000000000002@g.us";

fn fuzz_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn seed(name: &str) -> Vec<u8> {
    fs::read(fuzz_dir().join("corpus/parse").join(name)).unwrap()
}

fn seeds() -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = fs::read_dir(fuzz_dir().join("corpus/parse"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, fs::read(&path).unwrap())
        })
        .filter(|(name, _)| name.starts_with("seed-"))
        .collect();
    out.sort();
    out
}

fn config() -> GroupConfig {
    GroupConfig {
        bullion_jid: BULLION.to_owned(),
        delivery_jid: DELIVERY.to_owned(),
    }
}

fn ctx(chat: &str) -> ParseCtx {
    let mut ctx = ParseCtx::default();
    ctx.chat_jid = chat.to_owned();
    ctx.sender = "919800000000@s.whatsapp.net".to_owned();
    ctx
}

/// AT-FR-60-a: with the fixed two-group config, the harness's group entry routes a booking
/// in the Bullion jid to Bullion and an allotment request in the Delivery jid to Delivery;
/// the same two in the other group are `WrongGroup`. Both seeds pass the Req 7 checks.
#[test]
fn fuzz_at_fr_60_a() {
    let booking = Case::decode(&seed("seed-fr60a-booking-in-bullion"));
    assert_eq!(booking.groups, config());
    assert_eq!(booking.ctx.chat_jid, BULLION);
    assert_eq!(booking.kind, "booking_sell");
    assert_eq!(booking.text, "1 peti -400 Usha Jwels");

    let delivery = Case::decode(&seed("seed-fr60a-allotment-in-delivery"));
    assert_eq!(delivery.groups, config());
    assert_eq!(delivery.ctx.chat_jid, DELIVERY);
    assert_eq!(delivery.kind, "allotment_request");
    assert_eq!(delivery.text, "Usha Jwels 2 peti today delivery");

    assert_eq!(
        readers::route(&booking.kind, &booking.ctx, &booking.groups),
        Ok(Group::Bullion)
    );
    assert_eq!(
        readers::route(&delivery.kind, &delivery.ctx, &delivery.groups),
        Ok(Group::Delivery)
    );
    for name in [
        "seed-wrong-group-booking-in-delivery",
        "seed-wrong-group-allotment-in-bullion",
    ] {
        let wrong = Case::decode(&seed(name));
        assert_eq!(
            readers::route(&wrong.kind, &wrong.ctx, &wrong.groups),
            Err(ParseErr::WrongGroup),
            "{name}"
        );
        assert_eq!(check_case(&wrong), Ok(()), "{name}");
    }

    for case in [&booking, &delivery] {
        assert_eq!(check_case(case), Ok(()));
    }
}

/// The generic port check accepts a `MockWaParse` for `Ok` and every `ParseErr` variant,
/// both as a concrete type and as `&dyn WaParse`.
#[test]
fn fuzz_implements_port_against_mock() {
    let mut ok = MockWaParse::new();
    ok.expect_parse().returning(|_, _| Ok(Intent::default()));
    assert_eq!(
        check_port("mock_ok", &ok, "Total 10", &ctx(BULLION)),
        Ok(())
    );
    let port: &dyn WaParse = &ok;
    assert_eq!(check_port("mock_dyn", port, "", &ctx(DELIVERY)), Ok(()));

    for err in [
        ParseErr::Unknown,
        ParseErr::Ambiguous("mcx", "net"),
        ParseErr::WrongGroup,
    ] {
        let mut mock = MockWaParse::new();
        mock.expect_parse().returning(move |_, _| Err(err));
        assert_eq!(
            check_port("mock_err", &mock, "149450", &ctx(BULLION)),
            Ok(())
        );
    }
}

/// Every checked-in `seed-*` file (other corpus files are git-ignored fuzzer output) and a
/// few bytes that are not UTF-8 pass the Req 7 checks for every table entry.
#[test]
fn fuzz_errors_typed_zero_writes() {
    let seeds = seeds();
    assert!(seeds.len() >= 10, "seed corpus is missing files");
    for (name, bytes) in &seeds {
        assert_eq!(run(bytes), Ok(()), "{name}");
    }
    for bytes in [
        &b"\xff\xfe"[..],
        &b"Total \xc3\x28 10"[..],
        &b"chat=\xff\n---\n10 more\x80"[..],
    ] {
        let case = Case::decode(bytes);
        assert!(
            case.text.contains('\u{fffd}') || case.ctx.chat_jid.contains('\u{fffd}'),
            "lossy decode"
        );
        assert_eq!(run(bytes), Ok(()));
    }
    assert!(!readers::TEXT_READERS.is_empty());
}

/// Req 4 byte layout: optional `key=value` header, a `---` line, then the message.
#[test]
fn fuzz_decode_layout() {
    let case = Case::decode(
        b"chat=c@g.us\nsender=s\nreply=m1\nedited=1\nbullion=b\ndelivery=d\nkind=k\nnoise\nx=y\n---\nhi\n---\nthere",
    );
    let mut want = Case {
        text: "hi\n---\nthere".to_owned(),
        kind: "k".to_owned(),
        ..Case::default()
    };
    want.ctx.chat_jid = "c@g.us".to_owned();
    want.ctx.sender = "s".to_owned();
    want.ctx.reply_to_msg_id = Some("m1".to_owned());
    want.ctx.edited = true;
    want.groups.bullion_jid = "b".to_owned();
    want.groups.delivery_jid = "d".to_owned();
    assert_eq!(case, want);

    let plain = Case::decode(b"10 more");
    assert_eq!(plain.text, "10 more");
    assert_eq!(plain.ctx, ParseCtx::default());
    assert!(!Case::decode(b"edited=0\n---\n").ctx.edited);
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Reader paths appear only in `src/readers.rs`.
#[test]
fn fuzz_reader_table_single_source() {
    let mut files = Vec::new();
    rust_files(&fuzz_dir().join("src"), &mut files);
    rust_files(&fuzz_dir().join("fuzz_targets"), &mut files);
    let table = fuzz_dir().join("src/readers.rs");
    assert!(files.contains(&table));
    for file in files {
        let body = fs::read_to_string(&file).unwrap();
        let named = [
            "booking::",
            "total::",
            "more::",
            "number_kind::",
            "groups::",
        ]
        .iter()
        .any(|path| body.contains(path));
        assert_eq!(named, file == table, "{}", file.display());
    }
}
