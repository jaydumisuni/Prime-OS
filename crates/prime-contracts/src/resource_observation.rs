//! PM0 candidate resource observations. Reporting and aggregation are not
//! resource-control, closure or policy authority.
use crate::{ObservationEnvelope, ObservationProvenance};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn bounded(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}
fn counter(s: &str) -> Option<u64> {
    if s.is_empty()
        || s.len() > 20
        || !s.bytes().all(|b| b.is_ascii_digit())
        || (s.len() > 1 && s.starts_with('0'))
    {
        return None;
    }
    s.parse().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ResourceMetric {
    CpuTime,
    MemoryBytes,
    SwapBytes,
    StorageBytes,
    DiskReadBytes,
    DiskWriteBytes,
    NetworkRxBytes,
    NetworkTxBytes,
    GpuTime,
    GpuMemoryBytes,
    TemperatureMilliCelsius,
    PowerMicrowatts,
    EnergyMicrojoules,
    PressureStallTime,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AccountingKind {
    Host,
    Workload,
    Provider,
    Guest,
    SharedInfrastructure,
    Unattributed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountingDomain {
    pub kind: AccountingKind,
    pub domain_id: Uuid,
    pub revision: String,
    /// A qualified aggregation authority must establish a disjoint universe.
    /// This reference alone cannot prove that two samples are summable.
    pub partition_qualification_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum MetricValue {
    Unsigned {
        decimal: String,
    },
    Signed {
        decimal: String,
    },
    Ratio {
        numerator: String,
        denominator: String,
        denominator_kind: DenominatorKind,
        denominator_revision: String,
    },
    Unsupported,
    Unavailable,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DenominatorKind {
    HostCapacity,
    LogicalCpu,
    AssignedVcpuSet,
    WorkloadQuota,
    MemoryLimit,
    DeviceCapacity,
    ObservationWindow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceObservation {
    pub envelope: ObservationEnvelope,
    pub metric: ResourceMetric,
    pub domain: AccountingDomain,
    pub subject_id: Uuid,
    pub value: MetricValue,
    /// Opaque sample-window identity; separate from lifecycle revisions.
    pub sample_window: String,
}

impl ResourceObservation {
    pub fn valid_shape(&self) -> bool {
        if self.envelope.validate_shape().is_err()
            || self.domain.domain_id.is_nil()
            || self.subject_id.is_nil()
            || !bounded(&self.domain.revision)
            || !bounded(&self.sample_window)
            || self
                .domain
                .partition_qualification_ref
                .as_ref()
                .is_some_and(|r| !bounded(r))
        {
            return false;
        }
        match &self.value {
            MetricValue::Unsigned { decimal } => {
                self.metric != ResourceMetric::TemperatureMilliCelsius && counter(decimal).is_some()
            }
            MetricValue::Signed { decimal } => {
                self.metric == ResourceMetric::TemperatureMilliCelsius
                    && decimal
                        .parse::<i64>()
                        .is_ok_and(|n| n.to_string() == *decimal)
            }
            MetricValue::Ratio {
                numerator,
                denominator,
                denominator_revision,
                ..
            } => {
                counter(numerator).is_some()
                    && counter(denominator).is_some_and(|v| v > 0)
                    && bounded(denominator_revision)
                    && matches!(
                        self.metric,
                        ResourceMetric::CpuTime
                            | ResourceMetric::MemoryBytes
                            | ResourceMetric::SwapBytes
                            | ResourceMetric::StorageBytes
                            | ResourceMetric::GpuTime
                            | ResourceMetric::GpuMemoryBytes
                            | ResourceMetric::PressureStallTime
                    )
            }
            MetricValue::Unsupported | MetricValue::Unavailable | MetricValue::Unknown => true,
        }
    }

    /// Display history must break across changed denominator, sample source,
    /// accounting or authority incarnation. This does not assert freshness.
    pub fn same_history_domain(&self, next: &Self) -> bool {
        let a = &self.envelope;
        let b = &next.envelope;
        let denominator_same = match (&self.value, &next.value) {
            (
                MetricValue::Ratio {
                    denominator: a,
                    denominator_kind: ak,
                    denominator_revision: ar,
                    ..
                },
                MetricValue::Ratio {
                    denominator: b,
                    denominator_kind: bk,
                    denominator_revision: br,
                    ..
                },
            ) => a == b && ak == bk && ar == br,
            (MetricValue::Unsigned { .. }, MetricValue::Unsigned { .. })
            | (MetricValue::Signed { .. }, MetricValue::Signed { .. }) => true,
            _ => false,
        };
        self.valid_shape()
            && next.valid_shape()
            && denominator_same
            && self.metric == next.metric
            && self.subject_id == next.subject_id
            && self.domain == next.domain
            && a.host_id == b.host_id
            && a.lineage_id == b.lineage_id
            && a.generation_id == b.generation_id
            && a.boot_epoch == b.boot_epoch
            && a.core_epoch == b.core_epoch
            && a.security_epoch == b.security_epoch
            && a.source.source_id == b.source.source_id
            && a.source.source_epoch == b.source.source_epoch
            && a.source.provider_id == b.source.provider_id
            && a.source.provider_epoch == b.source.provider_epoch
            && a.revision_domain == b.revision_domain
            && a.authorized_scope == b.authorized_scope
            && a.provenance == b.provenance
            && a.provenance != ObservationProvenance::Unknown
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EnforcementStrength {
    Hard,
    ProviderEnforced,
    BestEffort,
    Advisory,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConstraintOrigin {
    DeclaredPolicy,
    BackendReadback,
    Inherited,
    RuntimeOverride,
    ProviderExternal,
    EmergencyClamp,
    Unsupported,
    Drift,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceConstraintObservation {
    pub resource: String,
    pub origin: ConstraintOrigin,
    pub authority_id: Uuid,
    pub enforcement_layer: String,
    pub revision: String,
    pub strength: EnforcementStrength,
    pub effective_readback_ref: Option<String>,
}

impl ResourceConstraintObservation {
    /// A declaration or request is not effective enforcement.
    pub fn has_effective_readback_metadata(&self) -> bool {
        self.origin == ConstraintOrigin::BackendReadback
            && !self.authority_id.is_nil()
            && [&self.resource, &self.enforcement_layer, &self.revision]
                .iter()
                .all(|s| bounded(s))
            && self.strength != EnforcementStrength::Unknown
            && self
                .effective_readback_ref
                .as_ref()
                .is_some_and(|r| bounded(r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ObservationCompleteness, ObservationFreshness, ObservationSource, OBSERVATION_SCHEMA,
    };
    fn sample() -> ResourceObservation {
        ResourceObservation {
            envelope: ObservationEnvelope {
                schema: OBSERVATION_SCHEMA.into(),
                host_id: Uuid::from_u128(1),
                lineage_id: Uuid::from_u128(2),
                generation_id: "g".into(),
                boot_epoch: "boot".into(),
                core_epoch: "core".into(),
                security_epoch: "sec".into(),
                source: ObservationSource {
                    source_id: "source".into(),
                    source_epoch: "epoch".into(),
                    provider_id: None,
                    provider_epoch: None,
                    source_sequence: None,
                    source_monotonic_ns: None,
                    local_receipt_at: None,
                },
                observed_at: "2026-11-29T00:00:00Z".into(),
                revision_domain: "cpu".into(),
                revision: "r".into(),
                authorized_scope: "scope".into(),
                completeness: ObservationCompleteness::Unknown,
                provenance: ObservationProvenance::CoreObserved,
                freshness: ObservationFreshness::Unknown,
                limitations: vec![],
            },
            metric: ResourceMetric::CpuTime,
            domain: AccountingDomain {
                kind: AccountingKind::Host,
                domain_id: Uuid::from_u128(3),
                revision: "d".into(),
                partition_qualification_ref: None,
            },
            subject_id: Uuid::from_u128(1),
            value: MetricValue::Ratio {
                numerator: "9007199254740993".into(),
                denominator: "10000000000000000".into(),
                denominator_kind: DenominatorKind::HostCapacity,
                denominator_revision: "denom".into(),
            },
            sample_window: "w".into(),
        }
    }
    #[test]
    fn exact_counters_and_denominator_are_required() {
        let mut s = sample();
        assert!(s.valid_shape());
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"9007199254740993\""));
        assert_eq!(
            serde_json::from_str::<ResourceObservation>(&json).unwrap(),
            s
        );
        s.value = MetricValue::Ratio {
            numerator: "1".into(),
            denominator: "0".into(),
            denominator_kind: DenominatorKind::LogicalCpu,
            denominator_revision: "d".into(),
        };
        assert!(!s.valid_shape());
    }
    #[test]
    fn history_breaks_on_denominator_epoch_and_accounting_domain() {
        let a = sample();
        assert!(a.same_history_domain(&a));
        let mut b = a.clone();
        b.envelope.core_epoch = "next".into();
        assert!(!a.same_history_domain(&b));
        let mut b = a.clone();
        b.domain.kind = AccountingKind::Guest;
        assert!(!a.same_history_domain(&b));
        let mut b = a.clone();
        if let MetricValue::Ratio {
            denominator_kind, ..
        } = &mut b.value
        {
            *denominator_kind = DenominatorKind::LogicalCpu;
        }
        assert!(!a.same_history_domain(&b));
        let mut b = a.clone();
        b.value = MetricValue::Unknown;
        assert!(b.valid_shape());
        assert!(!a.same_history_domain(&b));
    }
    #[test]
    fn policy_declaration_is_not_effective_readback() {
        let mut c = ResourceConstraintObservation {
            resource: "cpu".into(),
            origin: ConstraintOrigin::DeclaredPolicy,
            authority_id: Uuid::from_u128(1),
            enforcement_layer: "cgroup".into(),
            revision: "r".into(),
            strength: EnforcementStrength::Hard,
            effective_readback_ref: Some("proof".into()),
        };
        assert!(!c.has_effective_readback_metadata());
        c.origin = ConstraintOrigin::BackendReadback;
        assert!(c.has_effective_readback_metadata());
        c.effective_readback_ref = None;
        assert!(!c.has_effective_readback_metadata());
    }
}
