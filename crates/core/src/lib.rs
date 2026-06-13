//! metabeam-core: point it at any file and read everything inside.
//!
//! Dynamic, extensible metadata extraction for any file type.
//!
//! - `Value`: a schema-less tree that extractors emit fields into
//! - `Extractor` trait + `Registry`: all matching extractors run, each
//!   contributing a namespace ("file", "exif", "jpeg", "zip", ...)
//! - Sources are `Read + Seek`, so bindings can pass files OR raw bytes

pub mod extractor;
pub mod extractors;
pub mod value;

pub use extractor::{ExtractError, Extractor, Probe, Registry, Source};
pub use value::{Namespace, Value};

use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize)]
pub struct Report {
    #[serde(flatten)]
    pub namespaces: BTreeMap<String, BTreeMap<String, Value>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ReportError>,
}

#[derive(Serialize)]
pub struct ReportError {
    pub extractor: String,
    pub message: String,
}

/// One-call API: run the default registry over any Read+Seek source.
pub fn parse(src: &mut dyn Source, len: u64) -> Report {
    parse_with(&Registry::with_defaults(), src, len)
}

pub fn parse_with(registry: &Registry, src: &mut dyn Source, len: u64) -> Report {
    let (namespaces, errors) = registry.run(src, len);
    Report {
        namespaces: namespaces
            .into_iter()
            .map(|ns| (ns.name.to_string(), ns.fields))
            .collect(),
        errors: errors
            .into_iter()
            .map(|(extractor, message)| ReportError { extractor, message })
            .collect(),
    }
}

/// Convenience for file paths (adds filesystem metadata to the "file" namespace).
pub fn parse_path(path: &std::path::Path) -> std::io::Result<Report> {
    let f = std::fs::File::open(path)?;
    let meta = f.metadata()?;
    let mut src = std::io::BufReader::new(f);
    let mut report = parse(&mut src, meta.len());

    let file_ns = report.namespaces.entry("file".into()).or_default();
    file_ns.insert(
        "name".into(),
        Value::Text(
            path.file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ),
    );
    if let Some(ext) = path.extension() {
        file_ns.insert(
            "extension_claimed".into(),
            Value::Text(ext.to_string_lossy().into_owned()),
        );
    }
    for (key, time) in [("modified", meta.modified()), ("created", meta.created())] {
        if let Ok(t) = time {
            if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
                file_ns.insert(format!("{key}_unix"), Value::UInt(d.as_secs()));
            }
        }
    }
    Ok(report)
}
