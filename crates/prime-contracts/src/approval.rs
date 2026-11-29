//! Candidate purpose-bound approval metadata. An approval is not admission.
use crate::{ControlSessionBinding, PermissionFamily};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn token(v: &str) -> bool {
    !v.is_empty() && v.len() <= 1024 && !v.chars().any(char::is_control)
}
fn digest(v: &str) -> bool {
    v.len() == 64
        && v.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AssuranceKind {
    AuthenticatedSession,
    RecentReauth,
    TrustedLocalUserPresence,
    TrustedRemoteHumanApproval,
    AuthorizedAutomation,
    RecoveryAuthority,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalPurpose {
    pub candidate_id: Uuid,
    pub session: ControlSessionBinding,
    pub permission: PermissionFamily,
    pub descriptor_id: String,
    pub descriptor_version: String,
    pub bundle_generation: String,
    pub target_digest: String,
    pub request_digest: String,
    pub preflight_digest: String,
    pub consent_semantic_digest: String,
    pub policy_revision: String,
    pub security_state_version: String,
    pub required_assurance: AssuranceKind,
    pub interaction_provider_id: Uuid,
    pub issuer_id: Uuid,
    pub issuer_epoch: String,
}
impl ApprovalPurpose {
    pub fn valid_shape(&self) -> bool {
        !self.candidate_id.is_nil()
            && self.session.valid_shape()
            && !self.issuer_id.is_nil()
            && !self.interaction_provider_id.is_nil()
            && [
                &self.descriptor_id,
                &self.descriptor_version,
                &self.bundle_generation,
                &self.policy_revision,
                &self.security_state_version,
                &self.issuer_epoch,
            ]
            .iter()
            .all(|v| token(v))
            && [
                &self.target_digest,
                &self.request_digest,
                &self.preflight_digest,
                &self.consent_semantic_digest,
            ]
            .iter()
            .all(|v| digest(v))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalReceipt {
    pub challenge_id: Uuid,
    pub purpose: ApprovalPurpose,
    pub assurance: AssuranceKind,
    pub trusted_render_receipt_ref: String,
    pub trusted_input_receipt_ref: String,
    pub issuer_authentication_ref: String,
}
impl ApprovalReceipt {
    /// Only checks shape and exact typed assurance, not trusted presentation,
    /// signatures, human presence or issuer authentication.
    pub fn valid_shape(&self) -> bool {
        !self.challenge_id.is_nil()
            && self.purpose.valid_shape()
            && self.assurance == self.purpose.required_assurance
            && [
                &self.trusted_render_receipt_ref,
                &self.trusted_input_receipt_ref,
                &self.issuer_authentication_ref,
            ]
            .iter()
            .all(|v| token(v))
    }
}
