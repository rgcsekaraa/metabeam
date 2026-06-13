//! JPEG container structure: every marker segment, dimensions, progressive flag,
//! embedded payload detection (ICC, XMP, Photoshop IRB).

use crate::extractor::{ExtractError, Extractor, Probe, Source};
use crate::value::{Namespace, Value};

pub struct JpegExtractor;

impl Extractor for JpegExtractor {
    fn name(&self) -> &'static str {
        "jpeg"
    }

    fn supports(&self, probe: &Probe) -> bool {
        probe.head.starts_with(&[0xFF, 0xD8, 0xFF])
    }

    fn extract(&self, src: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
        let mut data = Vec::new();
        src.read_to_end(&mut data)?;

        let mut ns = Namespace::new("jpeg");
        let mut segments: Vec<Value> = Vec::new();
        let mut i = 2usize; // past SOI

        while i + 4 <= data.len() {
            if data[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = data[i + 1];
            if marker == 0xD8 || (0xD0..=0xD7).contains(&marker) {
                i += 2;
                continue;
            }
            if marker == 0xD9 {
                break; // EOI
            }
            let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
            let body = data.get(i + 4..i + 2 + len).unwrap_or(&[]);

            let mut seg = Value::map();
            seg.insert("marker".into(), format!("FF{marker:02X}").into());
            seg.insert("name".into(), marker_name(marker).into());
            seg.insert("offset".into(), (i as u64).into());
            seg.insert("length".into(), (len as u64).into());

            match marker {
                0xC0..=0xC3 if body.len() >= 6 => {
                    ns.set("bit_depth", body[0] as u64);
                    ns.set("height", u16::from_be_bytes([body[1], body[2]]) as u64);
                    ns.set("width", u16::from_be_bytes([body[3], body[4]]) as u64);
                    ns.set("components", body[5] as u64);
                    ns.set("progressive", marker == 0xC2);
                    ns.set(
                        "color_space_guess",
                        match body[5] {
                            1 => "grayscale",
                            3 => "YCbCr/RGB",
                            4 => "CMYK/YCCK",
                            _ => "unknown",
                        },
                    );
                }
                0xE0 if body.starts_with(b"JFIF\0") && body.len() >= 12 => {
                    seg.insert(
                        "jfif_version".into(),
                        format!("{}.{:02}", body[5], body[6]).into(),
                    );
                    let unit = body[7];
                    let xd = u16::from_be_bytes([body[8], body[9]]);
                    let yd = u16::from_be_bytes([body[10], body[11]]);
                    seg.insert(
                        "density".into(),
                        format!(
                            "{xd}x{yd} {}",
                            ["aspect-ratio", "dpi", "dpcm"]
                                .get(unit as usize)
                                .unwrap_or(&"?")
                        )
                        .into(),
                    );
                }
                0xE1 if body.starts_with(b"Exif\0\0") => {
                    seg.insert("payload".into(), "EXIF".into());
                }
                0xE1 if body.starts_with(b"http://ns.adobe.com/xap/1.0/\0") => {
                    seg.insert("payload".into(), "XMP".into());
                    if let Ok(xml) = std::str::from_utf8(&body[29..]) {
                        ns.set("xmp_packet_chars", xml.len() as u64);
                    }
                }
                0xE2 if body.starts_with(b"ICC_PROFILE\0") => {
                    seg.insert("payload".into(), "ICC profile".into());
                }
                0xED if body.starts_with(b"Photoshop 3.0\0") => {
                    seg.insert("payload".into(), "Photoshop IRB (IPTC likely)".into());
                }
                0xFE => {
                    if let Ok(c) = std::str::from_utf8(body) {
                        seg.insert("comment".into(), c.trim_end_matches('\0').into());
                    }
                }
                0xDB => {
                    // Estimate quality from the luminance table only
                    // (table id 0, 8-bit precision).
                    let is_lum_8bit = body.first().map_or(false, |&b| b == 0x00);
                    if is_lum_8bit
                        && ns.fields.get("quality_estimate").is_none()
                        && body.len() >= 65
                    {
                        if let Some(q) = estimate_ijg_quality(&body[1..65]) {
                            ns.set("quality_estimate", q);
                        }
                    }
                }
                _ => {}
            }
            segments.push(Value::Map(seg));

            if marker == 0xDA {
                // Start of scan: entropy-coded data follows; stop structural walk.
                ns.set("scan_data_offset", (i + 2 + len) as u64);
                break;
            }
            // Checked advance: a malformed length field must stop the walk
            // rather than wrap the index and loop forever in release builds.
            match i.checked_add(2 + len) {
                Some(next) if next > i => i = next,
                _ => break,
            }
        }
        ns.set("segments", segments);
        Ok(ns)
    }
}

fn marker_name(m: u8) -> &'static str {
    match m {
        0xC0 => "SOF0 (baseline)",
        0xC2 => "SOF2 (progressive)",
        0xC4 => "DHT (huffman)",
        0xDA => "SOS (scan start)",
        0xDB => "DQT (quantization)",
        0xDD => "DRI (restart interval)",
        0xE0 => "APP0",
        0xE1 => "APP1",
        0xE2 => "APP2",
        0xED => "APP13",
        0xEE => "APP14",
        0xFE => "COM (comment)",
        _ => "other",
    }
}

/// IJG standard luminance quantization table (Annex K, ITU-T T.81).
const IJG_STD_LUMINANCE: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];

/// Estimates the libjpeg quality setting that produced a luminance table.
///
/// Forward transform (libjpeg `jpeg_quality_scaling` + `jpeg_add_quant_table`):
///   scale = q < 50 ? 5000/q : 200 - 2q
///   t[i]  = clamp((std[i] * scale + 50) / 100, 1, 255)
/// Integer rounding makes the analytic inverse ambiguous, so we generate all
/// 100 candidate tables and return the quality with minimal L1 distance.
fn estimate_ijg_quality(table: &[u8]) -> Option<u64> {
    if table.len() != 64 {
        return None;
    }
    (1u64..=100).min_by_key(|&q| {
        let scale = if q < 50 { 5000 / q } else { 200 - 2 * q };
        table
            .iter()
            .zip(IJG_STD_LUMINANCE.iter())
            .map(|(&t, &std)| {
                let expected = ((u64::from(std) * scale + 50) / 100).clamp(1, 255);
                expected.abs_diff(u64::from(t))
            })
            .sum::<u64>()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_of_unscaled_standard_table_is_50() {
        // scale factor 100 (table used verbatim) corresponds to quality 50
        let table: Vec<u8> = IJG_STD_LUMINANCE.iter().map(|&v| v as u8).collect();
        assert_eq!(estimate_ijg_quality(&table), Some(50));
    }

    #[test]
    fn quality_of_all_ones_table_is_100() {
        assert_eq!(estimate_ijg_quality(&[1u8; 64]), Some(100));
    }

    #[test]
    fn quality_rejects_wrong_length() {
        assert_eq!(estimate_ijg_quality(&[1u8; 63]), None);
    }

    #[test]
    fn hostile_segment_length_terminates() {
        // SOI + APP0 claiming a huge length must not loop or panic.
        let data = [0xFF, 0xD8, 0xFF, 0xE0, 0xFF, 0xFF, 0x00, 0x00];
        let mut cur = std::io::Cursor::new(data.to_vec());
        let probe = Probe {
            mime: Some("image/jpeg"),
            ext: Some("jpg"),
            head: &data,
            len: 8,
        };
        let ns = JpegExtractor.extract(&mut cur, &probe).unwrap();
        assert!(!ns.is_empty());
    }
}
