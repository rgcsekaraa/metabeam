//! GIF structure: version, canvas geometry, color table, frame count, and
//! the NETSCAPE2.0 loop-count extension used by animated GIFs.

use crate::extractor::{ExtractError, Extractor, Probe, Source};
use crate::value::Namespace;

pub struct GifExtractor;

impl Extractor for GifExtractor {
    fn name(&self) -> &'static str {
        "gif"
    }

    fn supports(&self, probe: &Probe) -> bool {
        probe.head.starts_with(b"GIF87a") || probe.head.starts_with(b"GIF89a")
    }

    fn extract(&self, src: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
        let mut data = Vec::new();
        src.read_to_end(&mut data)?;
        if data.len() < 13 {
            return Err(ExtractError::malformed("gif", "header too short"));
        }

        let mut ns = Namespace::new("gif");
        ns.set("version", String::from_utf8_lossy(&data[3..6]).into_owned());
        ns.set("width", u16::from_le_bytes([data[6], data[7]]) as u64);
        ns.set("height", u16::from_le_bytes([data[8], data[9]]) as u64);

        let packed = data[10];
        let gct_present = packed & 0x80 != 0;
        let color_res = ((packed >> 4) & 0x07) + 1;
        ns.set("color_resolution_bits", color_res as u64);
        ns.set("global_color_table", gct_present);
        if gct_present {
            let gct_size = 2usize.pow(((packed & 0x07) + 1) as u32);
            ns.set("global_color_table_size", gct_size as u64);
        }

        let (frames, loop_count) = walk_blocks(&data);
        ns.set("frames", frames);
        ns.set("animated", frames > 1);
        if let Some(lc) = loop_count {
            ns.set("loop_count", lc as u64);
        }
        Ok(ns)
    }
}

/// Counts image descriptors and reads the NETSCAPE2.0 loop count if present.
/// Returns (frame_count, loop_count). loop_count of 0 means infinite.
fn walk_blocks(data: &[u8]) -> (u64, Option<u16>) {
    let gct_len = if data[10] & 0x80 != 0 {
        3 * 2usize.pow(((data[10] & 0x07) + 1) as u32)
    } else {
        0
    };
    let mut i = 13 + gct_len;
    let mut frames = 0u64;
    let mut loop_count = None;

    while i < data.len() {
        match data[i] {
            0x2C => {
                // Image descriptor: 10 fixed bytes, optional local color table,
                // then LZW-compressed sub-blocks.
                frames += 1;
                if i + 10 > data.len() {
                    break;
                }
                let lct_packed = data[i + 9];
                i += 10;
                if lct_packed & 0x80 != 0 {
                    i += 3 * 2usize.pow(((lct_packed & 0x07) + 1) as u32);
                }
                i += 1; // LZW minimum code size
                i = skip_sub_blocks(data, i);
            }
            0x21 => {
                // Extension introducer.
                if i + 2 < data.len() && data[i + 1] == 0xFF {
                    if let Some(lc) = read_netscape_loop(data, i) {
                        loop_count = Some(lc);
                    }
                }
                i += 2;
                i = skip_sub_blocks(data, i);
            }
            0x3B => break, // trailer
            _ => i += 1,
        }
    }
    (frames, loop_count)
}

fn skip_sub_blocks(data: &[u8], mut i: usize) -> usize {
    while i < data.len() {
        let len = data[i] as usize;
        if len == 0 {
            return i + 1;
        }
        i += 1 + len;
    }
    i
}

fn read_netscape_loop(data: &[u8], i: usize) -> Option<u16> {
    let block = data.get(i + 2..i + 14)?;
    if &block[1..12] == b"NETSCAPE2.0" {
        let lc = data.get(i + 16..i + 18)?;
        return Some(u16::from_le_bytes([lc[0], lc[1]]));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extractor::testutil::{run, supports};
    use crate::value::Value;

    /// Builds a minimal GIF: header, logical screen descriptor (with optional
    /// global color table), the given block bytes, then the trailer.
    fn gif(version: &[u8; 3], gct: bool, blocks: &[u8]) -> Vec<u8> {
        let mut d = vec![b'G', b'I', b'F'];
        d.extend_from_slice(version);
        d.extend_from_slice(&[10, 0, 8, 0]); // width=10, height=8
        let packed = if gct { 0x80 | 0x70 } else { 0x70 }; // gct flag + color res
        d.push(packed);
        d.extend_from_slice(&[0, 0]); // bg color, aspect ratio
        if gct {
            d.extend_from_slice(&[0u8; 6]); // 2-entry table = 2*3 bytes
        }
        d.extend_from_slice(blocks);
        d.push(0x3B); // trailer
        d
    }

    fn image_descriptor() -> Vec<u8> {
        // 0x2C + 9 descriptor bytes (no local table) + min code size + empty data
        let mut d = vec![0x2C, 0, 0, 0, 0, 4, 0, 4, 0, 0x00];
        d.push(2); // LZW min code size
        d.push(0x00); // block terminator (empty image data)
        d
    }

    #[test]
    fn supports_both_gif_versions() {
        assert!(supports(&GifExtractor, b"GIF87a......"));
        assert!(supports(&GifExtractor, b"GIF89a......"));
    }

    #[test]
    fn rejects_non_gif() {
        assert!(!supports(&GifExtractor, b"\x89PNG\r\n\x1a\n"));
        assert!(!supports(&GifExtractor, b"GIF"));
        assert!(!supports(&GifExtractor, b""));
    }

    #[test]
    fn reads_version_and_geometry() {
        let data = gif(b"89a", true, &image_descriptor());
        let ns = run(&GifExtractor, &data).unwrap();
        assert_eq!(ns.fields["version"], Value::Text("89a".into()));
        assert_eq!(ns.fields["width"], Value::UInt(10));
        assert_eq!(ns.fields["height"], Value::UInt(8));
        assert_eq!(ns.fields["global_color_table"], Value::Bool(true));
    }

    #[test]
    fn single_frame_is_not_animated() {
        let data = gif(b"89a", true, &image_descriptor());
        let ns = run(&GifExtractor, &data).unwrap();
        assert_eq!(ns.fields["frames"], Value::UInt(1));
        assert_eq!(ns.fields["animated"], Value::Bool(false));
    }

    #[test]
    fn multiple_frames_are_animated() {
        let mut blocks = image_descriptor();
        blocks.extend(image_descriptor());
        blocks.extend(image_descriptor());
        let data = gif(b"89a", true, &blocks);
        let ns = run(&GifExtractor, &data).unwrap();
        assert_eq!(ns.fields["frames"], Value::UInt(3));
        assert_eq!(ns.fields["animated"], Value::Bool(true));
    }

    #[test]
    fn reads_netscape_loop_count() {
        // Application extension: 0x21 0xFF, block size 11, "NETSCAPE2.0",
        // sub-block size 3, 0x01, loop count (LE u16), terminator.
        let mut blocks = vec![0x21, 0xFF, 11];
        blocks.extend_from_slice(b"NETSCAPE2.0");
        blocks.extend_from_slice(&[3, 0x01, 5, 0, 0]); // loop=5, then terminator
        blocks.extend(image_descriptor());
        let data = gif(b"89a", true, &blocks);
        let ns = run(&GifExtractor, &data).unwrap();
        assert_eq!(ns.fields["loop_count"], Value::UInt(5));
    }

    #[test]
    fn no_global_color_table() {
        let data = gif(b"87a", false, &image_descriptor());
        let ns = run(&GifExtractor, &data).unwrap();
        assert_eq!(ns.fields["global_color_table"], Value::Bool(false));
        assert!(!ns.fields.contains_key("global_color_table_size"));
    }

    #[test]
    fn truncated_after_header_errors_cleanly() {
        let data = b"GIF89a\x0a\x00".to_vec(); // header start, cut short
        let result = run(&GifExtractor, &data);
        assert!(result.is_err());
    }

    #[test]
    fn header_only_no_frames_does_not_panic() {
        let data = gif(b"89a", true, &[]);
        let ns = run(&GifExtractor, &data).unwrap();
        assert_eq!(ns.fields["frames"], Value::UInt(0));
    }
}
