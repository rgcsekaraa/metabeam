//! Dynamic, schema-less value tree. Extractors emit whatever they find.

use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(untagged)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    /// Rational numbers (common in EXIF). Serialized as {"num": n, "den": d, "value": f}.
    Rational {
        num: i64,
        den: i64,
        value: f64,
    },
    Text(String),
    /// Raw bytes, hex-encoded on serialization. Long payloads are truncated.
    Bytes(HexBytes),
    List(Vec<Value>),
    Map(BTreeMap<String, Value>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct HexBytes(pub Vec<u8>);

impl Serialize for HexBytes {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        const MAX: usize = 64;
        let shown = &self.0[..self.0.len().min(MAX)];
        let hex = to_hex(shown);
        if self.0.len() > MAX {
            s.serialize_str(&format!("{hex}... ({} bytes)", self.0.len()))
        } else {
            s.serialize_str(&hex)
        }
    }
}

impl Value {
    pub fn map() -> BTreeMap<String, Value> {
        BTreeMap::new()
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::Text(v.to_string())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::Text(v)
    }
}
impl From<u64> for Value {
    fn from(v: u64) -> Self {
        Value::UInt(v)
    }
}
impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::Int(v)
    }
}
impl From<u32> for Value {
    fn from(v: u32) -> Self {
        Value::UInt(v as u64)
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Float(v)
    }
}
impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}
impl From<Vec<u8>> for Value {
    fn from(v: Vec<u8>) -> Self {
        Value::Bytes(HexBytes(v))
    }
}
impl From<BTreeMap<String, Value>> for Value {
    fn from(v: BTreeMap<String, Value>) -> Self {
        Value::Map(v)
    }
}
impl From<Vec<Value>> for Value {
    fn from(v: Vec<Value>) -> Self {
        Value::List(v)
    }
}

/// One extractor's output: a named namespace ("exif", "jpeg", "file", ...)
/// containing an arbitrary tree of values.
#[derive(Debug, Clone, Serialize)]
pub struct Namespace {
    #[serde(skip)]
    pub name: &'static str,
    #[serde(flatten)]
    pub fields: BTreeMap<String, Value>,
}

impl Namespace {
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            fields: BTreeMap::new(),
        }
    }
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<Value>) -> &mut Self {
        self.fields.insert(key.into(), value.into());
        self
    }
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }
}

/// Lowercase hex encoding without per-byte allocations.
pub(crate) fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hexbytes_truncates_long_payloads() {
        let v = serde_json::to_string(&Value::Bytes(HexBytes(vec![0xAB; 100]))).unwrap();
        assert!(v.contains("(100 bytes)"));
        let v = serde_json::to_string(&Value::Bytes(HexBytes(vec![0x01, 0xFF]))).unwrap();
        assert_eq!(v, "\"01ff\"");
    }

    #[test]
    fn namespace_set_chains_and_serializes() {
        let mut ns = Namespace::new("t");
        ns.set("a", 1u64).set("b", "x");
        let json = serde_json::to_value(&ns).unwrap();
        assert_eq!(json["a"], 1);
        assert_eq!(json["b"], "x");
    }

    #[test]
    fn hexbytes_exactly_at_limit_not_truncated() {
        // 64 bytes is the boundary; it should render fully without a byte count.
        let v = serde_json::to_string(&Value::Bytes(HexBytes(vec![0x00; 64]))).unwrap();
        assert!(!v.contains("bytes)"));
        assert_eq!(v.len(), 64 * 2 + 2); // 128 hex chars plus quotes
    }

    #[test]
    fn scalar_variants_serialize_to_expected_json() {
        assert_eq!(serde_json::to_string(&Value::Null).unwrap(), "null");
        assert_eq!(serde_json::to_string(&Value::Bool(true)).unwrap(), "true");
        assert_eq!(serde_json::to_string(&Value::Int(-7)).unwrap(), "-7");
        assert_eq!(serde_json::to_string(&Value::UInt(7)).unwrap(), "7");
        assert_eq!(
            serde_json::to_string(&Value::Text("hi".into())).unwrap(),
            "\"hi\""
        );
    }

    #[test]
    fn rational_serializes_with_components() {
        let v = Value::Rational {
            num: 1,
            den: 4,
            value: 0.25,
        };
        let json = serde_json::to_value(v).unwrap();
        assert_eq!(json["num"], 1);
        assert_eq!(json["den"], 4);
        assert_eq!(json["value"], 0.25);
    }

    #[test]
    fn nested_list_and_map_serialize() {
        let mut inner = Value::map();
        inner.insert("k".into(), Value::UInt(1));
        let list = Value::List(vec![Value::Text("a".into()), Value::Map(inner)]);
        let json = serde_json::to_value(list).unwrap();
        assert_eq!(json[0], "a");
        assert_eq!(json[1]["k"], 1);
    }

    #[test]
    fn from_conversions_cover_common_types() {
        assert_eq!(Value::from(5u64), Value::UInt(5));
        assert_eq!(Value::from(5u32), Value::UInt(5));
        assert_eq!(Value::from(-5i64), Value::Int(-5));
        assert_eq!(Value::from(1.5f64), Value::Float(1.5));
        assert_eq!(Value::from(true), Value::Bool(true));
        assert_eq!(Value::from("s"), Value::Text("s".into()));
    }

    #[test]
    fn empty_namespace_reports_empty() {
        assert!(Namespace::new("x").is_empty());
        let mut ns = Namespace::new("x");
        ns.set("k", 1u64);
        assert!(!ns.is_empty());
    }
}
