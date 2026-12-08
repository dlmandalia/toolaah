//! xlsx bombs: a good workbook plus deflated padding parts that calamine never reads, so on the
//! unfixed reader each bomb still parses `Ok`.

use toolaah_ingest::xlsx::allot_extract;
use toolaah_ports::{AllotExtract, AllotLine, IngestErr};
use toolaah_types::Qty;

use crate::book::{crc32, n, one_sheet, s};
use crate::{MAX_INFLATED_BYTES, assert_bounded, crc, deflate, measure};

const MAX_ZIP_ENTRIES: usize = 1024;

/// One zip entry as written: method 0 (stored) or 8 (deflated), data as stored in the archive,
/// and the uncompressed size both headers declare.
struct Entry {
    name: String,
    method: u16,
    data: Vec<u8>,
    crc: u32,
    declared: u32,
}

fn stored(name: &str, data: Vec<u8>) -> Entry {
    Entry {
        name: name.to_owned(),
        method: 0,
        crc: crc32(&data),
        declared: data.len() as u32,
        data,
    }
}

/// A deflated entry of `pad` zero bytes whose headers declare `declared` bytes.
fn zeros(name: &str, pad: usize, declared: u32) -> Entry {
    Entry {
        name: name.to_owned(),
        method: 8,
        data: deflate(b"", pad, 0, b""),
        crc: crc(b"", pad, 0, b""),
        declared,
    }
}

/// The parts of the one-row workbook `book.rs` writes, as stored entries.
fn good_parts() -> Vec<Entry> {
    let file = one_sheet(vec![
        vec![s("Bar No"), s("Party"), s("Weight (kg)")],
        vec![s("0012"), s("Ramesh Jewellers"), n("1.0005")],
    ]);
    let mut parts = Vec::new();
    let mut at = 0;
    while file[at..].starts_with(&0x0403_4b50u32.to_le_bytes()) {
        let u16_at = |o: usize| usize::from(u16::from_le_bytes([file[at + o], file[at + o + 1]]));
        let size = u32::from_le_bytes([file[at + 18], file[at + 19], file[at + 20], file[at + 21]]);
        let (name_len, extra_len) = (u16_at(26), u16_at(28));
        let name = String::from_utf8(file[at + 30..at + 30 + name_len].to_vec()).unwrap();
        let start = at + 30 + name_len + extra_len;
        let end = start + size as usize;
        parts.push(stored(&name, file[start..end].to_vec()));
        at = end;
    }
    assert_eq!(
        parts.len(),
        5,
        "book.rs one-sheet workbook with shared-free cells"
    );
    parts
}

fn good_size(parts: &[Entry]) -> usize {
    parts.iter().map(|e| e.data.len()).sum()
}

fn expected() -> AllotExtract {
    let mut want = AllotExtract::default();
    want.allocations = vec![AllotLine::new(
        "Ramesh Jewellers",
        "0012",
        Qty::from_e4(10_005),
    )];
    want
}

/// Writes local headers, data, the central directory and an end record that claims `count`
/// entries.
fn zip_claiming(entries: &[Entry], count: u16) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for e in entries {
        let offset = out.len() as u32;
        let compressed = e.data.len() as u32;
        let name_len = e.name.len() as u16;
        let mut common = Vec::new();
        common.extend_from_slice(&20u16.to_le_bytes()); // version needed
        common.extend_from_slice(&0u16.to_le_bytes()); // flags
        common.extend_from_slice(&e.method.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes()); // time
        common.extend_from_slice(&0x21u16.to_le_bytes()); // date 1980-01-01
        common.extend_from_slice(&e.crc.to_le_bytes());
        common.extend_from_slice(&compressed.to_le_bytes());
        common.extend_from_slice(&e.declared.to_le_bytes());
        common.extend_from_slice(&name_len.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes()); // extra length

        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&common);
        out.extend_from_slice(e.name.as_bytes());
        out.extend_from_slice(&e.data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&common);
        central.extend_from_slice(&0u16.to_le_bytes()); // comment length
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(e.name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk
    out.extend_from_slice(&0u16.to_le_bytes()); // cd disk
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment length
    out
}

fn zip(entries: &[Entry]) -> Vec<u8> {
    zip_claiming(entries, entries.len() as u16)
}

/// The good workbook plus padding entries of the given inflated sizes.
fn padded(pads: &[usize]) -> Vec<u8> {
    let mut entries = good_parts();
    for (i, &pad) in pads.iter().enumerate() {
        entries.push(zeros(&format!("xl/media/pad{i}.bin"), pad, pad as u32));
    }
    zip(&entries)
}

/// The good workbook plus empty stored entries up to `total` entries.
fn many_entries(total: usize) -> Vec<Entry> {
    let mut entries = good_parts();
    let mut i = 0;
    while entries.len() < total {
        entries.push(stored(&format!("xl/media/e{i}.bin"), Vec::new()));
        i += 1;
    }
    entries
}

fn assert_corrupt(name: &str, file: &[u8]) {
    let (got, peak) = measure(|| allot_extract(file));
    assert_eq!(got, Err(IngestErr::Corrupt), "{name}");
    assert_bounded(name, file, peak);
    assert_eq!(allot_extract(file), got, "{name}: same bytes, same result");
}

fn assert_reads(name: &str, file: &[u8]) {
    let (got, peak) = measure(|| allot_extract(file));
    assert_eq!(got, Ok(expected()), "{name}");
    assert_bounded(name, file, peak);
}

#[test]
fn xlsx_bomb_good_workbook_reads() {
    assert_reads("good workbook", &zip(&good_parts()));
}

#[test]
fn xlsx_bomb_one_entry_just_over_cap_is_corrupt() {
    let pad = MAX_INFLATED_BYTES + 1 - good_size(&good_parts());
    assert_corrupt("one entry over cap", &padded(&[pad]));
}

#[test]
fn xlsx_bomb_total_exactly_at_cap_reads() {
    let pad = MAX_INFLATED_BYTES - good_size(&good_parts());
    assert_reads("total exactly at cap", &padded(&[pad]));
}

#[test]
fn xlsx_bomb_entries_each_under_cap_over_in_total_is_corrupt() {
    let left = MAX_INFLATED_BYTES + 1 - good_size(&good_parts());
    let third = left / 3;
    let pads = [third, third, left - 2 * third];
    assert!(pads.iter().all(|&p| p < MAX_INFLATED_BYTES));
    assert_corrupt("entries over cap in total", &padded(&pads));
}

#[test]
fn xlsx_bomb_entry_declaring_small_size_is_corrupt() {
    let mut entries = good_parts();
    entries.push(zeros("xl/media/liar.bin", MAX_INFLATED_BYTES + 1, 100));
    assert_corrupt("headers declare 100 bytes", &zip(&entries));
}

#[test]
fn xlsx_bomb_entry_count_over_cap_is_corrupt() {
    let file = zip(&many_entries(MAX_ZIP_ENTRIES + 1));
    assert_corrupt("1025 entries", &file);
}

#[test]
fn xlsx_bomb_entry_count_with_lying_end_record_is_corrupt() {
    let entries = many_entries(MAX_ZIP_ENTRIES + 1);
    assert_corrupt("end record claims 5", &zip_claiming(&entries, 5));
}

#[test]
fn xlsx_bomb_entry_count_exactly_cap_reads() {
    assert_reads("1024 entries", &zip(&many_entries(MAX_ZIP_ENTRIES)));
}
