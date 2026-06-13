//! Fuzz target for the full parse pipeline.
//!
//! Feeds arbitrary bytes through the default registry. The invariant under
//! test is simple and strict: no input may cause a panic, an abort, or a hang.
//! Any crash here is a real bug in an extractor's bounds handling.

#![no_main]

use libfuzzer_sys::fuzz_target;
use std::io::Cursor;

fuzz_target!(|data: &[u8]| {
    let len = data.len() as u64;
    let mut cursor = Cursor::new(data);
    // The result is intentionally ignored; we only care that this returns
    // rather than panicking or looping forever on malformed input.
    let _ = metabeam_core::parse(&mut cursor, len);
});
