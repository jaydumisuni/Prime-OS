//! Candidate PM0 receive-side projection sequencing. No IPC, authorization,
//! source attestation or producer-side snapshot atomicity is implied.
use crate::ObservationEnvelope;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const PROJECTION_SCHEMA: &str = "prime.projection-frame.v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionBinding {
    pub instance_id: Uuid,
    pub disclosure_context: Uuid,
    pub query_revision: String,
    pub envelope: ObservationEnvelope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum ProjectionOperation {
    Upsert { object_id: String },
    Retract { object_id: String },
    Heartbeat,
    Reset,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionFrame {
    pub schema: String,
    pub binding: ProjectionBinding,
    /// Canonical decimal u64, never a JSON number.
    pub sequence: String,
    pub operation: ProjectionOperation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionOutcome {
    Apply,
    IgnoreOtherInstance,
    ResyncRequired,
    Terminal,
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
fn id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}

impl ProjectionBinding {
    fn shape(&self) -> bool {
        !self.instance_id.is_nil()
            && !self.disclosure_context.is_nil()
            && id(&self.query_revision)
            && self.envelope.validate_shape().is_ok()
    }
    // Source time, observed revision and sample metadata can evolve within
    // one projection; identity, authorization context and domain cannot.
    fn same_domain(&self, b: &Self) -> bool {
        let a = &self.envelope;
        let e = &b.envelope;
        self.instance_id == b.instance_id
            && self.disclosure_context == b.disclosure_context
            && self.query_revision == b.query_revision
            && a.schema == e.schema
            && a.host_id == e.host_id
            && a.lineage_id == e.lineage_id
            && a.generation_id == e.generation_id
            && a.boot_epoch == e.boot_epoch
            && a.core_epoch == e.core_epoch
            && a.security_epoch == e.security_epoch
            && a.source.source_id == e.source.source_id
            && a.source.source_epoch == e.source.source_epoch
            && a.source.provider_id == e.source.provider_id
            && a.source.provider_epoch == e.source.provider_epoch
            && a.revision_domain == e.revision_domain
            && a.authorized_scope == e.authorized_scope
    }
}

/// One receive-side instance. Trusted transport must establish snapshot and
/// continuation atomically, bind the disclosure context and supply expiry.
/// This state machine cannot prove those upstream properties.
pub struct ProjectionReceiver {
    binding: ProjectionBinding,
    last_sequence: u64,
    expiry_tick: u64,
    last_tick: u64,
    terminal: bool,
}

impl ProjectionReceiver {
    pub fn from_snapshot(
        binding: ProjectionBinding,
        sequence: &str,
        now_tick: u64,
        expiry_tick: u64,
    ) -> Option<Self> {
        let last_sequence = counter(sequence)?;
        if !binding.shape() || now_tick >= expiry_tick || last_sequence == u64::MAX {
            return None;
        }
        Some(Self {
            binding,
            last_sequence,
            expiry_tick,
            last_tick: now_tick,
            terminal: false,
        })
    }

    pub fn invalidate(&mut self) {
        self.terminal = true;
    }

    pub fn accept(&mut self, frame: &ProjectionFrame, now_tick: u64) -> ProjectionOutcome {
        if self.terminal {
            return ProjectionOutcome::Terminal;
        }
        if now_tick < self.last_tick || now_tick >= self.expiry_tick {
            self.invalidate();
            return ProjectionOutcome::ResyncRequired;
        }
        self.last_tick = now_tick;
        if frame.binding.instance_id != self.binding.instance_id {
            return ProjectionOutcome::IgnoreOtherInstance;
        }
        let valid_op = match &frame.operation {
            ProjectionOperation::Upsert { object_id }
            | ProjectionOperation::Retract { object_id } => id(object_id),
            ProjectionOperation::Heartbeat => true,
            ProjectionOperation::Reset => false,
        };
        let sequence = counter(&frame.sequence);
        if frame.schema != PROJECTION_SCHEMA
            || !frame.binding.shape()
            || !self.binding.same_domain(&frame.binding)
            || sequence.is_none()
            || sequence != self.last_sequence.checked_add(1)
            || sequence == Some(u64::MAX)
            || !valid_op
        {
            self.invalidate();
            return ProjectionOutcome::ResyncRequired;
        }
        self.last_sequence = sequence.expect("validated sequence");
        ProjectionOutcome::Apply
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ObservationCompleteness, ObservationFreshness, ObservationProvenance, ObservationSource,
        OBSERVATION_SCHEMA,
    };
    fn binding() -> ProjectionBinding {
        ProjectionBinding {
            instance_id: Uuid::from_u128(3),
            disclosure_context: Uuid::from_u128(4),
            query_revision: "query-1".into(),
            envelope: ObservationEnvelope {
                schema: OBSERVATION_SCHEMA.into(),
                host_id: Uuid::from_u128(1),
                lineage_id: Uuid::from_u128(2),
                generation_id: "generation".into(),
                boot_epoch: "boot".into(),
                core_epoch: "core".into(),
                security_epoch: "security".into(),
                source: ObservationSource {
                    source_id: "core".into(),
                    source_epoch: "source".into(),
                    provider_id: None,
                    provider_epoch: None,
                    source_sequence: None,
                    source_monotonic_ns: None,
                    local_receipt_at: None,
                },
                observed_at: "2026-11-29T00:00:00Z".into(),
                revision_domain: "process".into(),
                revision: "snapshot".into(),
                authorized_scope: "fixture".into(),
                completeness: ObservationCompleteness::Unknown,
                provenance: ObservationProvenance::Unknown,
                freshness: ObservationFreshness::Unknown,
                limitations: vec![],
            },
        }
    }
    fn receiver() -> ProjectionReceiver {
        ProjectionReceiver::from_snapshot(binding(), "9007199254740992", 1, 100).unwrap()
    }
    fn frame() -> ProjectionFrame {
        ProjectionFrame {
            schema: PROJECTION_SCHEMA.into(),
            binding: binding(),
            sequence: "9007199254740993".into(),
            operation: ProjectionOperation::Upsert {
                object_id: "p".into(),
            },
        }
    }
    #[test]
    fn exact_continuation_and_retract() {
        let mut r = receiver();
        let mut f = frame();
        f.binding.envelope.revision = "next".into();
        assert_eq!(r.accept(&f, 2), ProjectionOutcome::Apply);
        f.sequence = "9007199254740994".into();
        f.operation = ProjectionOperation::Retract {
            object_id: "p".into(),
        };
        assert_eq!(r.accept(&f, 3), ProjectionOutcome::Apply);
    }
    #[test]
    fn gap_or_replay_requires_new_snapshot() {
        for seq in [
            "9007199254740992",
            "9007199254740994",
            "01",
            "18446744073709551616",
        ] {
            let mut r = receiver();
            let mut f = frame();
            f.sequence = seq.into();
            assert_eq!(r.accept(&f, 2), ProjectionOutcome::ResyncRequired);
            assert_eq!(r.accept(&frame(), 3), ProjectionOutcome::Terminal);
        }
    }
    #[test]
    fn old_instance_does_not_advance_cursor() {
        let mut r = receiver();
        let mut f = frame();
        f.binding.instance_id = Uuid::from_u128(99);
        assert_eq!(r.accept(&f, 2), ProjectionOutcome::IgnoreOtherInstance);
        assert_eq!(r.accept(&frame(), 3), ProjectionOutcome::Apply);
    }
    #[test]
    fn domain_changes_and_reset_fail_closed() {
        let mut frames = vec![frame(), frame(), frame(), frame(), frame()];
        frames[0].binding.envelope.core_epoch = "new".into();
        frames[1].binding.disclosure_context = Uuid::from_u128(77);
        frames[2].binding.envelope.authorized_scope = "other".into();
        frames[3].operation = ProjectionOperation::Reset;
        frames[4].binding.envelope.host_id = Uuid::from_u128(99);
        for f in frames {
            assert_eq!(receiver().accept(&f, 2), ProjectionOutcome::ResyncRequired);
        }
    }
    #[test]
    fn expiry_rollback_and_invalidation_are_terminal() {
        assert_eq!(
            receiver().accept(&frame(), 100),
            ProjectionOutcome::ResyncRequired
        );
        assert_eq!(
            receiver().accept(&frame(), 0),
            ProjectionOutcome::ResyncRequired
        );
        let mut r = receiver();
        r.invalidate();
        assert_eq!(r.accept(&frame(), 2), ProjectionOutcome::Terminal);
        assert!(
            ProjectionReceiver::from_snapshot(binding(), "18446744073709551615", 1, 100).is_none()
        );
    }
    #[test]
    fn unknown_operation_and_extra_wire_fields_are_rejected() {
        let mut v = serde_json::to_value(frame()).unwrap();
        v["operation"]["kind"] = "UNKNOWN".into();
        assert!(serde_json::from_value::<ProjectionFrame>(v).is_err());
        let mut v = serde_json::to_value(frame()).unwrap();
        v["unrecognized"] = true.into();
        assert!(serde_json::from_value::<ProjectionFrame>(v).is_err());
    }
}
