//! Candidate PM0 observation metadata. This is not an authorization or
//! mutation receipt, and does not establish that any source is trustworthy.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const OBSERVATION_SCHEMA: &str = "prime.observation-envelope.v1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ObservationCompleteness {
    CompleteForAuthorizedScope,
    Filtered,
    PartiallyUnavailable,
    Truncated,
    ProviderDegraded,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ObservationProvenance {
    CoreObserved,
    ProviderObserved,
    ProviderAttested,
    Derived,
    Estimated,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ObservationFreshness {
    Current,
    Stale,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ObservationSource {
    pub source_id: String,
    pub source_epoch: String,
    pub provider_id: Option<String>,
    pub provider_epoch: Option<String>,
    /// Decimal string: no JavaScript numeric rounding above 2^53.
    pub source_sequence: Option<String>,
    pub source_monotonic_ns: Option<String>,
    pub local_receipt_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ObservationEnvelope {
    pub schema: String,
    pub host_id: Uuid,
    pub lineage_id: Uuid,
    pub generation_id: String,
    pub boot_epoch: String,
    pub core_epoch: String,
    pub security_epoch: String,
    pub source: ObservationSource,
    pub observed_at: String,
    pub revision_domain: String,
    pub revision: String,
    pub authorized_scope: String,
    pub completeness: ObservationCompleteness,
    pub provenance: ObservationProvenance,
    pub freshness: ObservationFreshness,
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationShapeError {
    UnsupportedSchema,
    EmptyIdentity,
    InvalidProviderPair,
    MissingReceipt,
    InvalidCounter,
    InvalidBounds,
}

fn bounded(value: &str) -> bool {
    !value.is_empty() && value.len() <= 1024 && !value.chars().any(char::is_control)
}

fn decimal_counter(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|b| b.is_ascii_digit())
        && (value == "0" || !value.starts_with('0'))
        && value.parse::<u64>().is_ok()
}

impl ObservationEnvelope {
    /// Structural checking only. Does not authenticate, check timestamp
    /// semantics, prove completeness/freshness, or authorize disclosure.
    pub fn validate_shape(&self) -> Result<(), ObservationShapeError> {
        if self.schema != OBSERVATION_SCHEMA {
            return Err(ObservationShapeError::UnsupportedSchema);
        }
        if self.host_id.is_nil() || self.lineage_id.is_nil() {
            return Err(ObservationShapeError::EmptyIdentity);
        }
        let required = [
            &self.generation_id,
            &self.boot_epoch,
            &self.core_epoch,
            &self.security_epoch,
            &self.source.source_id,
            &self.source.source_epoch,
            &self.observed_at,
            &self.revision_domain,
            &self.revision,
            &self.authorized_scope,
        ];
        if required.iter().any(|s| !bounded(s)) {
            return Err(ObservationShapeError::InvalidBounds);
        }
        let s = &self.source;
        if s.provider_id.is_some() != s.provider_epoch.is_some() {
            return Err(ObservationShapeError::InvalidProviderPair);
        }
        if s.provider_id.is_some() && s.local_receipt_at.is_none() {
            return Err(ObservationShapeError::MissingReceipt);
        }
        if [&s.provider_id, &s.provider_epoch, &s.local_receipt_at]
            .into_iter()
            .flatten()
            .any(|v| !bounded(v))
            || self.limitations.len() > 128
            || self.limitations.iter().any(|v| !bounded(v))
        {
            return Err(ObservationShapeError::InvalidBounds);
        }
        if [&s.source_sequence, &s.source_monotonic_ns]
            .into_iter()
            .flatten()
            .any(|v| !decimal_counter(v))
        {
            return Err(ObservationShapeError::InvalidCounter);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> ObservationEnvelope {
        ObservationEnvelope {
            schema: OBSERVATION_SCHEMA.into(),
            host_id: Uuid::from_u128(1),
            lineage_id: Uuid::from_u128(2),
            generation_id: "fixture-generation".into(),
            boot_epoch: "boot".into(),
            core_epoch: "core".into(),
            security_epoch: "security".into(),
            source: ObservationSource {
                source_id: "fixture".into(),
                source_epoch: "epoch".into(),
                provider_id: None,
                provider_epoch: None,
                source_sequence: Some("9007199254740993".into()),
                source_monotonic_ns: None,
                local_receipt_at: None,
            },
            observed_at: "2026-11-29T00:00:00Z".into(),
            revision_domain: "workload".into(),
            revision: "opaque".into(),
            authorized_scope: "fixture-scope".into(),
            completeness: ObservationCompleteness::Unknown,
            provenance: ObservationProvenance::Unknown,
            freshness: ObservationFreshness::Unknown,
            limitations: vec![],
        }
    }

    #[test]
    fn lossless_counter_and_unknown_roundtrip() {
        let e = fixture();
        assert_eq!(e.validate_shape(), Ok(()));
        let json = serde_json::to_value(&e).unwrap();
        assert_eq!(json["source"]["source_sequence"], "9007199254740993");
        assert_eq!(
            serde_json::from_value::<ObservationEnvelope>(json).unwrap(),
            e
        );
    }

    #[test]
    fn rejects_invalid_counters() {
        for counter in ["", "-1", "+1", "01", "18446744073709551616", "1.5"] {
            let mut e = fixture();
            e.source.source_sequence = Some(counter.into());
            assert_eq!(
                e.validate_shape(),
                Err(ObservationShapeError::InvalidCounter)
            );
        }
    }

    #[test]
    fn provider_requires_epoch_and_local_receipt() {
        let mut e = fixture();
        e.source.provider_id = Some("p".into());
        assert_eq!(
            e.validate_shape(),
            Err(ObservationShapeError::InvalidProviderPair)
        );
        e.source.provider_epoch = Some("p-epoch".into());
        assert_eq!(
            e.validate_shape(),
            Err(ObservationShapeError::MissingReceipt)
        );
        e.source.local_receipt_at = Some("2026-11-29T00:00:01Z".into());
        assert_eq!(e.validate_shape(), Ok(()));
    }

    #[test]
    fn rejects_unknown_version_and_unbounded_metadata() {
        let mut e = fixture();
        e.schema = "future".into();
        assert_eq!(
            e.validate_shape(),
            Err(ObservationShapeError::UnsupportedSchema)
        );
        e.schema = OBSERVATION_SCHEMA.into();
        e.limitations = vec!["x".into(); 129];
        assert_eq!(
            e.validate_shape(),
            Err(ObservationShapeError::InvalidBounds)
        );
    }

    #[test]
    fn rejects_nil_host_and_empty_scope() {
        let mut e = fixture();
        e.host_id = Uuid::nil();
        assert_eq!(
            e.validate_shape(),
            Err(ObservationShapeError::EmptyIdentity)
        );
        e = fixture();
        e.authorized_scope.clear();
        assert_eq!(
            e.validate_shape(),
            Err(ObservationShapeError::InvalidBounds)
        );
    }
}
