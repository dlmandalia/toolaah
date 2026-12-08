//! CR-102 S-04: decompression-bomb caps on M28 xlsx and pdf ingest (04-lld/01-budgets-pure M28).
//! Every fixture is built in code and is under 10 MiB. Each bomb must be `Corrupt` with the
//! dhat peak heap of the call below `MAX_INFLATED_BYTES`, so the inflated content was never held.
//! Its own binary because the dhat global allocator applies to the whole test binary; tests take
//! one lock so dhat only sees one call at a time. Every test name contains `xlsx` or `pdf`.

mod pdf;
mod xlsx;

#[allow(dead_code)]
#[path = "../xlsx/book.rs"]
mod book;

use std::io::Write;
use std::sync::{Mutex, PoisonError};

use flate2::Compression;
use flate2::write::{DeflateEncoder, ZlibEncoder};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// The inflated cap of both readers: 24 MiB, inclusive.
pub const MAX_INFLATED_BYTES: usize = 24 * 1024 * 1024;
/// The M28 input cap: 10 MiB.
pub const MAX_BYTES: usize = 10 * 1024 * 1024;

static LOCK: Mutex<()> = Mutex::new(());

/// Runs `f` under its own dhat profiler and returns its result and the peak heap in bytes.
pub fn measure<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let _one_at_a_time = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let profiler = dhat::Profiler::builder().testing().build();
    let out = f();
    let peak = dhat::HeapStats::get().max_bytes;
    drop(profiler);
    (out, peak)
}

/// Asserts the fixture is under the input cap and the call peaked below the inflated cap.
pub fn assert_bounded(name: &str, file: &[u8], peak: usize) {
    assert!(
        file.len() < MAX_BYTES,
        "{name}: fixture is {} bytes",
        file.len()
    );
    assert!(
        peak < MAX_INFLATED_BYTES,
        "{name}: peak heap {peak} bytes is not below {MAX_INFLATED_BYTES}"
    );
}

/// Bytes `head`, then `pad` copies of `fill`, then `tail`, fed to `out` in 64 KiB chunks so
/// the inflated form is never held in memory.
pub fn feed(out: &mut impl Write, head: &[u8], pad: usize, fill: u8, tail: &[u8]) {
    let chunk = [fill; 64 * 1024];
    out.write_all(head).unwrap();
    let mut left = pad;
    while left > 0 {
        let n = left.min(chunk.len());
        out.write_all(&chunk[..n]).unwrap();
        left -= n;
    }
    out.write_all(tail).unwrap();
}

/// Raw deflate of `head + fill * pad + tail`.
pub fn deflate(head: &[u8], pad: usize, fill: u8, tail: &[u8]) -> Vec<u8> {
    let mut enc = DeflateEncoder::new(Vec::new(), Compression::best());
    feed(&mut enc, head, pad, fill, tail);
    enc.finish().unwrap()
}

/// zlib (PDF `FlateDecode`) of `head + fill * pad + tail`.
pub fn zlib(head: &[u8], pad: usize, fill: u8, tail: &[u8]) -> Vec<u8> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
    feed(&mut enc, head, pad, fill, tail);
    enc.finish().unwrap()
}

/// zlib of bytes already in memory.
pub fn zlib_bytes(data: &[u8]) -> Vec<u8> {
    zlib(data, 0, 0, b"")
}

/// CRC-32 of `head + fill * pad + tail`, streamed.
pub fn crc(head: &[u8], pad: usize, fill: u8, tail: &[u8]) -> u32 {
    struct Sum(flate2::Crc);
    impl Write for Sum {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.update(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut sum = Sum(flate2::Crc::new());
    feed(&mut sum, head, pad, fill, tail);
    sum.0.sum()
}
