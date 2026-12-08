//! CR-102 S-04: the bounded pre-scan `doc_extract` runs on the raw bytes before `pdf-extract`
//! (caps and reasons in the parent module doc). It never trusts lopdf's own loading, `/Length`,
//! `/DL` or xref offsets, and when a raw-byte heuristic is unsure it counts more, not less.
//!
//! - Every `obj` keyword not preceded by a letter counts as one object, plus the `/N` of every
//!   stream dictionary (object streams hold `/N` objects with no `obj` keyword).
//! - The dictionary after each `obj` and `trailer` keyword is read at its top level: `/Encrypt`
//!   is `Corrupt`, an integer `/Size` over the object cap is `Corrupt`.
//! - A dictionary followed by `stream` has its `/Filter` measured: none or one image filter adds
//!   0; a chain of only `FlateDecode` / `Fl` (at most `MAX_FLATE_CHAIN`) is inflated from the
//!   first body byte into a fixed buffer, every stage's output counted, until the zlib end
//!   marker or the total passes the cap. A stage that fails with no output is retried as raw
//!   deflate after its 2-byte header, as lopdf does. Anything else is `Corrupt`.
//! - A Flate stream's top-level `/DecodeParms`, when it is a direct dictionary (lopdf ignores
//!   any other value), is read as lopdf reads it: a `/Predictor` of 10..=15 makes lopdf zero-fill
//!   two rows of `max(1, Columns) * max(1, Colors) * max(8, BitsPerComponent) / 8` bytes before
//!   it reads any data, so two rows over `MAX_PREDICTOR_BYTES` are `Corrupt`. One of these keys
//!   that is not a direct integer, or is given twice, counts as over the cap.
//! - A `stream` keyword that no parsed dictionary owns is `Corrupt`, so a dictionary this scan
//!   reads differently from lopdf cannot hide a stream.

use std::cell::Cell;
use std::io::{self, Read};

use flate2::read::{DeflateDecoder, ZlibDecoder};
use toolaah_ports::IngestErr;

use super::{MAX_FLATE_CHAIN, MAX_INFLATED_BYTES, MAX_PDF_OBJECTS, MAX_PREDICTOR_BYTES};

/// Runs the pre-scan; `Corrupt` when a cap is passed or a stream cannot be measured.
pub(super) fn prescan(file: &[u8]) -> Result<(), IngestErr> {
    let mut scan = Scan {
        file,
        objects: 0,
        inflated: Cell::new(0),
        parsed_until: 0,
        unowned: find_stream(file, 0),
        trailer: None,
    };
    let mut from = 0;
    while let Some((start, after, kind)) = next_anchor(file, from) {
        from = after;
        if kind == Kind::Obj {
            scan.add_objects(1)?;
            if start < scan.parsed_until {
                continue;
            }
        }
        scan.object(after, kind)?;
    }
    match scan.unowned {
        Some(_) => Err(IngestErr::Corrupt),
        None => Ok(()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Obj,
    Trailer,
}

/// How a stream's `/Filter` is measured.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Chain {
    /// No filter: the raw bytes are already inside the 10 MiB input.
    Plain,
    /// One image-only filter, which `pdf-extract` never decodes.
    Image,
    /// This many `FlateDecode` stages.
    Flate(usize),
    /// Any other filter, mix or indirect value.
    Unmeasurable,
}

/// What the scan needs from one dictionary's top level.
#[derive(Debug, PartialEq, Eq)]
struct Dict {
    /// Offset just past the closing `>>`.
    end: usize,
    filter: Chain,
    /// Bytes of the two predictor rows lopdf allocates per Flate stage (saturating).
    predictor: usize,
    n: Option<usize>,
    size: Option<usize>,
    encrypt: bool,
}

struct Scan<'a> {
    file: &'a [u8],
    objects: usize,
    inflated: Cell<usize>,
    /// End of the last dictionary read; `obj` keywords before it are inside it.
    parsed_until: usize,
    /// The next raw `stream` keyword no dictionary has owned yet.
    unowned: Option<usize>,
    /// Cached start of the next `trailer` keyword at or after some offset.
    trailer: Option<Option<usize>>,
}

impl Scan<'_> {
    fn add_objects(&mut self, n: usize) -> Result<(), IngestErr> {
        self.objects = self.objects.saturating_add(n);
        if self.objects > MAX_PDF_OBJECTS {
            return Err(IngestErr::Corrupt);
        }
        Ok(())
    }

    /// Dictionaries never run past the next `trailer` keyword, so each byte is read once.
    fn bound(&mut self, from: usize) -> usize {
        let stale = match self.trailer {
            None => true,
            Some(Some(at)) => at < from,
            Some(None) => false,
        };
        if stale {
            self.trailer = Some(next_trailer(self.file, from));
        }
        self.trailer.flatten().unwrap_or(self.file.len())
    }

    /// Reads the dictionary after an `obj` or `trailer` keyword and measures its stream.
    fn object(&mut self, after: usize, kind: Kind) -> Result<(), IngestErr> {
        let file = self.file;
        let bound = self.bound(after);
        let at = skip_space(file, after, bound);
        if !file.get(at..bound).is_some_and(|b| b.starts_with(b"<<")) {
            return Ok(());
        }
        let dict = read_dict(file, at + 2, bound).ok_or(IngestErr::Corrupt)?;
        self.parsed_until = dict.end;
        if dict.encrypt || dict.size.is_some_and(|size| size > MAX_PDF_OBJECTS) {
            return Err(IngestErr::Corrupt);
        }
        let keyword = skip_space(file, dict.end, file.len());
        if kind == Kind::Trailer
            || !file
                .get(keyword..)
                .is_some_and(|b| b.starts_with(b"stream"))
        {
            return Ok(());
        }
        self.own_stream(keyword)?;
        let body = body_start(file, keyword + 6);
        self.parsed_until = body;
        self.add_objects(dict.n.unwrap_or(0))?;
        match dict.filter {
            Chain::Plain | Chain::Image => Ok(()),
            Chain::Unmeasurable => Err(IngestErr::Corrupt),
            Chain::Flate(_) if dict.predictor > MAX_PREDICTOR_BYTES => Err(IngestErr::Corrupt),
            Chain::Flate(stages) => self.inflate(file.get(body..).unwrap_or_default(), stages),
        }
    }

    /// Marks the `stream` keyword at `at` as owned; an earlier unowned one is `Corrupt`.
    fn own_stream(&mut self, at: usize) -> Result<(), IngestErr> {
        match self.unowned {
            Some(next) if next < at => Err(IngestErr::Corrupt),
            Some(next) if next == at => {
                self.unowned = find_stream(self.file, at + 6);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Inflates `stages` chained zlib streams from `body`, counting every stage's output.
    fn inflate(&self, body: &[u8], stages: usize) -> Result<(), IngestErr> {
        let mut raw = [false; MAX_FLATE_CHAIN];
        loop {
            let states: [Stage; MAX_FLATE_CHAIN] = Default::default();
            let mut reader: Box<dyn Read + '_> = Box::new(body);
            for (k, state) in states.iter().enumerate().take(stages) {
                let decoder: Box<dyn Read + '_> = if raw.get(k).copied().unwrap_or(false) {
                    let mut input = reader;
                    let _ = io::copy(&mut input.by_ref().take(2), &mut io::sink());
                    Box::new(DeflateDecoder::new(input))
                } else {
                    Box::new(ZlibDecoder::new(reader))
                };
                reader = Box::new(Counted {
                    inner: decoder,
                    state,
                    total: &self.inflated,
                });
            }
            let mut buf = [0u8; 16 * 1024];
            while reader.read(&mut buf).is_ok_and(|n| n > 0) {}
            drop(reader);
            if self.inflated.get() > MAX_INFLATED_BYTES {
                return Err(IngestErr::Corrupt);
            }
            let retry = states
                .iter()
                .take(stages)
                .position(|s| s.failed.get() && s.produced.get() == 0);
            match retry.and_then(|k| raw.get_mut(k)) {
                Some(slot) if !*slot => *slot = true,
                _ => return Ok(()),
            }
        }
    }
}

/// One inflate stage's outcome.
#[derive(Default)]
struct Stage {
    produced: Cell<usize>,
    failed: Cell<bool>,
}

/// Counts what `inner` produces into the shared total. A read error ends the stage (it reads as
/// the end of input to the next stage, as lopdf keeps a failed stage's partial output), and no
/// read runs once the total has passed the cap.
struct Counted<'s, R> {
    inner: R,
    state: &'s Stage,
    total: &'s Cell<usize>,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let room = (MAX_INFLATED_BYTES + 1).saturating_sub(self.total.get());
        let Some(chunk) = buf.get_mut(..room.min(buf.len())) else {
            return Ok(0);
        };
        if chunk.is_empty() || self.state.failed.get() {
            return Ok(0);
        }
        match self.inner.read(chunk) {
            Ok(n) => {
                self.state
                    .produced
                    .set(self.state.produced.get().saturating_add(n));
                self.total.set(self.total.get().saturating_add(n));
                Ok(n)
            }
            Err(_) => {
                self.state.failed.set(true);
                Ok(0)
            }
        }
    }
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\0' | b'\x0c')
}

fn is_delimiter(b: u8) -> bool {
    b"()<>[]{}/%".contains(&b)
}

fn is_regular(b: u8) -> bool {
    !is_space(b) && !is_delimiter(b)
}

/// The next `obj` (not preceded by a letter) or `trailer` (preceded by no regular byte and
/// followed by a dictionary) keyword at or after `from`: `(start, after, kind)`.
fn next_anchor(file: &[u8], from: usize) -> Option<(usize, usize, Kind)> {
    let mut at = from;
    while let Some(rest) = file.get(at..) {
        let i = at + rest.iter().position(|&b| b == b'o' || b == b't')?;
        if is_obj(file, i) {
            return Some((i, i + 3, Kind::Obj));
        }
        if is_trailer(file, i) {
            return Some((i, i + 7, Kind::Trailer));
        }
        at = i + 1;
    }
    None
}

fn is_obj(file: &[u8], i: usize) -> bool {
    file.get(i..).is_some_and(|b| b.starts_with(b"obj"))
        && !i
            .checked_sub(1)
            .and_then(|p| file.get(p))
            .is_some_and(u8::is_ascii_alphabetic)
}

fn is_trailer(file: &[u8], i: usize) -> bool {
    file.get(i..).is_some_and(|b| b.starts_with(b"trailer"))
        && !i
            .checked_sub(1)
            .and_then(|p| file.get(p))
            .is_some_and(|&b| is_regular(b))
        && file
            .get(skip_space(file, i + 7, file.len())..)
            .is_some_and(|b| b.starts_with(b"<<"))
}

fn next_trailer(file: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    while let Some(rest) = file.get(at..) {
        let i = at + rest.iter().position(|&b| b == b't')?;
        if is_trailer(file, i) {
            return Some(i);
        }
        at = i + 1;
    }
    None
}

/// The next `stream` keyword lopdf could read at or after `from`: no regular byte before it,
/// then optional spaces or tabs and an end of line.
fn find_stream(file: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    while let Some(rest) = file.get(at..) {
        let i = at + rest.windows(6).position(|w| w == b"stream")?;
        let before_ok = !i
            .checked_sub(1)
            .and_then(|p| file.get(p))
            .is_some_and(|&b| is_regular(b));
        let mut after = i + 6;
        while file.get(after).is_some_and(|&b| b == b' ' || b == b'\t') {
            after += 1;
        }
        if before_ok && file.get(after).is_some_and(|&b| b == b'\r' || b == b'\n') {
            return Some(i);
        }
        at = i + 1;
    }
    None
}

/// First body byte after the `stream` keyword: spaces or tabs, then one end of line.
fn body_start(file: &[u8], mut at: usize) -> usize {
    while file.get(at).is_some_and(|&b| b == b' ' || b == b'\t') {
        at += 1;
    }
    if file.get(at..).is_some_and(|b| b.starts_with(b"\r\n")) {
        at + 2
    } else if file.get(at).is_some_and(|&b| b == b'\r' || b == b'\n') {
        at + 1
    } else {
        at
    }
}

/// Skips white space and comments.
fn skip_space(file: &[u8], mut at: usize, bound: usize) -> usize {
    while at < bound {
        match file.get(at) {
            Some(&b) if is_space(b) => at += 1,
            Some(&b'%') => {
                while at < bound && !file.get(at).is_some_and(|&b| b == b'\r' || b == b'\n') {
                    at += 1;
                }
            }
            _ => break,
        }
    }
    at
}

/// End of a run of regular bytes.
fn token_end(file: &[u8], mut at: usize, bound: usize) -> usize {
    while at < bound && file.get(at).is_some_and(|&b| is_regular(b)) {
        at += 1;
    }
    at
}

/// A name as lopdf reads it (`#xx` escapes decoded), kept in a small buffer: longer names
/// match nothing. Returns the decoded name and the offset after it; `at` is the `/`.
fn read_name(file: &[u8], at: usize, bound: usize) -> (Name, usize) {
    let mut name = Name::default();
    let mut at = at + 1;
    while at < bound {
        match file.get(at) {
            Some(&b'#') => match (hex(file.get(at + 1)), hex(file.get(at + 2))) {
                (Some(hi), Some(lo)) if at + 2 < bound => {
                    name.push(hi * 16 + lo);
                    at += 3;
                }
                _ => break,
            },
            Some(&b) if is_regular(b) => {
                name.push(b);
                at += 1;
            }
            _ => break,
        }
    }
    (name, at)
}

fn hex(b: Option<&u8>) -> Option<u8> {
    let b = *b?;
    char::from(b)
        .to_digit(16)
        .and_then(|d| u8::try_from(d).ok())
}

#[derive(Default)]
struct Name {
    buf: [u8; 16],
    len: usize,
}

impl Name {
    fn push(&mut self, b: u8) {
        if let Some(slot) = self.buf.get_mut(self.len) {
            *slot = b;
        }
        self.len = self.len.saturating_add(1);
    }

    fn is(&self, want: &[u8]) -> bool {
        self.buf.get(..self.len) == Some(want)
    }
}

/// Reads one dictionary's top level from just after `<<`; `None` when it is malformed or not
/// closed before `bound`.
fn read_dict(file: &[u8], start: usize, bound: usize) -> Option<Dict> {
    let mut dict = Dict {
        end: start,
        filter: Chain::Plain,
        predictor: 0,
        n: None,
        size: None,
        encrypt: false,
    };
    let mut filter_seen = false;
    let mut params_seen = false;
    let mut at = start;
    loop {
        at = skip_space(file, at, bound);
        let rest = file.get(at..bound)?;
        if rest.starts_with(b">>") {
            dict.end = at + 2;
            return Some(dict);
        }
        if rest.first() != Some(&b'/') {
            return None;
        }
        let (key, after) = read_name(file, at, bound);
        at = skip_space(file, after, bound);
        if key.is(b"Filter") {
            if filter_seen {
                return None;
            }
            filter_seen = true;
            let (chain, end) = read_filter(file, at, bound)?;
            dict.filter = chain;
            at = end;
        } else if key.is(b"DecodeParms") {
            if params_seen {
                return None;
            }
            params_seen = true;
            if file.get(at..bound)?.starts_with(b"<<") {
                let (predictor, end) = read_params(file, at + 2, bound)?;
                dict.predictor = predictor;
                at = end;
            } else {
                at = skip_value(file, at, bound)?;
            }
        } else if key.is(b"N") || key.is(b"Size") {
            let (value, end) = read_int(file, at, bound);
            if key.is(b"N") {
                dict.n = value;
            } else {
                dict.size = value;
            }
            at = match value {
                Some(_) => end,
                None => skip_value(file, at, bound)?,
            };
        } else {
            dict.encrypt |= key.is(b"Encrypt");
            at = skip_value(file, at, bound)?;
        }
    }
}

/// A direct non-negative integer (saturating), and the offset after it. A reference or any
/// other value is `None`.
fn read_int(file: &[u8], at: usize, bound: usize) -> (Option<usize>, usize) {
    let end = token_end(file, at, bound);
    let token = file.get(at..end).unwrap_or_default();
    let digits = token.strip_prefix(b"+").unwrap_or(token);
    if digits.is_empty()
        || !digits.iter().all(u8::is_ascii_digit)
        || reference_end(file, end, bound).is_some()
    {
        return (None, end);
    }
    let value = digits.iter().fold(0usize, |v, &d| {
        v.saturating_mul(10).saturating_add(usize::from(d - b'0'))
    });
    (Some(value), end)
}

/// One `/DecodeParms` key as lopdf's `as_i64` sees it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Param {
    Absent,
    Int(i64),
    /// Not a direct integer (a reference, a real, any other value) or given twice.
    Other,
}

/// Reads a `/DecodeParms` dictionary's top level from just after `<<`: the bytes of the two
/// predictor rows lopdf allocates, and the offset after `>>`. `None` when it is malformed.
fn read_params(file: &[u8], start: usize, bound: usize) -> Option<(usize, usize)> {
    // Predictor, Columns, Colors, BitsPerComponent.
    let mut params = [Param::Absent; 4];
    let mut at = start;
    loop {
        at = skip_space(file, at, bound);
        let rest = file.get(at..bound)?;
        if rest.starts_with(b">>") {
            let [predictor, columns, colors, bits] = params;
            return Some((predictor_bytes(predictor, columns, colors, bits), at + 2));
        }
        if rest.first() != Some(&b'/') {
            return None;
        }
        let (key, after) = read_name(file, at, bound);
        at = skip_space(file, after, bound);
        let slot = [
            b"Predictor".as_slice(),
            b"Columns",
            b"Colors",
            b"BitsPerComponent",
        ]
        .iter()
        .position(|name| key.is(name))
        .and_then(|k| params.get_mut(k));
        let Some(slot) = slot else {
            at = skip_value(file, at, bound)?;
            continue;
        };
        let (value, end) = read_signed(file, at, bound);
        *slot = match (*slot, value) {
            (Param::Absent, Some(v)) => Param::Int(v),
            _ => Param::Other,
        };
        at = match value {
            Some(_) => end,
            None => skip_value(file, at, bound)?,
        };
    }
}

/// lopdf's `decompress_predictor`: two rows of `bytes_per_pixel * columns` for a PNG predictor
/// (10..=15), else 0. Saturating, and `usize::MAX` when a key it needs is `Other`.
fn predictor_bytes(predictor: Param, columns: Param, colors: Param, bits: Param) -> usize {
    match predictor {
        Param::Int(p) if (10..=15).contains(&p) => {}
        Param::Absent | Param::Int(_) => return 0,
        Param::Other => return usize::MAX,
    }
    let value = |param: Param, default: i64, min: i64| {
        match param {
            Param::Absent => Some(default.max(min)),
            Param::Int(v) => Some(v.max(min)),
            Param::Other => None,
        }
        .map(|v| usize::try_from(v).unwrap_or(usize::MAX))
    };
    let (Some(columns), Some(colors), Some(bits)) =
        (value(columns, 1, 1), value(colors, 1, 1), value(bits, 8, 8))
    else {
        return usize::MAX;
    };
    let bytes_per_pixel = colors.saturating_mul(bits) / 8;
    bytes_per_pixel.saturating_mul(columns).saturating_mul(2)
}

/// A direct integer with an optional sign (saturating), and the offset after it. A reference
/// or any other value is `None`.
fn read_signed(file: &[u8], at: usize, bound: usize) -> (Option<i64>, usize) {
    let end = token_end(file, at, bound);
    let token = file.get(at..end).unwrap_or_default();
    let (negative, digits) = match token.split_first() {
        Some((b'-', rest)) => (true, rest),
        Some((b'+', rest)) => (false, rest),
        _ => (false, token),
    };
    if digits.is_empty()
        || !digits.iter().all(u8::is_ascii_digit)
        || reference_end(file, end, bound).is_some()
    {
        return (None, end);
    }
    let value = digits.iter().fold(0i64, |v, &d| {
        v.saturating_mul(10).saturating_add(i64::from(d - b'0'))
    });
    (Some(if negative { -value } else { value }), end)
}

/// After an integer ending at `at`: the end of ` <gen> R` when the integer starts a reference.
fn reference_end(file: &[u8], at: usize, bound: usize) -> Option<usize> {
    let gen_start = skip_space(file, at, bound);
    let gen_end = token_end(file, gen_start, bound);
    let generation = file.get(gen_start..gen_end)?;
    if gen_start == at || generation.is_empty() || !generation.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let r = skip_space(file, gen_end, bound);
    (r > gen_end && token_end(file, r, bound) == r + 1 && file.get(r) == Some(&b'R'))
        .then_some(r + 1)
}

/// Classifies a `/Filter` value and returns the offset after it.
fn read_filter(file: &[u8], at: usize, bound: usize) -> Option<(Chain, usize)> {
    match file.get(at) {
        Some(&b'/') => {
            let (name, end) = read_name(file, at, bound);
            Some((chain_of(&[filter_kind(&name)]), end))
        }
        Some(&b'[') => {
            let mut kinds = Kinds::default();
            let mut at = at + 1;
            loop {
                at = skip_space(file, at, bound);
                match file.get(at..bound)?.first().copied()? {
                    b']' => return Some((kinds.chain(), at + 1)),
                    b'/' => {
                        let (name, end) = read_name(file, at, bound);
                        kinds.add(filter_kind(&name));
                        at = end;
                    }
                    _ => {
                        kinds.add(Filter::Other);
                        at = skip_value(file, at, bound)?;
                    }
                }
            }
        }
        _ => Some((Chain::Unmeasurable, skip_value(file, at, bound)?)),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    Flate,
    Image,
    Other,
}

/// Image-only filters, which `pdf-extract` never decodes to read text.
const IMAGE_FILTERS: [&[u8]; 4] = [
    b"DCTDecode",
    b"JPXDecode",
    b"CCITTFaxDecode",
    b"JBIG2Decode",
];

fn filter_kind(name: &Name) -> Filter {
    if name.is(b"FlateDecode") || name.is(b"Fl") {
        Filter::Flate
    } else if IMAGE_FILTERS.iter().any(|image| name.is(image)) {
        Filter::Image
    } else {
        Filter::Other
    }
}

/// Counts of each filter kind in a `/Filter` array.
#[derive(Default)]
struct Kinds {
    flate: usize,
    image: usize,
    other: usize,
}

impl Kinds {
    fn add(&mut self, kind: Filter) {
        let slot = match kind {
            Filter::Flate => &mut self.flate,
            Filter::Image => &mut self.image,
            Filter::Other => &mut self.other,
        };
        *slot = slot.saturating_add(1);
    }

    fn chain(&self) -> Chain {
        match (self.flate, self.image, self.other) {
            (0, 0, 0) => Chain::Plain,
            (0, 1, 0) => Chain::Image,
            (n, 0, 0) if n <= MAX_FLATE_CHAIN => Chain::Flate(n),
            _ => Chain::Unmeasurable,
        }
    }
}

fn chain_of(kinds: &[Filter]) -> Chain {
    let mut all = Kinds::default();
    for &kind in kinds {
        all.add(kind);
    }
    all.chain()
}

/// Skips one value (nested arrays and dictionaries iteratively, so depth cannot overflow the
/// stack); an integer that starts a reference takes the reference with it. `None` when it is
/// malformed or not closed before `bound`.
fn skip_value(file: &[u8], mut at: usize, bound: usize) -> Option<usize> {
    let mut depth = 0usize;
    loop {
        at = skip_space(file, at, bound);
        let rest = file.get(at..bound)?;
        let first = *rest.first()?;
        at = match first {
            b'(' => skip_string(file, at, bound)?,
            b'<' if rest.starts_with(b"<<") => {
                depth += 1;
                at + 2
            }
            b'<' => at + 1 + file.get(at + 1..bound)?.iter().position(|&b| b == b'>')? + 1,
            b'[' => {
                depth += 1;
                at + 1
            }
            b'>' if depth > 0 && rest.starts_with(b">>") => {
                depth -= 1;
                at + 2
            }
            b']' if depth > 0 => {
                depth -= 1;
                at + 1
            }
            b'/' => read_name(file, at, bound).1,
            b if is_regular(b) => {
                let end = token_end(file, at, bound);
                match depth {
                    0 => reference_end(file, end, bound).unwrap_or(end),
                    _ => end,
                }
            }
            _ => return None,
        };
        if depth == 0 {
            return Some(at);
        }
    }
}

/// Skips a literal string with nested parentheses and backslash escapes; `at` is the `(`.
fn skip_string(file: &[u8], mut at: usize, bound: usize) -> Option<usize> {
    let mut depth = 0usize;
    while at < bound {
        match *file.get(at)? {
            b'\\' => at += 1,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    use super::*;

    fn filter(dict: &str) -> Option<Chain> {
        read_dict(dict.as_bytes(), 2, dict.len()).map(|d| d.filter)
    }

    #[test]
    fn pdf_filter_names() {
        assert_eq!(filter("<< /Length 5 >>"), Some(Chain::Plain));
        assert_eq!(filter("<< /Filter [] >>"), Some(Chain::Plain));
        assert_eq!(filter("<< /Filter /FlateDecode >>"), Some(Chain::Flate(1)));
        assert_eq!(filter("<</Filter/Fl>>"), Some(Chain::Flate(1)));
        assert_eq!(
            filter("<< /Filter /Fl#61teDecode >>"),
            Some(Chain::Flate(1))
        );
        assert_eq!(
            filter("<< /Filter [/FlateDecode /Fl] /DecodeParms [null null] >>"),
            Some(Chain::Flate(2))
        );
        let eight = format!("<< /Filter [{}] >>", "/Fl ".repeat(MAX_FLATE_CHAIN));
        assert_eq!(filter(&eight), Some(Chain::Flate(MAX_FLATE_CHAIN)));
        let nine = format!("<< /Filter [{}] >>", "/Fl ".repeat(MAX_FLATE_CHAIN + 1));
        assert_eq!(filter(&nine), Some(Chain::Unmeasurable));
        for image in ["DCTDecode", "JPXDecode", "CCITTFaxDecode", "JBIG2Decode"] {
            assert_eq!(
                filter(&format!("<< /Filter /{image} >>")),
                Some(Chain::Image)
            );
            assert_eq!(
                filter(&format!("<< /Filter [/{image}] >>")),
                Some(Chain::Image)
            );
            assert_eq!(
                filter(&format!("<< /Filter [/FlateDecode /{image}] >>")),
                Some(Chain::Unmeasurable)
            );
        }
        for bad in [
            "<< /Filter /LZWDecode >>",
            "<< /Filter /ASCII85Decode >>",
            "<< /Filter /ASCIIHexDecode >>",
            "<< /Filter /RunLengthDecode >>",
            "<< /Filter /Crypt >>",
            "<< /Filter /DCT >>",
            "<< /Filter /FlateDecodeX >>",
            "<< /Filter [/ASCII85Decode /FlateDecode] >>",
            "<< /Filter [/DCTDecode /DCTDecode] >>",
            "<< /Filter 7 0 R >>",
            "<< /Filter [7 0 R] >>",
            "<< /Filter null >>",
        ] {
            assert_eq!(filter(bad), Some(Chain::Unmeasurable), "{bad}");
        }
        // Only the top level counts.
        assert_eq!(
            filter("<< /DecodeParms << /Filter /LZWDecode >> /Filter /FlateDecode >>"),
            Some(Chain::Flate(1))
        );
        assert_eq!(filter("<< /Filter /Fl /Filter /Fl >>"), None);
        assert_eq!(filter("<< /Filter /Fl"), None);
        assert_eq!(
            filter("<< /Title (a >> b) /Filter /Fl >>"),
            Some(Chain::Flate(1))
        );
    }

    #[test]
    fn pdf_dict_keys() {
        let dict = |text: &str| read_dict(text.as_bytes(), 2, text.len());
        let d = dict("<< /Type /ObjStm /N 12 /First 40 /Size [2 2] >>");
        assert_eq!(d.as_ref().map(|d| (d.n, d.size)), Some((Some(12), None)));
        let d = dict("<< /Size 20001 /Root 1 0 R /Encrypt 6 0 R >>");
        assert_eq!(d.map(|d| (d.size, d.encrypt)), Some((Some(20_001), true)));
        let d = dict("<< /N 5 0 R /Size 99999999999999999999999 >>");
        assert_eq!(d.map(|d| (d.n, d.size)), Some((None, Some(usize::MAX))));
    }

    fn predictor(params: &str) -> Option<usize> {
        let dict = format!("<< /Filter /Fl /DecodeParms {params} >>");
        read_dict(dict.as_bytes(), 2, dict.len()).map(|d| d.predictor)
    }

    #[test]
    fn pdf_predictor_params() {
        // lopdf's defaults and floors: Columns and Colors 1, BitsPerComponent at least 8.
        assert_eq!(predictor("<< /Predictor 12 >>"), Some(2));
        assert_eq!(predictor("<< /Predictor 12 /Columns 5 >>"), Some(10));
        assert_eq!(
            predictor("<</Predictor 15/Columns 2/Colors 3/BitsPerComponent 16>>"),
            Some(24)
        );
        assert_eq!(
            predictor("<< /Predictor 10 /Columns 4 /BitsPerComponent 1 >>"),
            Some(8)
        );
        assert_eq!(
            predictor("<< /Predictor 12 /Columns -5 /Colors 0 >>"),
            Some(2)
        );
        assert_eq!(predictor("<< /Pr#65dictor 12 /Columns 5 >>"), Some(10));
        // No PNG predictor, or params lopdf does not read as a dictionary: no rows.
        for none in [
            "<< /Columns 99999999 >>",
            "<< /Predictor 2 /Columns 99999999 >>",
            "<< /Predictor 16 /Columns 99999999 >>",
            "<< /Predictor -12 /Columns 99999999 >>",
            "<< /Predictor 1 /Columns 1.5 >>",
            "[<< /Predictor 12 /Columns 99999999 >>]",
            "7 0 R",
            "null",
            "<< /Predictor 9 /Inner << /Predictor 12 /Columns 99999999 >> >>",
        ] {
            assert_eq!(predictor(none), Some(0), "{none}");
        }
        // Unmeasurable or oversized keys saturate past any cap.
        for huge in [
            "<< /Predictor 7 0 R /Columns 5 >>",
            "<< /Predictor 12.0 >>",
            "<< /Predictor 12 /Columns 5.0 >>",
            "<< /Predictor 12 /Columns 1 /Columns 1 >>",
            "<< /Predictor 12 /Colors 3 0 R >>",
            "<< /Predictor 12 /BitsPerComponent /Eight >>",
        ] {
            assert_eq!(predictor(huge), Some(usize::MAX), "{huge}");
        }
        for wide in [
            "<< /Predictor 12 /Columns 99999999999999999999999 >>",
            "<< /Predictor 12 /Columns 9223372036854775807 /Colors 9223372036854775807 >>",
        ] {
            assert!(
                predictor(wide).is_some_and(|bytes| bytes > MAX_PREDICTOR_BYTES),
                "{wide}"
            );
        }
        let twice = "<< /Filter /Fl /DecodeParms << >> /DecodeParms << >> >>";
        assert_eq!(
            read_dict(twice.as_bytes(), 2, twice.len()).map(|d| d.predictor),
            None
        );
        assert_eq!(predictor("<< /Predictor 12 /Columns 5"), None);
    }

    #[test]
    fn pdf_predictor_cap_boundary() {
        let file = |filter: &str, columns: usize| {
            let data = zlib(b"");
            let mut out = format!(
                "%PDF-1.4\n1 0 obj\n<< /Filter {filter} /DecodeParms << /Predictor 12 /Columns {columns} >> /Length {} >>\nstream\n",
                data.len()
            )
            .into_bytes();
            out.extend_from_slice(&data);
            out.extend_from_slice(b"\nendstream\nendobj\n");
            out
        };
        // Two rows of one byte per column.
        let at_cap = MAX_PREDICTOR_BYTES / 2;
        assert_eq!(prescan(&file("/FlateDecode", at_cap)), Ok(()));
        assert_eq!(
            prescan(&file("/FlateDecode", at_cap + 1)),
            Err(IngestErr::Corrupt)
        );
        assert_eq!(
            prescan(&file("[/Fl /Fl]", at_cap + 1)),
            Err(IngestErr::Corrupt)
        );
        // pdf-extract never decodes an image stream, so its params are not read.
        assert_eq!(prescan(&file("/DCTDecode", at_cap + 1)), Ok(()));
    }

    fn zlib(data: &[u8]) -> Vec<u8> {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
        let _ = enc.write_all(data);
        enc.finish().unwrap_or_default()
    }

    fn scan_with(total: usize) -> Scan<'static> {
        Scan {
            file: b"",
            objects: 0,
            inflated: Cell::new(total),
            parsed_until: 0,
            unowned: None,
            trailer: None,
        }
    }

    #[test]
    fn pdf_inflated_cap_boundary() {
        let ten = zlib(b"0123456789");
        let at_cap = scan_with(MAX_INFLATED_BYTES - 10);
        assert_eq!(at_cap.inflate(&ten, 1), Ok(()));
        assert_eq!(at_cap.inflated.get(), MAX_INFLATED_BYTES);
        let over = scan_with(MAX_INFLATED_BYTES - 9);
        assert_eq!(over.inflate(&ten, 1), Err(IngestErr::Corrupt));
        // A two-stage chain counts both stages' output.
        let twice = zlib(&ten);
        let chain = scan_with(MAX_INFLATED_BYTES - ten.len() - 10);
        assert_eq!(chain.inflate(&twice, 2), Ok(()));
        let chain_over = scan_with(MAX_INFLATED_BYTES - ten.len() - 9);
        assert_eq!(chain_over.inflate(&twice, 2), Err(IngestErr::Corrupt));
        // A broken zlib header falls back to raw deflate after it, as lopdf does.
        let mut bad_header = ten.clone();
        if let Some(first) = bad_header.first_mut() {
            *first = 0;
        }
        let fallback = scan_with(0);
        assert_eq!(fallback.inflate(&bad_header, 1), Ok(()));
        assert!(fallback.inflated.get() >= 10);
    }

    fn objects(count: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        for i in 0..count {
            out.extend_from_slice(format!("{} 0 obj\nnull\nendobj\n", i + 1).as_bytes());
        }
        out
    }

    #[test]
    fn pdf_object_cap_boundary() {
        assert_eq!(prescan(&objects(MAX_PDF_OBJECTS)), Ok(()));
        assert_eq!(
            prescan(&objects(MAX_PDF_OBJECTS + 1)),
            Err(IngestErr::Corrupt)
        );
        // An object stream's /N counts as well as its own header.
        let objstm = |n: usize| {
            let data = zlib(b"");
            let mut out = format!("1 0 obj\n<< /Type /ObjStm /N {n} /First 0 /Filter /FlateDecode /Length {} >>\nstream\n", data.len()).into_bytes();
            out.extend_from_slice(&data);
            out.extend_from_slice(b"\nendstream\nendobj\n");
            out
        };
        assert_eq!(prescan(&objstm(MAX_PDF_OBJECTS - 1)), Ok(()));
        assert_eq!(prescan(&objstm(MAX_PDF_OBJECTS)), Err(IngestErr::Corrupt));
    }

    #[test]
    fn pdf_trailer_rules() {
        let trailer = |dict: &str| format!("%PDF-1.4\ntrailer\n{dict}\n%%EOF\n").into_bytes();
        assert_eq!(prescan(&trailer("<< /Size 20000 >>")), Ok(()));
        assert_eq!(
            prescan(&trailer("<< /Size 20001 >>")),
            Err(IngestErr::Corrupt)
        );
        assert_eq!(
            prescan(&trailer("<< /Size 3 /Encrypt 2 0 R >>")),
            Err(IngestErr::Corrupt)
        );
        assert_eq!(
            prescan(&trailer("<< /Size 3 /Encr#79pt 2 0 R >>")),
            Err(IngestErr::Corrupt)
        );
    }

    #[test]
    fn pdf_unowned_stream_is_corrupt() {
        // A stream keyword the scan cannot tie to a dictionary.
        assert_eq!(
            prescan(b"%PDF-1.4\n<< /Filter /LZWDecode >>\nstream\nxx\nendstream\n"),
            Err(IngestErr::Corrupt)
        );
        assert_eq!(
            prescan(b"%PDF-1.4\n1 0 obj\n<< /Length 2 >>\nstream\nxx\nendstream\nendobj\n"),
            Ok(())
        );
    }
}
