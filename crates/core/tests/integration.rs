//! End-to-end: construct files in memory, run the full registry.

use metabeam_core::{parse, Value};
use std::io::Cursor;

/// Minimal valid PNG: signature + IHDR(2x3 RGBA) + IEND.
fn tiny_png() -> Vec<u8> {
    let mut d = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let ihdr = [0u8, 0, 0, 2, 0, 0, 0, 3, 8, 6, 0, 0, 0];
    push_chunk(&mut d, b"IHDR", &ihdr);
    push_chunk(&mut d, b"tEXt", b"Author\0tester");
    push_chunk(&mut d, b"IEND", &[]);
    d
}

fn push_chunk(out: &mut Vec<u8>, ctype: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(ctype);
    out.extend_from_slice(body);
    let mut h = crc32fast::Hasher::new();
    h.update(ctype);
    h.update(body);
    out.extend_from_slice(&h.finalize().to_be_bytes());
}

#[test]
fn png_pipeline_extracts_structure_and_text() {
    let bytes = tiny_png();
    let len = bytes.len() as u64;
    let report = parse(&mut Cursor::new(bytes), len);

    let file = &report.namespaces["file"];
    assert_eq!(file["mime_detected"], Value::Text("image/png".into()));
    assert!(matches!(file["sha256"], Value::Text(ref s) if s.len() == 64));

    let png = &report.namespaces["png"];
    assert_eq!(png["width"], Value::UInt(2));
    assert_eq!(png["height"], Value::UInt(3));
    assert_eq!(png["color_type"], Value::Text("RGBA".into()));
    if let Value::Map(text) = &png["text"] {
        assert_eq!(text["Author"], Value::Text("tester".into()));
    } else {
        panic!("expected text map");
    }
    assert!(
        report.errors.is_empty(),
        "errors: {:?}",
        report.errors[0].message
    );
}

#[test]
fn entropy_bounds() {
    // Constant bytes -> 0 bits/byte; need a real magic so just use raw data (only `file` runs).
    let report = parse(&mut Cursor::new(vec![0x42u8; 4096]), 4096);
    assert_eq!(
        report.namespaces["file"]["entropy_bits_per_byte"],
        Value::Float(0.0)
    );

    // Uniform 0..=255 -> exactly 8 bits/byte.
    let uniform: Vec<u8> = (0..4096u32).map(|i| (i % 256) as u8).collect();
    let report = parse(&mut Cursor::new(uniform), 4096);
    assert_eq!(
        report.namespaces["file"]["entropy_bits_per_byte"],
        Value::Float(8.0)
    );
}

#[test]
fn truncated_garbage_never_panics() {
    for bytes in [
        vec![],
        vec![0xFF, 0xD8],                         // bare JPEG SOI
        vec![0x89, b'P', b'N', b'G'],             // partial PNG sig
        b"PK\x03\x04".to_vec(),                   // zip header, no EOCD
        b"PK\x05\x06".to_vec(),                   // truncated EOCD
        b"GIF89a".to_vec(),                       // GIF header, no body
        b"BM".to_vec(),                           // BMP magic only
        b"RIFF\x00\x00\x00\x00WEBPVP8 ".to_vec(), // WebP, truncated frame
        b"ID3\x04\x00\x00".to_vec(),              // ID3 header, no frames
        b"\x00\x00\x00\x18ftypisom".to_vec(),     // MP4 ftyp, truncated
        b"%PDF-1.7".to_vec(),                     // PDF header only
        b"\x1f\x8b\x08\x08".to_vec(),             // gzip with FNAME flag, no name
        b"\x7fELF".to_vec(),                      // ELF magic only
    ] {
        let len = bytes.len() as u64;
        let _ = parse(&mut Cursor::new(bytes), len); // must not panic
    }
}

/// A lightweight stand-in for the cargo-fuzz target that runs on stable Rust in
/// CI. It hammers the parser with pseudo-random byte strings, including ones
/// that begin with each known magic signature, and asserts only that parsing
/// returns rather than panicking. The dedicated fuzz target in `fuzz/` explores
/// far more inputs; this guards the same invariant on every push.
#[test]
fn random_inputs_never_panic() {
    let magics: [&[u8]; 13] = [
        b"\xFF\xD8\xFF",
        b"\x89PNG\r\n\x1a\n",
        b"GIF89a",
        b"BM",
        b"RIFF\x00\x00\x00\x00WEBP",
        b"RIFF\x00\x00\x00\x00WAVE",
        b"ID3\x04\x00",
        b"\x00\x00\x00\x18ftypisom",
        b"\x7fELF",
        b"%PDF-1.7",
        b"\x1f\x8b\x08",
        b"PK\x03\x04",
        b"II*\x00",
    ];

    // A small xorshift PRNG keeps this deterministic without a dependency.
    let mut state: u64 = 0x9E3779B97F4A7C15;
    let mut rng = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };

    for round in 0..5000u32 {
        let len = (rng() % 512) as usize;
        let mut bytes = Vec::with_capacity(len + 16);

        // Half the time, prefix a real magic so deeper parser paths are hit.
        if round % 2 == 0 {
            let magic = magics[(rng() as usize) % magics.len()];
            bytes.extend_from_slice(magic);
        }
        for _ in 0..len {
            bytes.push((rng() & 0xFF) as u8);
        }

        let total = bytes.len() as u64;
        let mut cursor = std::io::Cursor::new(bytes);
        let _ = parse(&mut cursor, total); // must return, never panic
    }
}

/// A PNG and a JPEG share no extractors except `file`. This verifies that a
/// single input fans out to every applicable extractor at once.
#[test]
fn one_png_produces_file_and_png_namespaces() {
    let bytes = tiny_png();
    let len = bytes.len() as u64;
    let report = parse(&mut Cursor::new(bytes), len);

    assert!(report.namespaces.contains_key("file"));
    assert!(report.namespaces.contains_key("png"));
    // The file namespace always carries a hash and the detected MIME.
    let file = &report.namespaces["file"];
    assert_eq!(file["mime_detected"], Value::Text("image/png".into()));
    assert!(matches!(file.get("sha256"), Some(Value::Text(_))));
}

/// The whole report must serialize to JSON cleanly, since that is the output
/// every front end (CLI, Python, Node) relies on.
#[test]
fn report_serializes_to_json() {
    let bytes = tiny_png();
    let len = bytes.len() as u64;
    let report = parse(&mut Cursor::new(bytes), len);

    let json = serde_json::to_value(report).expect("report must serialize");
    assert_eq!(json["png"]["width"], 2);
    assert_eq!(json["png"]["color_type"], "RGBA");
    // The top level is an object keyed by namespace.
    assert!(json.is_object());
}

/// parse_path adds filesystem metadata (name, claimed extension) to the file
/// namespace on top of the byte-level fields.
#[test]
fn parse_path_adds_filesystem_metadata() {
    use std::io::Write;

    let dir = std::env::temp_dir();
    let path = dir.join("metabeam_integration_sample.png");
    let mut f = std::fs::File::create(&path).expect("create temp file");
    f.write_all(&tiny_png()).expect("write temp file");
    drop(f);

    let report = metabeam_core::parse_path(&path).expect("parse_path");
    let file = &report.namespaces["file"];
    assert_eq!(
        file["name"],
        Value::Text("metabeam_integration_sample.png".into())
    );
    assert_eq!(file["extension_claimed"], Value::Text("png".into()));
    // The detected type agrees with the claimed extension here.
    assert_eq!(file["mime_detected"], Value::Text("image/png".into()));

    let _ = std::fs::remove_file(&path);
}

/// When a file's extension lies about its type, the report exposes both the
/// claimed extension and the detected MIME so the mismatch is visible.
#[test]
fn extension_mismatch_is_detectable() {
    use std::io::Write;

    // PNG bytes saved with a .txt extension.
    let dir = std::env::temp_dir();
    let path = dir.join("metabeam_spoofed.txt");
    let mut f = std::fs::File::create(&path).expect("create temp file");
    f.write_all(&tiny_png()).expect("write temp file");
    drop(f);

    let report = metabeam_core::parse_path(&path).expect("parse_path");
    let file = &report.namespaces["file"];
    assert_eq!(file["extension_claimed"], Value::Text("txt".into()));
    assert_eq!(file["mime_detected"], Value::Text("image/png".into()));

    let _ = std::fs::remove_file(&path);
}
