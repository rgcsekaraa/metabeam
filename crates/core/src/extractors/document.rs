//! PDF: version from the header, object/page counts, and the Info dictionary
//! fields when they are stored as literal strings. This is a lightweight
//! structural read, not a full PDF parser.

use crate::extractor::{ExtractError, Extractor, Probe, Source};
use crate::value::{Namespace, Value};
use std::collections::BTreeMap;

pub struct PdfExtractor;

impl Extractor for PdfExtractor {
    fn name(&self) -> &'static str {
        "pdf"
    }

    fn supports(&self, probe: &Probe) -> bool {
        probe.head.starts_with(b"%PDF-")
    }

    fn extract(&self, src: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
        let mut data = Vec::new();
        src.read_to_end(&mut data)?;

        let mut ns = Namespace::new("pdf");
        if let Some(end) = data.iter().take(16).position(|&b| b == b'\r' || b == b'\n') {
            ns.set(
                "version",
                String::from_utf8_lossy(&data[5..end]).into_owned(),
            );
        }

        ns.set("object_count", count_occurrences(&data, b" obj") as u64);
        ns.set("page_count", count_pages(&data) as u64);
        ns.set("linearized", find(&data, b"/Linearized").is_some());
        ns.set("encrypted", find(&data, b"/Encrypt").is_some());

        let info = read_info_dictionary(&data);
        if !info.is_empty() {
            ns.set("info", Value::Map(info));
        }
        Ok(ns)
    }
}

fn read_info_dictionary(data: &[u8]) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    for (key, label) in [
        (&b"/Title"[..], "title"),
        (&b"/Author"[..], "author"),
        (&b"/Subject"[..], "subject"),
        (&b"/Creator"[..], "creator"),
        (&b"/Producer"[..], "producer"),
        (&b"/Keywords"[..], "keywords"),
        (&b"/CreationDate"[..], "creation_date"),
        (&b"/ModDate"[..], "modification_date"),
    ] {
        if let Some(value) = find_literal_string(data, key) {
            out.insert(label.to_string(), value.into());
        }
    }
    out
}

/// Finds `key (literal value)` and returns the text between the parentheses.
/// Only handles literal string syntax, not hex strings or stream-compressed
/// metadata, which keeps this dependency-free and predictable.
fn find_literal_string(data: &[u8], key: &[u8]) -> Option<String> {
    let pos = find(data, key)?;
    let after = &data[pos + key.len()..];
    let open = after.iter().position(|&b| b == b'(')?;
    // Bail if a different delimiter appears first (e.g. a hex string).
    if after[..open].iter().any(|&b| !b.is_ascii_whitespace()) {
        return None;
    }
    let mut depth = 1;
    let mut out = Vec::new();
    let mut chars = after[open + 1..].iter();
    while let Some(&c) = chars.next() {
        match c {
            b'\\' => {
                if let Some(&esc) = chars.next() {
                    out.push(esc);
                }
            }
            b'(' => {
                depth += 1;
                out.push(c);
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Counts page objects, matching `/Type/Page` but not `/Type/Pages` (the page
/// tree node). The byte after "Page" must not be 's' for a leaf page.
fn count_pages(data: &[u8]) -> usize {
    let mut count = 0;
    for variant in [&b"/Type/Page"[..], &b"/Type /Page"[..]] {
        let mut i = 0;
        while let Some(pos) = find(&data[i..], variant) {
            let after = i + pos + variant.len();
            if data.get(after) != Some(&b's') {
                count += 1;
            }
            i = after;
        }
    }
    count
}

fn count_occurrences(haystack: &[u8], needle: &[u8]) -> usize {
    if needle.is_empty() {
        return 0;
    }
    let mut count = 0;
    let mut i = 0;
    while let Some(pos) = find(&haystack[i..], needle) {
        count += 1;
        i += pos + needle.len();
    }
    count
}

// ---------------------------------------------------------------------------

/// gzip member header: original filename, modification time, OS, and flags.
pub struct GzipExtractor;

impl Extractor for GzipExtractor {
    fn name(&self) -> &'static str {
        "gzip"
    }

    fn supports(&self, probe: &Probe) -> bool {
        probe.head.starts_with(&[0x1F, 0x8B])
    }

    fn extract(&self, src: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
        let mut data = Vec::new();
        src.read_to_end(&mut data)?;
        if data.len() < 10 {
            return Err(ExtractError::malformed("gzip", "header too short"));
        }

        let mut ns = Namespace::new("gzip");
        ns.set(
            "compression_method",
            if data[2] == 8 { "deflate" } else { "unknown" },
        );
        let flags = data[3];
        let mtime = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        if mtime != 0 {
            ns.set("modification_time_unix", mtime as u64);
        }
        ns.set("os", gzip_os(data[9]));

        // FNAME flag (0x08) means a null-terminated original filename follows
        // the optional extra field.
        if flags & 0x08 != 0 {
            let mut i = 10;
            if flags & 0x04 != 0 && i + 2 <= data.len() {
                let xlen = u16::from_le_bytes([data[i], data[i + 1]]) as usize;
                i = i.saturating_add(2 + xlen);
            }
            if let Some(rest) = data.get(i..) {
                if let Some(nul) = rest.iter().position(|&b| b == 0) {
                    let name = String::from_utf8_lossy(&rest[..nul]).into_owned();
                    ns.set("original_filename", name);
                }
            }
        }
        Ok(ns)
    }
}

fn gzip_os(b: u8) -> &'static str {
    match b {
        0 => "FAT (Windows/DOS)",
        3 => "Unix",
        7 => "macOS",
        11 => "NTFS",
        255 => "unknown",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_string_handles_nested_parens() {
        let data = b"/Title (a (nested) value) more";
        assert_eq!(
            find_literal_string(data, b"/Title").as_deref(),
            Some("a (nested) value")
        );
    }

    #[test]
    fn literal_string_ignores_hex_strings() {
        let data = b"/Title <deadbeef>";
        assert_eq!(find_literal_string(data, b"/Title"), None);
    }

    #[test]
    fn count_pages_excludes_pages_node() {
        let data = b"/Type/Pages /Type/Page /Type/Page";
        assert_eq!(count_pages(data), 2);
    }
}
