//! Node.js bindings for metabeam.
//!
//! Exposes `parse` and `parseBytes`, each returning the metadata report as a
//! plain JavaScript object. The report is converted through serde_json so the
//! JS view matches the core value model exactly.

use napi::bindgen_prelude::*;
use napi_derive::napi;
use std::io::Cursor;

/// Convert a core `Report` into a JS value (an object tree).
fn report_to_js(report: &metabeam_core::Report) -> Result<serde_json::Value> {
    serde_json::to_value(report)
        .map_err(|e| Error::from_reason(format!("serialization failed: {e}")))
}

/// Parse a file by path and return its metadata as an object.
///
/// Throws if the file cannot be read.
#[napi]
pub fn parse(path: String) -> Result<serde_json::Value> {
    let report = metabeam_core::parse_path(std::path::Path::new(&path))
        .map_err(|e| Error::from_reason(format!("{path}: {e}")))?;
    report_to_js(&report)
}

/// Parse an in-memory buffer and return its metadata as an object.
///
/// Accepts a Node Buffer or Uint8Array.
#[napi]
pub fn parse_bytes(data: Buffer) -> Result<serde_json::Value> {
    let bytes: &[u8] = &data;
    let len = bytes.len() as u64;
    let mut cursor = Cursor::new(bytes);
    let report = metabeam_core::parse(&mut cursor, len);
    report_to_js(&report)
}
