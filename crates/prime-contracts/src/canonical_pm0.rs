//! PM0 canonical JSON subset v1, independent of transport framing.
//! Typed schemas must use decimal strings for large counters. This module
//! canonicalizes data; it does not authenticate or validate business meaning.
use serde::Serialize;
use serde_json::Value;

pub const CANONICAL_PM0_SCHEMA: &str = "prime.canonical-json.v1";
const MAX_BYTES: usize = 1024 * 1024;
const MAX_NODES: usize = 16384;
const MAX_DEPTH: usize = 32;
const MAX_STRING_BYTES: usize = 65536;
const MAX_MEMBERS: usize = 4096;
const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanonicalError {
    Invalid,
    Bounds,
    Number,
    Noncanonical,
}

struct Encoder {
    output: Vec<u8>,
    nodes: usize,
}
impl Encoder {
    fn push(&mut self, b: &[u8]) -> Result<(), CanonicalError> {
        if b.len() > MAX_BYTES.saturating_sub(self.output.len()) {
            return Err(CanonicalError::Bounds);
        }
        self.output.extend_from_slice(b);
        Ok(())
    }
    fn string(&mut self, s: &str) -> Result<(), CanonicalError> {
        if s.len() > MAX_STRING_BYTES {
            return Err(CanonicalError::Bounds);
        }
        // serde_json uses JSON short escapes for BS/TAB/LF/FF/CR, lowercase
        // u00xx for other C0 controls, raw UTF-8 for all other scalar values.
        let raw = serde_json::to_vec(s).map_err(|_| CanonicalError::Invalid)?;
        self.push(&raw)
    }
    fn value(&mut self, v: &Value, depth: usize) -> Result<(), CanonicalError> {
        if depth > MAX_DEPTH || self.nodes >= MAX_NODES {
            return Err(CanonicalError::Bounds);
        }
        self.nodes += 1;
        match v {
            Value::Null => self.push(b"null"),
            Value::Bool(b) => self.push(if *b { b"true" } else { b"false" }),
            Value::Number(n) => {
                // Reject floats, including 1.0 and exponent forms. Require
                // integers representable exactly in all supported consumers.
                let i = n
                    .as_i64()
                    .filter(|n| (-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(n))
                    .ok_or(CanonicalError::Number)?;
                self.push(i.to_string().as_bytes())
            }
            Value::String(s) => self.string(s),
            Value::Array(a) => {
                if a.len() > MAX_MEMBERS {
                    return Err(CanonicalError::Bounds);
                }
                self.push(b"[")?;
                for (i, x) in a.iter().enumerate() {
                    if i != 0 {
                        self.push(b",")?;
                    }
                    self.value(x, depth + 1)?;
                }
                self.push(b"]")
            }
            Value::Object(m) => {
                if m.len() > MAX_MEMBERS {
                    return Err(CanonicalError::Bounds);
                }
                // UTF-16 code-unit ordering, not platform collation or Rust
                // UTF-8 byte order; no Unicode normalization.
                let mut keys = m.keys().collect::<Vec<_>>();
                keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
                self.push(b"{")?;
                for (i, k) in keys.into_iter().enumerate() {
                    if i != 0 {
                        self.push(b",")?;
                    }
                    self.string(k)?;
                    self.push(b":")?;
                    self.value(&m[k], depth + 1)?;
                }
                self.push(b"}")
            }
        }
    }
}

/// Canonical encoding of an already-typed value. Do not use for arbitrary
/// caller-selected Serialize implementations or unconstrained host memory.
pub fn canonical_pm0_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, CanonicalError> {
    let value = serde_json::to_value(value).map_err(|_| CanonicalError::Invalid)?;
    let mut e = Encoder {
        output: Vec::new(),
        nodes: 0,
    };
    e.value(&value, 0)?;
    Ok(e.output)
}

/// Bounded strict canonical wire form. Duplicate keys, whitespace, alternate
/// escapes/order and unsafe numeric encodings cannot survive exact comparison
/// with the unique canonical re-encoding. Typed schema checking is separate.
pub fn decode_canonical_pm0(bytes: &[u8]) -> Result<Value, CanonicalError> {
    if bytes.len() > MAX_BYTES {
        return Err(CanonicalError::Bounds);
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|_| CanonicalError::Invalid)?;
    if canonical_pm0_bytes(&value)? != bytes {
        return Err(CanonicalError::Noncanonical);
    }
    Ok(value)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_canonical_fixture() {
        let raw = include_bytes!("../../../fixtures/pm0/canonical-json-v1.json");
        let value = decode_canonical_pm0(raw).unwrap();
        assert_eq!(canonical_pm0_bytes(&value).unwrap(), raw);
        assert_eq!(value["counter"], "9007199254740993");
    }
    #[test]
    fn alternate_encodings_duplicates_and_unsafe_numbers_deny() {
        for raw in [
            br#"{"b":1,"a":2}"#.as_slice(),
            br#"{"a":1,"a":1}"#,
            br#" {"a":1}"#,
            br#"{"a":1.0}"#,
            br#"{"a":1e0}"#,
            br#"{"a":9007199254740992}"#,
            br#"{"a":-0}"#,
            br#"{"a":"\u0061"}"#,
            br#"{"a":"\ud800"}"#,
        ] {
            assert!(
                decode_canonical_pm0(raw).is_err(),
                "{:?}",
                std::str::from_utf8(raw)
            );
        }
    }
    #[test]
    fn limits_and_mutation_corpus() {
        let raw = include_bytes!("../../../fixtures/pm0/canonical-json-v1.json");
        for i in 0..raw.len() {
            let mut m = raw.to_vec();
            m[i] = 0xff;
            assert!(decode_canonical_pm0(&m).is_err());
        }
        let nested = format!("{}0{}", "[".repeat(34), "]".repeat(34));
        assert_eq!(
            decode_canonical_pm0(nested.as_bytes()),
            Err(CanonicalError::Bounds)
        );
        assert_eq!(
            decode_canonical_pm0(&vec![b' '; MAX_BYTES + 1]),
            Err(CanonicalError::Bounds)
        );
    }
}
