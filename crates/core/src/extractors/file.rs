//! Universal extractor that runs on every input: size, MIME, hashes, entropy.

use crate::extractor::{ExtractError, Extractor, Probe, Source};
use crate::value::Namespace;
use sha2::{Digest, Sha256};

pub struct FileExtractor;

impl Extractor for FileExtractor {
    fn name(&self) -> &'static str {
        "file"
    }

    fn supports(&self, _: &Probe) -> bool {
        true
    }

    fn extract(&self, src: &mut dyn Source, probe: &Probe) -> Result<Namespace, ExtractError> {
        let mut ns = Namespace::new("file");
        ns.set("size_bytes", probe.len);
        if let Some(m) = probe.mime {
            ns.set("mime_detected", m);
        }
        if let Some(e) = probe.ext {
            ns.set("extension_canonical", e);
        }

        // Single streaming pass: SHA-256 + CRC32 + byte histogram for entropy.
        let mut sha = Sha256::new();
        let mut crc = crc32fast::Hasher::new();
        let mut hist = [0u64; 256];
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            sha.update(&buf[..n]);
            crc.update(&buf[..n]);
            for &b in &buf[..n] {
                hist[b as usize] += 1;
            }
        }
        let total: u64 = hist.iter().sum();
        if total > 0 {
            let entropy: f64 = hist
                .iter()
                .filter(|&&c| c > 0)
                .map(|&c| {
                    let p = c as f64 / total as f64;
                    -p * p.log2()
                })
                .sum();
            ns.set("entropy_bits_per_byte", (entropy * 1000.0).round() / 1000.0);
        }
        ns.set("sha256", crate::value::to_hex(&sha.finalize()));
        ns.set("crc32", format!("{:08x}", crc.finalize()));
        Ok(ns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extractor::testutil::run;
    use crate::value::Value;

    #[test]
    fn supports_everything() {
        let probe = crate::extractor::testutil::probe_for(b"anything");
        assert!(FileExtractor.supports(&probe));
        let empty = crate::extractor::testutil::probe_for(b"");
        assert!(FileExtractor.supports(&empty));
    }

    #[test]
    fn reports_size() {
        let ns = run(&FileExtractor, &[0u8; 100]).unwrap();
        assert_eq!(ns.fields["size_bytes"], Value::UInt(100));
    }

    #[test]
    fn sha256_matches_known_vector() {
        // SHA-256 of "abc" is a well-known test vector.
        let ns = run(&FileExtractor, b"abc").unwrap();
        assert_eq!(
            ns.fields["sha256"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into()
        );
    }

    #[test]
    fn crc32_matches_known_vector() {
        // CRC-32 of "123456789" is the canonical check value 0xCBF43926.
        let ns = run(&FileExtractor, b"123456789").unwrap();
        assert_eq!(ns.fields["crc32"], "cbf43926".into());
    }

    #[test]
    fn entropy_of_constant_bytes_is_zero() {
        let ns = run(&FileExtractor, &[0x42u8; 4096]).unwrap();
        assert_eq!(ns.fields["entropy_bits_per_byte"], Value::Float(0.0));
    }

    #[test]
    fn entropy_of_uniform_distribution_is_eight() {
        let uniform: Vec<u8> = (0..4096u32).map(|i| (i % 256) as u8).collect();
        let ns = run(&FileExtractor, &uniform).unwrap();
        assert_eq!(ns.fields["entropy_bits_per_byte"], Value::Float(8.0));
    }

    #[test]
    fn entropy_of_two_symbols_is_one() {
        // Equal counts of two distinct bytes give exactly 1 bit/byte.
        let mut data = vec![0u8; 2048];
        data.extend(vec![1u8; 2048]);
        let ns = run(&FileExtractor, &data).unwrap();
        assert_eq!(ns.fields["entropy_bits_per_byte"], Value::Float(1.0));
    }

    #[test]
    fn empty_input_has_no_entropy_field() {
        let ns = run(&FileExtractor, b"").unwrap();
        assert_eq!(ns.fields["size_bytes"], Value::UInt(0));
        // With no bytes there is nothing to measure.
        assert!(!ns.fields.contains_key("entropy_bits_per_byte"));
    }

    #[test]
    fn detects_mime_from_magic() {
        let png = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        let ns = run(&FileExtractor, &png).unwrap();
        assert_eq!(ns.fields["mime_detected"], "image/png".into());
    }
}
