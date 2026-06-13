//! PNG: walks every chunk, decodes header, text chunks, timestamps, gamma.

use crate::extractor::{ExtractError, Extractor, Probe, Source};
use crate::value::{Namespace, Value};

pub struct PngExtractor;

const PNG_SIG: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];

impl Extractor for PngExtractor {
    fn name(&self) -> &'static str {
        "png"
    }

    fn supports(&self, probe: &Probe) -> bool {
        probe.head.starts_with(&PNG_SIG)
    }

    fn extract(&self, src: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
        let mut data = Vec::new();
        src.read_to_end(&mut data)?;

        let mut ns = Namespace::new("png");
        let mut chunks: Vec<Value> = Vec::new();
        let mut texts = Value::map();
        let mut i = 8usize;

        while i + 8 <= data.len() {
            let len = u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
            let ctype: String = data[i + 4..i + 8].iter().map(|&b| b as char).collect();
            let body = data.get(i + 8..i + 8 + len).unwrap_or(&[]);

            let mut ch = Value::map();
            ch.insert("type".into(), ctype.clone().into());
            ch.insert("offset".into(), (i as u64).into());
            ch.insert("length".into(), (len as u64).into());
            chunks.push(Value::Map(ch));

            match ctype.as_str() {
                "IHDR" if body.len() >= 13 => {
                    ns.set(
                        "width",
                        u32::from_be_bytes([body[0], body[1], body[2], body[3]]),
                    );
                    ns.set(
                        "height",
                        u32::from_be_bytes([body[4], body[5], body[6], body[7]]),
                    );
                    ns.set("bit_depth", body[8] as u64);
                    ns.set(
                        "color_type",
                        match body[9] {
                            0 => "grayscale",
                            2 => "RGB",
                            3 => "palette",
                            4 => "grayscale+alpha",
                            6 => "RGBA",
                            _ => "unknown",
                        },
                    );
                    ns.set("interlaced", body[12] == 1);
                }
                "tEXt" => {
                    if let Some(pos) = body.iter().position(|&b| b == 0) {
                        let k = String::from_utf8_lossy(&body[..pos]).into_owned();
                        let v = String::from_utf8_lossy(&body[pos + 1..]).into_owned();
                        texts.insert(k, v.into());
                    }
                }
                "tIME" if body.len() >= 7 => {
                    ns.set(
                        "last_modified",
                        format!(
                            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
                            u16::from_be_bytes([body[0], body[1]]),
                            body[2],
                            body[3],
                            body[4],
                            body[5],
                            body[6]
                        ),
                    );
                }
                "gAMA" if body.len() >= 4 => {
                    let g = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
                    ns.set("gamma", g as f64 / 100_000.0);
                }
                "pHYs" if body.len() >= 9 => {
                    let x = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
                    if body[8] == 1 {
                        ns.set("dpi", (x as f64 * 0.0254).round());
                    }
                }
                "IEND" => break,
                _ => {}
            }
            // Checked advance to stay safe on hostile length fields.
            match i.checked_add(12 + len) {
                Some(next) if next > i => i = next, // len + type + crc
                _ => break,
            }
        }
        if !texts.is_empty() {
            ns.set("text", texts);
        }
        ns.set("chunks", chunks);
        Ok(ns)
    }
}

#[cfg(test)]
mod png_tests {
    use super::*;
    use crate::extractor::testutil::{run, supports};
    use crate::value::Value;

    const SIG: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];

    fn chunk(out: &mut Vec<u8>, ctype: &[u8; 4], body: &[u8]) {
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(ctype);
        out.extend_from_slice(body);
        let mut h = crc32fast::Hasher::new();
        h.update(ctype);
        h.update(body);
        out.extend_from_slice(&h.finalize().to_be_bytes());
    }

    fn ihdr(width: u32, height: u32, depth: u8, color: u8, interlace: u8) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&width.to_be_bytes());
        b.extend_from_slice(&height.to_be_bytes());
        b.extend_from_slice(&[depth, color, 0, 0, interlace]);
        b
    }

    fn png_with(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut d = SIG.to_vec();
        for (t, body) in chunks {
            chunk(&mut d, t, body);
        }
        chunk(&mut d, b"IEND", &[]);
        d
    }

    #[test]
    fn supports_png_signature() {
        assert!(supports(&PngExtractor, &SIG));
        assert!(!supports(&PngExtractor, b"GIF89a"));
    }

    #[test]
    fn reads_ihdr_rgba() {
        let data = png_with(&[(b"IHDR", ihdr(640, 480, 8, 6, 0))]);
        let ns = run(&PngExtractor, &data).unwrap();
        assert_eq!(ns.fields["width"], Value::UInt(640));
        assert_eq!(ns.fields["height"], Value::UInt(480));
        assert_eq!(ns.fields["bit_depth"], Value::UInt(8));
        assert_eq!(ns.fields["color_type"], "RGBA".into());
        assert_eq!(ns.fields["interlaced"], Value::Bool(false));
    }

    #[test]
    fn color_type_names() {
        for (code, name) in [(0u8, "grayscale"), (2, "RGB"), (3, "palette"), (6, "RGBA")] {
            let data = png_with(&[(b"IHDR", ihdr(1, 1, 8, code, 0))]);
            let ns = run(&PngExtractor, &data).unwrap();
            assert_eq!(ns.fields["color_type"], name.into(), "color code {code}");
        }
    }

    #[test]
    fn reads_text_chunks() {
        let mut text = b"Author".to_vec();
        text.push(0);
        text.extend_from_slice(b"Ada");
        let data = png_with(&[(b"IHDR", ihdr(1, 1, 8, 0, 0)), (b"tEXt", text)]);
        let ns = run(&PngExtractor, &data).unwrap();
        if let Value::Map(t) = &ns.fields["text"] {
            assert_eq!(t["Author"], "Ada".into());
        } else {
            panic!("expected text map");
        }
    }

    #[test]
    fn reads_interlaced_flag() {
        let data = png_with(&[(b"IHDR", ihdr(8, 8, 8, 2, 1))]);
        let ns = run(&PngExtractor, &data).unwrap();
        assert_eq!(ns.fields["interlaced"], Value::Bool(true));
    }

    #[test]
    fn reads_dpi_from_phys() {
        // pHYs: x ppu (4), y ppu (4), unit (1==meters). 2835 ppu ~= 72 dpi.
        let mut body = 2835u32.to_be_bytes().to_vec();
        body.extend_from_slice(&2835u32.to_be_bytes());
        body.push(1);
        let data = png_with(&[(b"IHDR", ihdr(1, 1, 8, 0, 0)), (b"pHYs", body)]);
        let ns = run(&PngExtractor, &data).unwrap();
        assert_eq!(ns.fields["dpi"], Value::Float(72.0));
    }

    #[test]
    fn counts_chunks() {
        let data = png_with(&[(b"IHDR", ihdr(1, 1, 8, 0, 0))]);
        let ns = run(&PngExtractor, &data).unwrap();
        if let Value::List(chunks) = &ns.fields["chunks"] {
            // IHDR + IEND
            assert_eq!(chunks.len(), 2);
        } else {
            panic!("expected chunks list");
        }
    }

    #[test]
    fn signature_only_does_not_panic() {
        let ns = run(&PngExtractor, &SIG).unwrap();
        assert!(!ns.fields.contains_key("width"));
    }

    #[test]
    fn truncated_chunk_length_does_not_panic() {
        let mut data = SIG.to_vec();
        data.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]); // huge length
        data.extend_from_slice(b"IDAT");
        let _ = run(&PngExtractor, &data);
    }
}
