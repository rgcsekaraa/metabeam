//! The extractor trait + registry. ALL extractors whose `supports()` matches
//! run on the input, each contributing its own namespace. Adding a format
//! never touches existing code: implement `Extractor`, register it.

use crate::value::Namespace;
use std::io::{Read, Seek};

/// What the registry knows about the input before extractors run.
pub struct Probe<'a> {
    /// MIME detected from magic bytes (None if unknown).
    pub mime: Option<&'a str>,
    /// Canonical extension for the detected type.
    pub ext: Option<&'a str>,
    /// First bytes of the file (up to 8 KiB) for cheap sniffing.
    pub head: &'a [u8],
    /// Total length in bytes.
    pub len: u64,
}

/// Anything readable + seekable: files, in-memory buffers, network bodies.
/// This is what lets the Python/Node bindings pass raw bytes.
pub trait Source: Read + Seek {}
impl<T: Read + Seek> Source for T {}

pub trait Extractor: Sync + Send {
    /// Namespace name this extractor writes to, e.g. "exif" or "jpeg".
    fn name(&self) -> &'static str;
    /// Cheap check against the probe. Multiple extractors may match.
    fn supports(&self, probe: &Probe) -> bool;
    /// Extract all available fields. A returned error is recorded against
    /// this extractor and does not abort the other extractors.
    fn extract(&self, src: &mut dyn Source, probe: &Probe) -> Result<Namespace, ExtractError>;
}

/// Structured extraction errors. `Malformed` carries the format name so a
/// report with multiple failed extractors stays diagnosable.
#[derive(Debug, thiserror::Error)]
pub enum ExtractError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("malformed {format}: {detail}")]
    Malformed {
        format: &'static str,
        detail: String,
    },
    #[error("{0}")]
    Parser(String),
}

impl ExtractError {
    pub fn malformed(format: &'static str, detail: impl Into<String>) -> Self {
        Self::Malformed {
            format,
            detail: detail.into(),
        }
    }
}

pub struct Registry {
    extractors: Vec<Box<dyn Extractor>>,
}

impl Registry {
    pub fn empty() -> Self {
        Self {
            extractors: Vec::new(),
        }
    }

    /// Registry with all built-in extractors.
    pub fn with_defaults() -> Self {
        let mut r = Self::empty();
        r.register(Box::new(crate::extractors::file::FileExtractor));
        r.register(Box::new(crate::extractors::jpeg::JpegExtractor));
        r.register(Box::new(crate::extractors::png::PngExtractor));
        r.register(Box::new(crate::extractors::gif::GifExtractor));
        r.register(Box::new(crate::extractors::bmp::BmpExtractor));
        r.register(Box::new(crate::extractors::bmp::RiffExtractor));
        r.register(Box::new(crate::extractors::exif::ExifExtractor));
        r.register(Box::new(crate::extractors::id3::Id3Extractor));
        r.register(Box::new(crate::extractors::media::Mp4Extractor));
        r.register(Box::new(crate::extractors::media::ElfExtractor));
        r.register(Box::new(crate::extractors::document::PdfExtractor));
        r.register(Box::new(crate::extractors::document::GzipExtractor));
        r.register(Box::new(crate::extractors::ziplike::ZipExtractor));
        r
    }

    pub fn register(&mut self, e: Box<dyn Extractor>) {
        self.extractors.push(e);
    }

    /// Run every matching extractor. Returns (namespaces, per-extractor errors).
    pub fn run(&self, src: &mut dyn Source, len: u64) -> (Vec<Namespace>, Vec<(String, String)>) {
        use std::io::SeekFrom;

        let mut head = vec![0u8; 8192.min(len as usize)];
        let _ = src.seek(SeekFrom::Start(0));
        let n = src.read(&mut head).unwrap_or(0);
        head.truncate(n);

        let kind = infer::get(&head);
        let probe = Probe {
            mime: kind.map(|k| k.mime_type()),
            ext: kind.map(|k| k.extension()),
            head: &head,
            len,
        };

        let mut out = Vec::new();
        let mut errors = Vec::new();
        for ex in &self.extractors {
            if !ex.supports(&probe) {
                continue;
            }
            let _ = src.seek(SeekFrom::Start(0));
            match ex.extract(src, &probe) {
                Ok(ns) if !ns.is_empty() => out.push(ns),
                Ok(_) => {}
                Err(e) => errors.push((ex.name().to_string(), e.to_string())),
            }
        }
        (out, errors)
    }
}

/// Test helpers shared by the per-extractor unit tests. Building a `Probe` and
/// running an extractor over a byte slice is common to nearly every test, so it
/// lives here rather than being duplicated in each module.
#[cfg(test)]
pub(crate) mod testutil {
    use super::*;
    use std::io::Cursor;

    /// Construct a `Probe` from bytes, mirroring what the registry does: it
    /// runs magic-byte detection so `mime` and `ext` are populated the same way
    /// they would be at runtime.
    pub fn probe_for(data: &[u8]) -> Probe<'_> {
        let kind = infer::get(data);
        Probe {
            mime: kind.map(|k| k.mime_type()),
            ext: kind.map(|k| k.extension()),
            head: data,
            len: data.len() as u64,
        }
    }

    /// Run a single extractor over a byte slice and return its namespace.
    pub fn run<E: Extractor>(extractor: &E, data: &[u8]) -> Result<Namespace, ExtractError> {
        let probe = probe_for(data);
        let mut cursor = Cursor::new(data.to_vec());
        extractor.extract(&mut cursor, &probe)
    }

    /// Assert an extractor reports it supports the given bytes.
    pub fn supports<E: Extractor>(extractor: &E, data: &[u8]) -> bool {
        extractor.supports(&probe_for(data))
    }
}

#[cfg(test)]
mod registry_tests {
    use super::*;
    use crate::value::Namespace;
    use std::io::Cursor;

    /// A stub extractor that always matches and records a field.
    struct AlwaysOk(&'static str);
    impl Extractor for AlwaysOk {
        fn name(&self) -> &'static str {
            self.0
        }
        fn supports(&self, _: &Probe) -> bool {
            true
        }
        fn extract(&self, _: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
            let mut ns = Namespace::new(self.0);
            ns.set("ran", true);
            Ok(ns)
        }
    }

    /// A stub that matches but always fails.
    struct AlwaysErr(&'static str);
    impl Extractor for AlwaysErr {
        fn name(&self) -> &'static str {
            self.0
        }
        fn supports(&self, _: &Probe) -> bool {
            true
        }
        fn extract(&self, _: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
            Err(ExtractError::Parser("boom".into()))
        }
    }

    /// A stub that never matches.
    struct NeverMatches;
    impl Extractor for NeverMatches {
        fn name(&self) -> &'static str {
            "never"
        }
        fn supports(&self, _: &Probe) -> bool {
            false
        }
        fn extract(&self, _: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
            unreachable!("never matches, so extract must not be called")
        }
    }

    fn run_registry(reg: &Registry, data: &[u8]) -> (Vec<Namespace>, Vec<(String, String)>) {
        let mut cursor = Cursor::new(data.to_vec());
        reg.run(&mut cursor, data.len() as u64)
    }

    #[test]
    fn all_matching_extractors_contribute() {
        let mut reg = Registry::empty();
        reg.register(Box::new(AlwaysOk("one")));
        reg.register(Box::new(AlwaysOk("two")));
        let (namespaces, errors) = run_registry(&reg, b"data");
        assert_eq!(namespaces.len(), 2);
        assert!(errors.is_empty());
    }

    #[test]
    fn a_failing_extractor_does_not_stop_others() {
        let mut reg = Registry::empty();
        reg.register(Box::new(AlwaysErr("bad")));
        reg.register(Box::new(AlwaysOk("good")));
        let (namespaces, errors) = run_registry(&reg, b"data");
        // The good extractor still ran.
        assert_eq!(namespaces.len(), 1);
        assert_eq!(namespaces[0].name, "good");
        // The failure was recorded against its name.
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].0, "bad");
    }

    #[test]
    fn non_matching_extractors_are_skipped() {
        let mut reg = Registry::empty();
        reg.register(Box::new(NeverMatches));
        reg.register(Box::new(AlwaysOk("yes")));
        let (namespaces, _) = run_registry(&reg, b"data");
        assert_eq!(namespaces.len(), 1);
        assert_eq!(namespaces[0].name, "yes");
    }

    #[test]
    fn empty_namespaces_are_dropped() {
        struct EmptyNs;
        impl Extractor for EmptyNs {
            fn name(&self) -> &'static str {
                "empty"
            }
            fn supports(&self, _: &Probe) -> bool {
                true
            }
            fn extract(&self, _: &mut dyn Source, _: &Probe) -> Result<Namespace, ExtractError> {
                Ok(Namespace::new("empty")) // contributes nothing
            }
        }
        let mut reg = Registry::empty();
        reg.register(Box::new(EmptyNs));
        let (namespaces, errors) = run_registry(&reg, b"data");
        assert!(namespaces.is_empty());
        assert!(errors.is_empty());
    }

    #[test]
    fn default_registry_handles_empty_input() {
        let reg = Registry::with_defaults();
        let (namespaces, _errors) = run_registry(&reg, b"");
        // The file extractor matches everything, so at least it contributes.
        assert!(namespaces.iter().any(|ns| ns.name == "file"));
    }
}
