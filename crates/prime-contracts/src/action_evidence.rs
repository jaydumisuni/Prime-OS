//! PM0 candidate action evidence metadata. No generic effect executor,
//! credential, grant or commit authority is exposed by these types.
use crate::ControlSessionBinding;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn bounded(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}
fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReplayClass {
    IdempotentStateSet,
    QueryableByActionId,
    PostconditionReconciliable,
    DurableHandoffReconciliable,
    OneShotUnreconciliable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AuthorizationCutover {
    AdmissionFinal,
    SecurityFenceUntilCommit,
    ReauthorizeAtPhase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DisconnectScope {
    None,
    ManagerClient,
    CoreControlChannel,
    GraphicalSession,
    ProviderLink,
    RemoteHostLink,
    HostReboot,
    HostPower,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionAdmissionBinding {
    pub action_id: Uuid,
    pub session: ControlSessionBinding,
    pub descriptor_id: String,
    pub descriptor_version: String,
    pub bundle_generation: String,
    pub request_digest: String,
    pub target_digest: String,
    pub preflight_digest: String,
    pub consent_semantic_digest: String,
    pub world_fence_digest: String,
    pub obligation_digest: String,
    pub obligation_resolution_ref: String,
    pub closure_certificate_refs: Vec<String>,
    pub authorization_decision_ref: String,
    pub support_assessment_ref: String,
    pub evidence_reservation_ref: String,
    pub audit_reservation_ref: String,
    pub commit_guard_policy_ref: String,
    pub replay: ReplayClass,
    pub cutover: AuthorizationCutover,
    pub expected_disconnect: DisconnectScope,
}

impl ActionAdmissionBinding {
    /// Necessary structural conditions only. Core must validate each
    /// referenced receipt, the exact admission world and durable reservation.
    pub fn valid_shape(&self) -> bool {
        !self.action_id.is_nil()
            && self.session.valid_shape()
            && [
                &self.descriptor_id,
                &self.descriptor_version,
                &self.bundle_generation,
                &self.obligation_resolution_ref,
                &self.authorization_decision_ref,
                &self.support_assessment_ref,
                &self.evidence_reservation_ref,
                &self.audit_reservation_ref,
                &self.commit_guard_policy_ref,
            ]
            .iter()
            .all(|s| bounded(s))
            && [
                &self.request_digest,
                &self.target_digest,
                &self.preflight_digest,
                &self.consent_semantic_digest,
                &self.world_fence_digest,
                &self.obligation_digest,
            ]
            .iter()
            .all(|s| digest(s))
            && self.closure_certificate_refs.len() <= 128
            && self.closure_certificate_refs.iter().all(|s| bounded(s))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ActionOutcome {
    Succeeded,
    Failed,
    Partial,
    NoChange,
    Cancelled,
    UnknownFinalState,
}

/// A separately qualified no-effect conclusion, not inferred from matching state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NoEffectOutcome {
    CancelledBeforeCommit,
    NoChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EvidenceStrength {
    CoreObserved,
    ProviderAttested,
    PostconditionReconciled,
    CausalityProven,
    CurrentStateMatchesNoCausality,
    ConflictingEvidence,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualifiedEvidenceRef {
    pub record_ref: String,
    pub qualification_ref: String,
    pub strength: EvidenceStrength,
}

impl QualifiedEvidenceRef {
    pub fn valid_shape(&self) -> bool {
        bounded(&self.record_ref) && bounded(&self.qualification_ref)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum ActionJournalEvent {
    Admitted {
        binding: Box<ActionAdmissionBinding>,
    },
    Dispatched {
        action_id: Uuid,
        dispatch_ref: String,
    },
    CommitObserved {
        action_id: Uuid,
        evidence: QualifiedEvidenceRef,
    },
    ReconciliationRequired {
        action_id: Uuid,
        reason: String,
    },
    NoEffectReconciled {
        action_id: Uuid,
        outcome: NoEffectOutcome,
        evidence: QualifiedEvidenceRef,
    },
    Final {
        action_id: Uuid,
        outcome: ActionOutcome,
        evidence: QualifiedEvidenceRef,
    },
}

impl ActionJournalEvent {
    pub fn action_id(&self) -> Uuid {
        match self {
            Self::Admitted { binding } => binding.action_id,
            Self::Dispatched { action_id, .. }
            | Self::CommitObserved { action_id, .. }
            | Self::ReconciliationRequired { action_id, .. }
            | Self::NoEffectReconciled { action_id, .. }
            | Self::Final { action_id, .. } => *action_id,
        }
    }
    pub fn valid_shape(&self) -> bool {
        !self.action_id().is_nil()
            && match self {
                Self::Admitted { binding } => binding.valid_shape(),
                Self::Dispatched { dispatch_ref, .. } => bounded(dispatch_ref),
                Self::CommitObserved { evidence, .. } | Self::Final { evidence, .. } => {
                    evidence.valid_shape()
                }
                Self::NoEffectReconciled { evidence, .. } => evidence.valid_shape(),
                Self::ReconciliationRequired { reason, .. } => bounded(reason),
            }
    }
}
