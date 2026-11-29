//! PM0 negotiation contract. Select an entire admitted version tuple,
//! never independently combine unsupported axes. Selection is not admission.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolVersionSet {
    pub capability: String,
    pub envelope_version: String,
    pub framing_version: String,
    pub semantic_version: String,
    pub request_schema: String,
    pub response_schema: String,
    pub evidence_schema: Option<String>,
    pub canonical_encoding: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionError {
    Invalid,
    Incompatible,
    Ambiguous,
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-_".contains(&b))
}
/// Canonical numeric major.minor, no lexical comparison or inferred
/// compatibility between different tuples.
fn version(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once('.')?;
    let part = |v: &str| -> Option<u32> {
        if v.is_empty()
            || v.len() > 10
            || !v.bytes().all(|b| b.is_ascii_digit())
            || (v.len() > 1 && v.starts_with('0'))
        {
            return None;
        }
        v.parse().ok()
    };
    let a = part(a)?;
    let b = part(b)?;
    if a == 0 {
        return None;
    }
    Some((a, b))
}
impl ProtocolVersionSet {
    pub fn valid_shape(&self) -> bool {
        identifier(&self.capability)
            && identifier(&self.request_schema)
            && identifier(&self.response_schema)
            && self.evidence_schema.as_ref().is_none_or(|s| identifier(s))
            && identifier(&self.canonical_encoding)
            && [
                &self.envelope_version,
                &self.framing_version,
                &self.semantic_version,
            ]
            .iter()
            .all(|v| version(v).is_some())
    }
}
fn valid_list(v: &[ProtocolVersionSet]) -> bool {
    !v.is_empty()
        && v.len() <= 64
        && v.iter().all(ProtocolVersionSet::valid_shape)
        && v.iter().enumerate().all(|(i, x)| !v[..i].contains(x))
}
/// An endpoint may advertise only explicitly supported complete tuples.
/// The consumer explicitly accepts complete tuples, not open-ended ranges.
/// If more than one tuple intersects, a source-owned preference order is
/// mandatory: choose the first entry in the server's ordered list.
/// The caller must authenticate both peers and bind the selection to the
/// current Core/CAB/Provider epochs before processing a request.
pub fn negotiate_pm0_versions<'a>(
    server_preference: &'a [ProtocolVersionSet],
    client_accepts: &[ProtocolVersionSet],
    capability: &str,
) -> Result<&'a ProtocolVersionSet, VersionError> {
    if !identifier(capability)
        || !valid_list(server_preference)
        || !valid_list(client_accepts)
        || server_preference.iter().any(|v| v.capability != capability)
        || client_accepts.iter().any(|v| v.capability != capability)
    {
        return Err(VersionError::Invalid);
    }
    server_preference
        .iter()
        .find(|v| client_accepts.contains(v))
        .ok_or(VersionError::Incompatible)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> ProtocolVersionSet {
        ProtocolVersionSet {
            capability: "prime.host.identity".into(),
            envelope_version: "1.0".into(),
            framing_version: "1.0".into(),
            semantic_version: "1.0".into(),
            request_schema: "prime.host.request.v1".into(),
            response_schema: "prime.host.summary.v1".into(),
            evidence_schema: None,
            canonical_encoding: "prime.canonical-json.v1".into(),
        }
    }
    #[test]
    fn exact_tuples_and_explicit_server_preference() {
        let a = fixture();
        let mut b = a.clone();
        b.semantic_version = "1.10".into();
        let list = [b.clone(), a.clone()];
        assert_eq!(
            negotiate_pm0_versions(&list, &[a.clone(), b.clone()], &a.capability),
            Ok(&list[0])
        );
        let mut mixed = a.clone();
        mixed.framing_version = "2.0".into();
        assert_eq!(
            negotiate_pm0_versions(&list, &[mixed], &a.capability),
            Err(VersionError::Incompatible)
        );
        assert_eq!(
            negotiate_pm0_versions(&list, &[a.clone(), a.clone()], &a.capability),
            Err(VersionError::Invalid)
        );
        let mut v = a.clone();
        v.semantic_version = "1.01".into();
        assert_eq!(
            negotiate_pm0_versions(&list, &[v], &a.capability),
            Err(VersionError::Invalid)
        );
    }
    #[test]
    fn schema_and_evidence_mismatch_never_fall_back() {
        let a = fixture();
        let mut b = a.clone();
        b.evidence_schema = Some("prime.evidence.v1".into());
        assert_eq!(
            negotiate_pm0_versions(&[a.clone()], &[b], &a.capability),
            Err(VersionError::Incompatible)
        );
        let mut b = a.clone();
        b.request_schema = "prime.host.request.v2".into();
        assert_eq!(
            negotiate_pm0_versions(&[a.clone()], &[b], &a.capability),
            Err(VersionError::Incompatible)
        );
    }
}
