//! EXIF extractor via kamadak-exif: dumps every readable tag, grouped by
//! IFD, plus decimal-degree GPS coordinates when present.

use crate::extractor::{ExtractError, Extractor, Probe, Source};
use crate::value::{Namespace, Value};

/// EXIF via kamadak-exif: dumps EVERY tag it can read, per IFD,
/// plus parsed GPS coordinates when present.
pub struct ExifExtractor;

impl Extractor for ExifExtractor {
    fn name(&self) -> &'static str {
        "exif"
    }

    fn supports(&self, probe: &Probe) -> bool {
        matches!(
            probe.mime,
            Some("image/jpeg")
                | Some("image/tiff")
                | Some("image/heif")
                | Some("image/heic")
                | Some("image/png")
                | Some("image/webp")
        )
    }

    fn extract(&self, src: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
        let mut buf = std::io::BufReader::new(src);
        let mut reader = exif::Reader::new();
        reader.continue_on_error(true);
        let reader = match reader
            .read_from_container(&mut buf)
            .or_else(|e| e.distill_partial_result(|_warnings| {}))
        {
            Ok(r) => r,
            // Absence of EXIF data yields an empty namespace, not an error.
            Err(exif::Error::NotFound(_)) => return Ok(Namespace::new("exif")),
            Err(e) => return Err(ExtractError::Parser(e.to_string())),
        };

        let mut ns = Namespace::new("exif");
        let mut by_ifd: std::collections::BTreeMap<String, Value> = Default::default();

        for f in reader.fields() {
            let ifd = match f.ifd_num.0 {
                0 => "primary".to_string(),
                1 => "thumbnail".to_string(),
                n => format!("ifd{n}"),
            };
            let entry = by_ifd
                .entry(ifd)
                .or_insert_with(|| Value::Map(Default::default()));
            if let Value::Map(m) = entry {
                m.insert(
                    f.tag.to_string(),
                    f.display_value().with_unit(&reader).to_string().into(),
                );
            }
        }
        for (ifd, v) in by_ifd {
            ns.set(ifd, v);
        }

        // Convert the sexagesimal GPS tags to signed decimal degrees.
        if let (Some(lat), Some(lon)) = (
            gps(&reader, exif::Tag::GPSLatitude, exif::Tag::GPSLatitudeRef),
            gps(&reader, exif::Tag::GPSLongitude, exif::Tag::GPSLongitudeRef),
        ) {
            let mut g = Value::map();
            g.insert("latitude".into(), lat.into());
            g.insert("longitude".into(), lon.into());
            ns.set("gps_decimal", g);
        }
        Ok(ns)
    }
}

fn gps(r: &exif::Exif, tag: exif::Tag, ref_tag: exif::Tag) -> Option<f64> {
    let f = r.get_field(tag, exif::In::PRIMARY)?;
    let exif::Value::Rational(ref v) = f.value else {
        return None;
    };
    if v.len() < 3 {
        return None;
    }
    let dd = v[0].to_f64() + v[1].to_f64() / 60.0 + v[2].to_f64() / 3600.0;
    let sign = r
        .get_field(ref_tag, exif::In::PRIMARY)
        .and_then(|f| f.display_value().to_string().chars().next())
        .map(|c| if c == 'S' || c == 'W' { -1.0 } else { 1.0 })
        .unwrap_or(1.0);
    Some(dd * sign)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extractor::testutil::{probe_for, run};

    #[test]
    fn supports_image_mime_types() {
        // The probe's mime comes from magic-byte detection. A JPEG header is
        // enough to make the EXIF extractor opt in.
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 16];
        assert!(ExifExtractor.supports(&probe_for(&jpeg)));
    }

    #[test]
    fn does_not_support_unrelated_types() {
        let elf = [0x7F, b'E', b'L', b'F'];
        assert!(!ExifExtractor.supports(&probe_for(&elf)));
    }

    #[test]
    fn missing_exif_yields_empty_namespace_not_error() {
        // A minimal JPEG with no EXIF segment must not error; it just has
        // nothing to contribute.
        let jpeg = [0xFF, 0xD8, 0xFF, 0xD9];
        let ns = run(&ExifExtractor, &jpeg).unwrap();
        assert!(ns.is_empty());
    }
}
