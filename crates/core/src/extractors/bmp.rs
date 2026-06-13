//! BMP (Windows bitmap): DIB header geometry, bit depth, compression.

use crate::extractor::{ExtractError, Extractor, Probe, Source};
use crate::value::Namespace;

pub struct BmpExtractor;

impl Extractor for BmpExtractor {
    fn name(&self) -> &'static str {
        "bmp"
    }

    fn supports(&self, probe: &Probe) -> bool {
        probe.head.starts_with(b"BM")
    }

    fn extract(&self, src: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
        let mut data = Vec::new();
        src.read_to_end(&mut data)?;
        if data.len() < 30 {
            return Err(ExtractError::malformed("bmp", "header too short"));
        }

        let mut ns = Namespace::new("bmp");
        ns.set(
            "file_size_header",
            u32::from_le_bytes([data[2], data[3], data[4], data[5]]) as u64,
        );
        let dib_size = u32::from_le_bytes([data[14], data[15], data[16], data[17]]);
        ns.set("dib_header_size", dib_size as u64);

        // BITMAPINFOHEADER (40 bytes) and later use signed 32-bit dimensions.
        // Require the fixed 40-byte header to be fully present before reading it.
        if dib_size >= 40 && data.len() >= 54 {
            let width = i32::from_le_bytes([data[18], data[19], data[20], data[21]]);
            let height = i32::from_le_bytes([data[22], data[23], data[24], data[25]]);
            ns.set("width", width.unsigned_abs() as u64);
            ns.set("height", height.unsigned_abs() as u64);
            ns.set("top_down", height < 0);
            ns.set("bit_depth", u16::from_le_bytes([data[28], data[29]]) as u64);
            let compression = u32::from_le_bytes([data[30], data[31], data[32], data[33]]);
            ns.set("compression", bmp_compression(compression));
        }
        Ok(ns)
    }
}

fn bmp_compression(c: u32) -> &'static str {
    match c {
        0 => "none (BI_RGB)",
        1 => "RLE8",
        2 => "RLE4",
        3 => "bitfields",
        4 => "JPEG",
        5 => "PNG",
        _ => "other",
    }
}

// ---------------------------------------------------------------------------

/// RIFF container: WebP, WAV, and AVI all share the RIFF chunk layout.
/// Walks the top-level chunks and decodes the common ones.
pub struct RiffExtractor;

impl Extractor for RiffExtractor {
    fn name(&self) -> &'static str {
        "riff"
    }

    fn supports(&self, probe: &Probe) -> bool {
        probe.head.starts_with(b"RIFF")
    }

    fn extract(&self, src: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
        let mut data = Vec::new();
        src.read_to_end(&mut data)?;
        if data.len() < 12 {
            return Err(ExtractError::malformed("riff", "header too short"));
        }

        let mut ns = Namespace::new("riff");
        let form = String::from_utf8_lossy(&data[8..12]).into_owned();
        ns.set("form_type", form.clone());

        match form.as_str() {
            "WEBP" => decode_webp(&data, &mut ns),
            "WAVE" => decode_wave(&data, &mut ns),
            "AVI " => {
                ns.set("media_kind", "video (AVI)");
            }
            _ => {}
        }
        Ok(ns)
    }
}

fn decode_webp(data: &[u8], ns: &mut Namespace) {
    ns.set("media_kind", "image (WebP)");
    let Some(fourcc) = data.get(12..16) else {
        return;
    };
    match fourcc {
        b"VP8 " => {
            ns.set("webp_format", "lossy");
            // After the 3-byte frame tag comes the start code 0x9d 0x01 0x2a,
            // then two little-endian 14-bit dimensions.
            if let Some(d) = data.get(23..30) {
                if d[0] == 0x9d && d[1] == 0x01 && d[2] == 0x2a {
                    let w = u16::from_le_bytes([d[3], d[4]]) & 0x3FFF;
                    let h = u16::from_le_bytes([d[5], d[6]]) & 0x3FFF;
                    ns.set("width", w as u64);
                    ns.set("height", h as u64);
                }
            }
        }
        b"VP8L" => {
            ns.set("webp_format", "lossless");
            if let Some(d) = data.get(21..25) {
                let bits = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
                ns.set("width", ((bits & 0x3FFF) + 1) as u64);
                ns.set("height", (((bits >> 14) & 0x3FFF) + 1) as u64);
            }
        }
        b"VP8X" => {
            ns.set("webp_format", "extended");
            if let Some(d) = data.get(20..30) {
                let flags = d[0];
                ns.set("has_alpha", flags & 0x10 != 0);
                ns.set("has_animation", flags & 0x02 != 0);
                ns.set("has_exif", flags & 0x08 != 0);
                let w = u32::from_le_bytes([d[4], d[5], d[6], 0]) + 1;
                let h = u32::from_le_bytes([d[7], d[8], d[9], 0]) + 1;
                ns.set("width", w as u64);
                ns.set("height", h as u64);
            }
        }
        _ => {}
    }
}

fn decode_wave(data: &[u8], ns: &mut Namespace) {
    ns.set("media_kind", "audio (WAV)");
    // Find the "fmt " chunk in the top-level chunk list.
    let mut i = 12usize;
    while i + 8 <= data.len() {
        let id = &data[i..i + 4];
        let size =
            u32::from_le_bytes([data[i + 4], data[i + 5], data[i + 6], data[i + 7]]) as usize;
        if id == b"fmt " && i + 8 + 16 <= data.len() {
            let b = &data[i + 8..];
            ns.set("audio_format_tag", u16::from_le_bytes([b[0], b[1]]) as u64);
            ns.set("channels", u16::from_le_bytes([b[2], b[3]]) as u64);
            ns.set(
                "sample_rate",
                u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as u64,
            );
            ns.set("bits_per_sample", u16::from_le_bytes([b[14], b[15]]) as u64);
            return;
        }
        match i.checked_add(8 + size + (size & 1)) {
            Some(next) if next > i => i = next,
            _ => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extractor::testutil::{run, supports};
    use crate::value::Value;

    #[test]
    fn webp_lossy_short_buffer_does_not_panic() {
        // RIFF + WEBP + VP8 with a truncated frame body.
        let mut data = b"RIFF\x00\x00\x00\x00WEBPVP8 ".to_vec();
        data.extend_from_slice(&[0u8; 4]);
        let mut ns = Namespace::new("riff");
        decode_webp(&data, &mut ns); // must not panic
    }

    #[test]
    fn bmp_compression_names() {
        assert_eq!(bmp_compression(0), "none (BI_RGB)");
        assert_eq!(bmp_compression(3), "bitfields");
        assert_eq!(bmp_compression(99), "other");
    }

    /// Builds a BMP with a 40-byte BITMAPINFOHEADER. Total length reaches 54,
    /// which the extractor requires before reading the header fields.
    fn bmp(width: i32, height: i32, depth: u16, compression: u32) -> Vec<u8> {
        let mut d = b"BM".to_vec();
        d.extend_from_slice(&122u32.to_le_bytes()); // file size (nominal)
        d.extend_from_slice(&[0u8; 4]); // reserved
        d.extend_from_slice(&54u32.to_le_bytes()); // pixel data offset
        d.extend_from_slice(&40u32.to_le_bytes()); // DIB header size
        d.extend_from_slice(&width.to_le_bytes());
        d.extend_from_slice(&height.to_le_bytes());
        d.extend_from_slice(&1u16.to_le_bytes()); // planes
        d.extend_from_slice(&depth.to_le_bytes());
        d.extend_from_slice(&compression.to_le_bytes());
        d.extend_from_slice(&[0u8; 20]); // rest of the 40-byte header
        d
    }

    #[test]
    fn bmp_supports_magic() {
        assert!(supports(&BmpExtractor, b"BM\x00\x00"));
        assert!(!supports(&BmpExtractor, b"GIF89a"));
    }

    #[test]
    fn bmp_reads_geometry_and_depth() {
        let data = bmp(800, 600, 24, 0);
        let ns = run(&BmpExtractor, &data).unwrap();
        assert_eq!(ns.fields["width"], Value::UInt(800));
        assert_eq!(ns.fields["height"], Value::UInt(600));
        assert_eq!(ns.fields["bit_depth"], Value::UInt(24));
        assert_eq!(ns.fields["top_down"], Value::Bool(false));
    }

    #[test]
    fn bmp_negative_height_is_top_down() {
        let data = bmp(800, -600, 32, 0);
        let ns = run(&BmpExtractor, &data).unwrap();
        assert_eq!(ns.fields["height"], Value::UInt(600));
        assert_eq!(ns.fields["top_down"], Value::Bool(true));
    }

    #[test]
    fn bmp_header_too_short_errors() {
        let result = run(&BmpExtractor, b"BM\x00\x00");
        assert!(result.is_err());
    }

    #[test]
    fn riff_supports_magic() {
        assert!(supports(&RiffExtractor, b"RIFF\x00\x00\x00\x00WEBP"));
        assert!(!supports(&RiffExtractor, b"\x89PNG"));
    }

    #[test]
    fn webp_lossless_reads_dimensions() {
        // VP8L payload: signature byte 0x2F, then 14-bit (width-1) and (height-1).
        // Layout: RIFF(4) size(4) WEBP(4) VP8L(4) chunksize(4) then payload.
        let w: u32 = 100 - 1;
        let h: u32 = 50 - 1;
        let bits = w | (h << 14);
        let mut data = b"RIFF\x00\x00\x00\x00WEBPVP8L".to_vec();
        data.extend_from_slice(&[0u8; 4]); // chunk size
        data.push(0x2F); // VP8L signature
        data.extend_from_slice(&bits.to_le_bytes());
        let ns = run(&RiffExtractor, &data).unwrap();
        assert_eq!(ns.fields["webp_format"], "lossless".into());
        assert_eq!(ns.fields["width"], Value::UInt(100));
        assert_eq!(ns.fields["height"], Value::UInt(50));
    }

    #[test]
    fn webp_extended_reads_flags() {
        // VP8X payload: 1 flags byte, 3 reserved, 24-bit (w-1), 24-bit (h-1).
        // Layout: RIFF(4) size(4) WEBP(4) VP8X(4) chunksize(4) then payload.
        let mut body = vec![0x10]; // alpha flag set
        body.extend_from_slice(&[0, 0, 0]);
        body.extend_from_slice(&[99, 0, 0]); // width-1 = 99 -> 100
        body.extend_from_slice(&[49, 0, 0]); // height-1 = 49 -> 50
        let mut data = b"RIFF\x00\x00\x00\x00WEBPVP8X".to_vec();
        data.extend_from_slice(&[0u8; 4]); // chunk size
        data.extend_from_slice(&body);
        let ns = run(&RiffExtractor, &data).unwrap();
        assert_eq!(ns.fields["webp_format"], "extended".into());
        assert_eq!(ns.fields["has_alpha"], Value::Bool(true));
        assert_eq!(ns.fields["width"], Value::UInt(100));
    }

    #[test]
    fn wave_reads_format_chunk() {
        // RIFF/WAVE with a fmt chunk: PCM, 2 channels, 44100 Hz, 16-bit.
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&1u16.to_le_bytes()); // PCM
        fmt.extend_from_slice(&2u16.to_le_bytes()); // channels
        fmt.extend_from_slice(&44100u32.to_le_bytes());
        fmt.extend_from_slice(&176400u32.to_le_bytes()); // byte rate
        fmt.extend_from_slice(&4u16.to_le_bytes()); // block align
        fmt.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
        let mut data = b"RIFF\x00\x00\x00\x00WAVE".to_vec();
        data.extend_from_slice(b"fmt ");
        data.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
        data.extend_from_slice(&fmt);
        let ns = run(&RiffExtractor, &data).unwrap();
        assert_eq!(ns.fields["channels"], Value::UInt(2));
        assert_eq!(ns.fields["sample_rate"], Value::UInt(44100));
        assert_eq!(ns.fields["bits_per_sample"], Value::UInt(16));
    }

    #[test]
    fn riff_header_too_short_errors() {
        let result = run(&RiffExtractor, b"RIFF");
        assert!(result.is_err());
    }
}
