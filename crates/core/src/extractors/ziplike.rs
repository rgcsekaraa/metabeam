//! ZIP-family extractor. Covers .zip, and everything that's secretly a zip:
//! docx/xlsx/pptx, epub, jar, apk. Walks the central directory and
//! identifies the real document type from the entry list.

use crate::extractor::{ExtractError, Extractor, Probe, Source};
use crate::value::{Namespace, Value};

pub struct ZipExtractor;

impl Extractor for ZipExtractor {
    fn name(&self) -> &'static str {
        "zip"
    }

    fn supports(&self, probe: &Probe) -> bool {
        probe.head.starts_with(b"PK\x03\x04") || probe.head.starts_with(b"PK\x05\x06")
    }

    fn extract(&self, src: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
        let mut data = Vec::new();
        src.read_to_end(&mut data)?;

        let mut ns = Namespace::new("zip");

        // Find End Of Central Directory record (scan backwards for PK\x05\x06).
        let eocd = data
            .windows(4)
            .rposition(|w| w == b"PK\x05\x06")
            .ok_or_else(|| ExtractError::malformed("zip", "no end-of-central-directory record"))?;
        let rec = &data[eocd..];
        if rec.len() < 22 {
            return Err(ExtractError::malformed(
                "zip",
                "truncated end-of-central-directory record",
            ));
        }
        let entry_count = u16::from_le_bytes([rec[10], rec[11]]) as u64;
        let cd_offset = u32::from_le_bytes([rec[16], rec[17], rec[18], rec[19]]) as usize;
        ns.set("entry_count", entry_count);

        let mut entries: Vec<Value> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        let (mut total_unc, mut total_comp) = (0u64, 0u64);
        let mut i = cd_offset;

        while i + 46 <= data.len() && data[i..i + 4] == *b"PK\x01\x02" {
            let h = &data[i..];
            let method = u16::from_le_bytes([h[10], h[11]]);
            let comp = u32::from_le_bytes([h[20], h[21], h[22], h[23]]) as u64;
            let unc = u32::from_le_bytes([h[24], h[25], h[26], h[27]]) as u64;
            let nlen = u16::from_le_bytes([h[28], h[29]]) as usize;
            let xlen = u16::from_le_bytes([h[30], h[31]]) as usize;
            let clen = u16::from_le_bytes([h[32], h[33]]) as usize;
            let name = String::from_utf8_lossy(&h[46..46 + nlen.min(h.len() - 46)]).into_owned();

            let mtime = u16::from_le_bytes([h[12], h[13]]);
            let mdate = u16::from_le_bytes([h[14], h[15]]);

            let mut e = Value::map();
            e.insert("name".into(), name.clone().into());
            e.insert(
                "method".into(),
                match method {
                    0 => "stored",
                    8 => "deflate",
                    9 => "deflate64",
                    14 => "lzma",
                    93 => "zstd",
                    99 => "AES encrypted",
                    _ => "other",
                }
                .into(),
            );
            e.insert("compressed".into(), comp.into());
            e.insert("uncompressed".into(), unc.into());
            e.insert("modified".into(), dos_datetime(mdate, mtime).into());
            entries.push(Value::Map(e));

            names.push(name);
            total_unc += unc;
            total_comp += comp;
            match i.checked_add(46 + nlen + xlen + clen) {
                Some(next) if next > i => i = next,
                _ => break,
            }
        }

        if total_unc > 0 {
            ns.set(
                "compression_ratio",
                ((total_comp as f64 / total_unc as f64) * 1000.0).round() / 1000.0,
            );
        }

        // Classify the container from its entry names.
        let kind = if names.iter().any(|n| n == "word/document.xml") {
            "Word document (docx)"
        } else if names.iter().any(|n| n.starts_with("xl/")) {
            "Excel workbook (xlsx)"
        } else if names.iter().any(|n| n.starts_with("ppt/")) {
            "PowerPoint (pptx)"
        } else if names.iter().any(|n| n == "META-INF/MANIFEST.MF") {
            "Java archive (jar)"
        } else if names.iter().any(|n| n == "AndroidManifest.xml") {
            "Android package (apk)"
        } else if names.iter().any(|n| n == "mimetype") {
            "EPUB/OpenDocument"
        } else {
            "plain zip"
        };
        ns.set("container_kind", kind);
        ns.set("entries", entries);
        Ok(ns)
    }
}

fn dos_datetime(date: u16, time: u16) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        1980 + (date >> 9),
        (date >> 5) & 0x0F,
        date & 0x1F,
        time >> 11,
        (time >> 5) & 0x3F,
        (time & 0x1F) * 2
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dos_datetime_decodes() {
        // 2024-03-15 12:30:40 -> date: (44<<9)|(3<<5)|15, time: (12<<11)|(30<<5)|20
        let date = (44 << 9) | (3 << 5) | 15;
        let time = (12 << 11) | (30 << 5) | 20;
        assert_eq!(dos_datetime(date, time), "2024-03-15T12:30:40");
    }
}

#[cfg(test)]
mod container_tests {
    use super::*;
    use crate::extractor::testutil::{run, supports};

    /// Builds a minimal but structurally valid ZIP with the given entry names.
    /// Only the central directory and end-of-central-directory record are
    /// needed, since the extractor reads those, not the local file data.
    fn zip_with_names(names: &[&str]) -> Vec<u8> {
        let mut central = Vec::new();
        for name in names {
            central.extend_from_slice(b"PK\x01\x02"); // central dir header
            central.extend_from_slice(&[0u8; 6]); // version made/needed
            central.extend_from_slice(&8u16.to_le_bytes()); // method: deflate
            central.extend_from_slice(&[0u8; 4]); // mod time/date
            central.extend_from_slice(&[0u8; 4]); // crc
            central.extend_from_slice(&10u32.to_le_bytes()); // compressed size
            central.extend_from_slice(&20u32.to_le_bytes()); // uncompressed size
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0u8; 2]); // extra len
            central.extend_from_slice(&[0u8; 2]); // comment len
            central.extend_from_slice(&[0u8; 8]); // disk/attrs
            central.extend_from_slice(&[0u8; 4]); // local header offset
            central.extend_from_slice(name.as_bytes());
        }

        let mut data = b"PK\x03\x04".to_vec(); // a local header so magic matches
        data.extend_from_slice(&[0u8; 26]);
        let cd_offset = data.len() as u32;
        data.extend_from_slice(&central);

        // End of central directory record.
        data.extend_from_slice(b"PK\x05\x06");
        data.extend_from_slice(&[0u8; 4]); // this disk number + cd start disk
        data.extend_from_slice(&(names.len() as u16).to_le_bytes()); // entries this disk
        data.extend_from_slice(&(names.len() as u16).to_le_bytes()); // total entries
        data.extend_from_slice(&(central.len() as u32).to_le_bytes()); // cd size
        data.extend_from_slice(&cd_offset.to_le_bytes()); // cd offset
        data.extend_from_slice(&[0u8; 2]); // comment len
        data
    }

    #[test]
    fn supports_zip_magic() {
        assert!(supports(&ZipExtractor, b"PK\x03\x04...."));
        assert!(supports(&ZipExtractor, b"PK\x05\x06...."));
        assert!(!supports(&ZipExtractor, b"Rar!"));
    }

    #[test]
    fn identifies_docx() {
        let data = zip_with_names(&["[Content_Types].xml", "word/document.xml"]);
        let ns = run(&ZipExtractor, &data).unwrap();
        assert_eq!(ns.fields["container_kind"], "Word document (docx)".into());
        assert_eq!(ns.fields["entry_count"], Value::UInt(2));
    }

    #[test]
    fn identifies_xlsx() {
        let data = zip_with_names(&["xl/workbook.xml"]);
        let ns = run(&ZipExtractor, &data).unwrap();
        assert_eq!(ns.fields["container_kind"], "Excel workbook (xlsx)".into());
    }

    #[test]
    fn identifies_pptx() {
        let data = zip_with_names(&["ppt/presentation.xml"]);
        let ns = run(&ZipExtractor, &data).unwrap();
        assert_eq!(ns.fields["container_kind"], "PowerPoint (pptx)".into());
    }

    #[test]
    fn identifies_apk() {
        let data = zip_with_names(&["AndroidManifest.xml", "classes.dex"]);
        let ns = run(&ZipExtractor, &data).unwrap();
        assert_eq!(ns.fields["container_kind"], "Android package (apk)".into());
    }

    #[test]
    fn plain_zip_when_no_signature_entries() {
        let data = zip_with_names(&["readme.txt", "data.bin"]);
        let ns = run(&ZipExtractor, &data).unwrap();
        assert_eq!(ns.fields["container_kind"], "plain zip".into());
    }

    #[test]
    fn computes_compression_ratio() {
        let data = zip_with_names(&["a.txt"]);
        let ns = run(&ZipExtractor, &data).unwrap();
        // compressed 10 / uncompressed 20 = 0.5
        assert_eq!(ns.fields["compression_ratio"], Value::Float(0.5));
    }

    #[test]
    fn missing_eocd_errors() {
        let result = run(&ZipExtractor, b"PK\x03\x04nonsense");
        assert!(result.is_err());
    }
}
