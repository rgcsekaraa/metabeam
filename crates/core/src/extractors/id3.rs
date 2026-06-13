//! ID3v2 tags (MP3 and other audio). Reads the tag header and the common
//! text frames (title, artist, album, year, genre, track).

use crate::extractor::{ExtractError, Extractor, Probe, Source};
use crate::value::{Namespace, Value};
use std::collections::BTreeMap;

pub struct Id3Extractor;

impl Extractor for Id3Extractor {
    fn name(&self) -> &'static str {
        "id3"
    }

    fn supports(&self, probe: &Probe) -> bool {
        probe.head.starts_with(b"ID3")
    }

    fn extract(&self, src: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
        let mut data = Vec::new();
        src.read_to_end(&mut data)?;
        if data.len() < 10 {
            return Err(ExtractError::malformed("id3", "header too short"));
        }

        let mut ns = Namespace::new("id3");
        let major = data[3];
        ns.set("version", format!("2.{}.{}", major, data[4]));
        ns.set("unsynchronisation", data[5] & 0x80 != 0);
        ns.set("extended_header", data[5] & 0x40 != 0);

        // Tag size is a 28-bit synchsafe integer (high bit of each byte is zero).
        let size = synchsafe(&data[6..10]) as usize;
        ns.set("tag_size", size as u64);

        let frames = read_frames(&data[10..], major, size);
        if !frames.is_empty() {
            ns.set("frames", Value::Map(frames));
        }
        Ok(ns)
    }
}

fn synchsafe(b: &[u8]) -> u32 {
    ((b[0] as u32) << 21) | ((b[1] as u32) << 14) | ((b[2] as u32) << 7) | (b[3] as u32)
}

fn read_frames(body: &[u8], major: u8, limit: usize) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    let end = limit.min(body.len());
    let mut i = 0usize;

    // ID3v2.2 uses 3-byte frame IDs and sizes; v2.3+ uses 4-byte.
    let (id_len, size_len) = if major == 2 { (3, 3) } else { (4, 4) };
    let header_len = id_len + size_len + if major == 2 { 0 } else { 2 };

    while i + header_len <= end {
        let id = &body[i..i + id_len];
        if id.iter().all(|&b| b == 0) {
            break; // padding
        }
        let id_str = String::from_utf8_lossy(id).into_owned();

        let size = match major {
            2 => {
                ((body[i + 3] as usize) << 16)
                    | ((body[i + 4] as usize) << 8)
                    | (body[i + 5] as usize)
            }
            3 => u32::from_be_bytes([body[i + 4], body[i + 5], body[i + 6], body[i + 7]]) as usize,
            // v2.4 frame sizes are synchsafe.
            _ => synchsafe(&body[i + 4..i + 8]) as usize,
        };

        let content_start = i + header_len;
        let content_end = (content_start + size).min(end);
        if content_end <= content_start {
            break;
        }
        let frame = &body[content_start..content_end];

        if id_str.starts_with('T') {
            if let Some((name, text)) = decode_text_frame(&id_str, frame) {
                out.insert(name.to_string(), text.into());
            }
        }

        match i.checked_add(header_len + size) {
            Some(next) if next > i => i = next,
            _ => break,
        }
    }
    out
}

/// Decodes a text frame and maps the raw ID to a human-readable key.
fn decode_text_frame(id: &str, frame: &[u8]) -> Option<(&'static str, String)> {
    let name = friendly_name(id)?;
    let (encoding, payload) = frame.split_first()?;
    let text = match encoding {
        0 => payload.iter().map(|&b| b as char).collect(),
        3 => String::from_utf8_lossy(payload).into_owned(),
        1 | 2 => decode_utf16(payload),
        _ => return None,
    };
    Some((name, text.trim_end_matches('\0').to_string()))
}

fn decode_utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units)
        .trim_start_matches('\u{feff}')
        .to_string()
}

fn friendly_name(id: &str) -> Option<&'static str> {
    Some(match id {
        "TIT2" | "TT2" => "title",
        "TPE1" | "TP1" => "artist",
        "TALB" | "TAL" => "album",
        "TYER" | "TYE" | "TDRC" => "year",
        "TCON" | "TCO" => "genre",
        "TRCK" | "TRK" => "track",
        "TPE2" => "album_artist",
        "TCOM" => "composer",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extractor::testutil::{run, supports};

    /// Builds an ID3v2 tag: "ID3", version, flags, synchsafe size, then frames.
    fn id3(major: u8, frames: &[u8]) -> Vec<u8> {
        let mut d = vec![b'I', b'D', b'3', major, 0, 0];
        let size = frames.len() as u32;
        d.push(((size >> 21) & 0x7F) as u8);
        d.push(((size >> 14) & 0x7F) as u8);
        d.push(((size >> 7) & 0x7F) as u8);
        d.push((size & 0x7F) as u8);
        d.extend_from_slice(frames);
        d
    }

    /// A v2.3/2.4 text frame: 4-char id, 4-byte big-endian size, 2 flag bytes,
    /// then a 1-byte encoding marker and the text.
    fn text_frame_v23(id: &[u8; 4], encoding: u8, text: &[u8]) -> Vec<u8> {
        let mut body = vec![encoding];
        body.extend_from_slice(text);
        let mut f = id.to_vec();
        f.extend_from_slice(&(body.len() as u32).to_be_bytes());
        f.extend_from_slice(&[0, 0]); // flags
        f.extend_from_slice(&body);
        f
    }

    #[test]
    fn supports_id3_magic_only() {
        assert!(supports(&Id3Extractor, b"ID3\x04\x00\x00"));
        assert!(!supports(&Id3Extractor, b"ID2"));
        assert!(!supports(&Id3Extractor, b""));
    }

    #[test]
    fn synchsafe_decodes_known_values() {
        assert_eq!(synchsafe(&[0, 0, 0, 0]), 0);
        assert_eq!(synchsafe(&[0, 0, 0, 1]), 1);
        // 0x7F in the lowest byte, then carry into the next 7-bit group.
        assert_eq!(synchsafe(&[0, 0, 1, 0]), 128);
        assert_eq!(synchsafe(&[0, 0, 0, 0x7F]), 127);
    }

    #[test]
    fn reads_version_string() {
        let data = id3(4, &[]);
        let ns = run(&Id3Extractor, &data).unwrap();
        assert_eq!(ns.fields["version"], "2.4.0".into());
    }

    #[test]
    fn reads_latin1_text_frame() {
        let frame = text_frame_v23(b"TIT2", 0, b"Hello");
        let data = id3(3, &frame);
        let ns = run(&Id3Extractor, &data).unwrap();
        if let Value::Map(frames) = &ns.fields["frames"] {
            assert_eq!(frames["title"], "Hello".into());
        } else {
            panic!("expected frames map");
        }
    }

    #[test]
    fn reads_utf8_text_frame() {
        let frame = text_frame_v23(b"TPE1", 3, b"Artist");
        let data = id3(4, &frame);
        let ns = run(&Id3Extractor, &data).unwrap();
        if let Value::Map(frames) = &ns.fields["frames"] {
            assert_eq!(frames["artist"], "Artist".into());
        } else {
            panic!("expected frames map");
        }
    }

    #[test]
    fn reads_utf16_text_frame() {
        // UTF-16 LE with BOM, encoding byte 1.
        let mut text = vec![0xFF, 0xFE];
        for c in "Song".encode_utf16() {
            text.extend_from_slice(&c.to_le_bytes());
        }
        let frame = text_frame_v23(b"TIT2", 1, &text);
        let data = id3(4, &frame);
        let ns = run(&Id3Extractor, &data).unwrap();
        if let Value::Map(frames) = &ns.fields["frames"] {
            assert_eq!(frames["title"], "Song".into());
        } else {
            panic!("expected frames map");
        }
    }

    #[test]
    fn maps_multiple_frame_ids() {
        let mut frames = text_frame_v23(b"TIT2", 0, b"T");
        frames.extend(text_frame_v23(b"TALB", 0, b"A"));
        frames.extend(text_frame_v23(b"TYER", 0, b"2026"));
        let data = id3(3, &frames);
        let ns = run(&Id3Extractor, &data).unwrap();
        if let Value::Map(f) = &ns.fields["frames"] {
            assert_eq!(f["title"], "T".into());
            assert_eq!(f["album"], "A".into());
            assert_eq!(f["year"], "2026".into());
        } else {
            panic!("expected frames map");
        }
    }

    #[test]
    fn friendly_name_known_and_unknown() {
        assert_eq!(friendly_name("TIT2"), Some("title"));
        assert_eq!(friendly_name("TT2"), Some("title")); // v2.2 short id
        assert_eq!(friendly_name("WXXX"), None); // not a mapped text frame
    }

    #[test]
    fn padding_stops_frame_parsing() {
        // A valid frame followed by zero padding must not be misread.
        let mut frames = text_frame_v23(b"TIT2", 0, b"X");
        frames.extend_from_slice(&[0u8; 20]);
        let data = id3(3, &frames);
        let ns = run(&Id3Extractor, &data).unwrap();
        if let Value::Map(f) = &ns.fields["frames"] {
            assert_eq!(f.len(), 1);
        } else {
            panic!("expected frames map");
        }
    }

    #[test]
    fn oversized_frame_size_does_not_panic() {
        // Frame claims a size far larger than the buffer.
        let mut f = b"TIT2".to_vec();
        f.extend_from_slice(&u32::MAX.to_be_bytes());
        f.extend_from_slice(&[0, 0, 0]);
        let data = id3(3, &f);
        let _ = run(&Id3Extractor, &data); // must return, not panic
    }

    #[test]
    fn header_too_short_errors() {
        let result = run(&Id3Extractor, b"ID3\x04");
        assert!(result.is_err());
    }
}
