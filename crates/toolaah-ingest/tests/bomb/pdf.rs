//! pdf bombs: the AT-FR-63-a packing list with a Flate content stream padded past the cap, or
//! with extra objects the unfixed reader never decodes, so each bomb still parses there.

use toolaah_ingest::pdf::doc_extract;
use toolaah_ports::{DocExtract, ExtractBar, IngestErr};
use toolaah_types::Qty;

use crate::{MAX_INFLATED_BYTES, assert_bounded, measure, zlib, zlib_bytes};

const MAX_PDF_OBJECTS: usize = 20_000;

/// Lines of the AT-FR-63-a packing list (as in `tests/pdf/main.rs`).
const PACKING_LIST: [&str; 7] = [
    "PACKING LIST",
    "Invoice No: GST/26-27/77",
    "Bar No  Weight (kg)",
    "0012 1.0005",
    "0013 2.5",
    "0101 120.321",
    "Total 123.8215",
];

/// The `DocExtract` AT-FR-63-a expects from `PACKING_LIST`.
fn packing_list_extract() -> DocExtract {
    let mut want = DocExtract::default();
    want.doc_type = Some("packing_list".to_owned());
    want.invoice_no = Some("GST/26-27/77".to_owned());
    want.bars = vec![
        ExtractBar::new("0012", Qty::from_e4(10_005)),
        ExtractBar::new("0013", Qty::from_e4(25_000)),
        ExtractBar::new("0101", Qty::from_e4(1_203_210)),
    ];
    want
}

/// The packing-list content stream: Helvetica, one `Tj` per line.
fn content() -> Vec<u8> {
    let mut c = String::from("BT\n/F1 12 Tf\n14 TL\n50 750 Td\n");
    for line in PACKING_LIST {
        c.push_str(&format!("({line}) Tj\nT*\n"));
    }
    c.push_str("ET\n");
    c.into_bytes()
}

/// A stream object body: `<< dict /Length n >>` and the data.
fn stream(dict: &str, length: usize, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {length} >>\nstream\n").into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// Catalog, pages, page and font objects, then content object 5 and `extra` objects after it.
/// The xref lists objects 1..=5 plus `listed` of the extras; `trailer` is added to the trailer.
fn pdf(content_obj: Vec<u8>, extra: &[Vec<u8>], listed: usize, trailer: &str) -> Vec<u8> {
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
          /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        content_obj,
    ];
    objects.extend(extra.iter().cloned());
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let size = 5 + listed + 1;
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for off in offsets.iter().take(size - 1) {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R {trailer}>>\nstartxref\n{xref}\n%%EOF\n")
            .as_bytes(),
    );
    out
}

/// The packing list with a Flate content stream of the given inflated size (spaces padded).
fn flate_packing_list(inflated: usize, length: Option<usize>) -> Vec<u8> {
    let head = content();
    let data = zlib(&head, inflated - head.len(), b' ', b"");
    let obj = stream("/Filter /FlateDecode", length.unwrap_or(data.len()), &data);
    pdf(obj, &[], 0, "")
}

/// The plain packing list plus unreferenced extra objects, all in the xref.
fn with_extra(extra: &[Vec<u8>], trailer: &str) -> Vec<u8> {
    let c = content();
    pdf(stream("", c.len(), &c), extra, extra.len(), trailer)
}

fn assert_corrupt(name: &str, file: &[u8]) {
    let (got, peak) = measure(|| doc_extract(file));
    assert_eq!(got, Err(IngestErr::Corrupt), "{name}");
    assert_bounded(name, file, peak);
    assert_eq!(doc_extract(file), got, "{name}: same bytes, same result");
}

fn assert_reads(name: &str, file: &[u8]) {
    let (got, peak) = measure(|| doc_extract(file));
    assert_eq!(got, Ok(packing_list_extract()), "{name}");
    assert_bounded(name, file, peak);
}

#[test]
fn pdf_bomb_flate_packing_list_reads() {
    let c = content();
    let data = zlib_bytes(&c);
    let file = pdf(
        stream("/Filter /FlateDecode", data.len(), &data),
        &[],
        0,
        "",
    );
    assert_reads("AT-FR-63-a packing list, Flate", &file);
}

#[test]
fn pdf_bomb_flate_content_just_over_cap_is_corrupt() {
    assert_corrupt(
        "content inflates to cap + 1",
        &flate_packing_list(MAX_INFLATED_BYTES + 1, None),
    );
}

#[test]
fn pdf_bomb_flate_content_with_small_length_is_corrupt() {
    assert_corrupt(
        "/Length 100",
        &flate_packing_list(MAX_INFLATED_BYTES + 1, Some(100)),
    );
}

#[test]
fn pdf_bomb_double_flate_chain_over_cap_is_corrupt() {
    let head = content();
    let once = zlib(&head, MAX_INFLATED_BYTES + 1 - head.len(), b' ', b"");
    let twice = zlib_bytes(&once);
    let obj = stream("/Filter [/FlateDecode /FlateDecode]", twice.len(), &twice);
    assert_corrupt("Flate chain", &pdf(obj, &[], 0, ""));
}

#[test]
fn pdf_bomb_objects_over_cap_is_corrupt() {
    // Objects 6.. are not in the xref, so the unfixed reader never parses them.
    let extra = vec![b"null".to_vec(); MAX_PDF_OBJECTS + 1 - 5];
    let c = content();
    let file = pdf(stream("", c.len(), &c), &extra, 0, "");
    assert_corrupt("20 001 objects", &file);
}

#[test]
fn pdf_bomb_trailer_size_over_cap_is_corrupt() {
    let c = content();
    let mut file = pdf(stream("", c.len(), &c), &[], 0, "");
    let at = file.windows(8).position(|w| w == b"/Size 6 ").unwrap();
    file.splice(at..at + 8, b"/Size 20001 ".iter().copied());
    assert_corrupt("trailer /Size 20001", &file);
}

#[test]
fn pdf_bomb_lzw_filter_is_corrupt() {
    let extra = [stream("/Filter /LZWDecode", 4, b"\x80\x0b\x60\x50")];
    assert_corrupt("/LZWDecode", &with_extra(&extra, ""));
}

#[test]
fn pdf_bomb_ascii85_flate_chain_is_corrupt() {
    let extra = [stream("/Filter [/ASCII85Decode /FlateDecode]", 2, b"~>")];
    assert_corrupt("[/ASCII85Decode /FlateDecode]", &with_extra(&extra, ""));
}

#[test]
fn pdf_bomb_encrypted_trailer_is_corrupt() {
    let encrypt = format!(
        "<< /Filter /Standard /V 1 /R 2 /O <{0}> /U <{0}> /P -4 >>",
        "00".repeat(32)
    );
    let extra = [encrypt.into_bytes()];
    let trailer = format!("/Encrypt 6 0 R /ID [<{0}> <{0}>] ", "00".repeat(16));
    assert_corrupt("/Encrypt", &with_extra(&extra, &trailer));
}

#[test]
fn pdf_bomb_dct_image_stream_reads() {
    let extra = [stream("/Filter /DCTDecode", 4, b"\xff\xd8\xff\xd9")];
    assert_reads("/DCTDecode image", &with_extra(&extra, ""));
}

/// lopdf zero-fills two predictor rows of `Columns * Colors * max(8, bpc) / 8` bytes before it
/// reads any data, so a few inflated bytes ask for 2 x 20 MB here.
const HUGE_ROW: &str = "/DecodeParms << /Predictor 12 /Columns 20000000 >>";

#[test]
fn pdf_bomb_predictor_row_on_content_is_corrupt() {
    let data = zlib_bytes(&content());
    let obj = stream(
        &format!("/Filter /FlateDecode {HUGE_ROW}"),
        data.len(),
        &data,
    );
    assert_corrupt("content /Columns 20000000", &pdf(obj, &[], 0, ""));
}

#[test]
fn pdf_bomb_predictor_row_on_object_stream_is_corrupt() {
    // lopdf inflates every object stream in the xref while loading.
    let data = zlib_bytes(b"7 0 null");
    let extra = [stream(
        &format!("/Type /ObjStm /N 1 /First 4 /Filter /FlateDecode {HUGE_ROW}"),
        data.len(),
        &data,
    )];
    assert_corrupt("/ObjStm /Columns 20000000", &with_extra(&extra, ""));
}

#[test]
fn pdf_bomb_small_predictor_row_reads() {
    // PNG rows of 4 bytes, filter type 0, as producers write for xref and object streams.
    let mut c = content();
    c.resize(c.len().div_ceil(4) * 4, b' ');
    let rows: Vec<u8> = c
        .chunks(4)
        .flat_map(|row| [&[0][..], row].concat())
        .collect();
    let data = zlib_bytes(&rows);
    let obj = stream(
        "/Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 4 >>",
        data.len(),
        &data,
    );
    assert_reads("content /Predictor 12 /Columns 4", &pdf(obj, &[], 0, ""));
}
