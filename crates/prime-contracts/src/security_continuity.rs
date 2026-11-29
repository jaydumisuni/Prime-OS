//! Candidate rollback-aware metadata and conservative recovery rules.
//! A trusted non-restorable anchor and authenticated custody are prerequisites;
//! no self-reported local record can establish security continuity.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const SECURITY_STATE_SCHEMA: &str = "prime.security-state-version.v1";
fn token(v: &str) -> bool {
    !v.is_empty() && v.len() <= 1024 && !v.chars().any(char::is_control)
}
fn digest(v: &str) -> bool {
    v.len() == 64
        && v.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn counter(v: &str) -> Option<u64> {
    if v.is_empty()
        || v.len() > 20
        || !v.bytes().all(|b| b.is_ascii_digit())
        || (v.len() > 1 && v.starts_with('0'))
    {
        return None;
    }
    v.parse().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AnchorClass {
    HardwareMonotonic,
    ExternalEnrollmentLedger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecurityStateVersion {
    pub schema: String,
    pub host_id: Uuid,
    pub lineage_id: Uuid,
    pub anchor_id: Uuid,
    pub anchor_class: AnchorClass,
    pub anchor_incarnation: String,
    pub security_epoch: String,
    pub commit_index: String,
    pub commit_id: Uuid,
    pub authenticated_state_root: String,
    pub predecessor_root: Option<String>,
    pub signing_key_epoch: String,
}
impl SecurityStateVersion {
    pub fn valid_shape(&self) -> bool {
        self.schema == SECURITY_STATE_SCHEMA
            && !self.host_id.is_nil()
            && !self.lineage_id.is_nil()
            && !self.anchor_id.is_nil()
            && !self.commit_id.is_nil()
            && [
                &self.anchor_incarnation,
                &self.security_epoch,
                &self.signing_key_epoch,
            ]
            .iter()
            .all(|v| token(v))
            && digest(&self.authenticated_state_root)
            && counter(&self.commit_index).is_some_and(|n| {
                if n == 0 {
                    self.predecessor_root.is_none()
                } else {
                    self.predecessor_root.as_ref().is_some_and(|v| digest(v))
                }
            })
    }
    fn same_domain(&self, b: &Self) -> bool {
        self.schema == b.schema
            && self.host_id == b.host_id
            && self.lineage_id == b.lineage_id
            && self.anchor_id == b.anchor_id
            && self.anchor_class == b.anchor_class
            && self.anchor_incarnation == b.anchor_incarnation
            && self.security_epoch == b.security_epoch
            && self.signing_key_epoch == b.signing_key_epoch
    }
    /// Normal one-step advancement only. Re-enrollment, anchor replacement
    /// and key-epoch changes require separate, qualified migration protocols.
    pub fn is_successor_of(&self, previous: &Self) -> bool {
        self.valid_shape()
            && previous.valid_shape()
            && self.same_domain(previous)
            && counter(&previous.commit_index).and_then(|v| v.checked_add(1))
                == counter(&self.commit_index)
            && self.commit_id != previous.commit_id
            && self.predecessor_root.as_deref() == Some(previous.authenticated_state_root.as_str())
    }
}

/// The issuer must supply a mechanically authenticated, current anchor
/// observation from a qualified non-restorable authority. This structure
/// is metadata, not a proof by virtue of its presence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnchorObservation {
    pub version: SecurityStateVersion,
    pub authority_qualification_ref: String,
    pub authentication_receipt_ref: String,
    pub fresh_challenge_id: Uuid,
}
impl AnchorObservation {
    pub fn valid_shape(&self) -> bool {
        self.version.valid_shape()
            && token(&self.authority_qualification_ref)
            && token(&self.authentication_receipt_ref)
            && !self.fresh_challenge_id.is_nil()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryDisposition {
    /// Exact record match, eligible for further authority verification only.
    ExactMatch,
    /// Durable candidate exists but anchor still names the old commitment.
    PreparedNotAnchored,
    /// Anchor names the valid staged successor. Finish durable promotion
    /// before allowing any current action or disclosure.
    PromotePrepared,
    /// Anchor ahead of local state, no matching successor evidence.
    RollbackOrLostEvidence,
    /// Anchor missing/contradictory, invalid metadata or unknown continuity.
    Unverifiable,
}

/// Pure recovery classification. Caller must first establish trusted source,
/// signature/custody, freshness, single-writer fence and independent anchor
/// qualification. None of the results is an authorization decision.
pub fn classify_security_recovery(
    committed: &SecurityStateVersion,
    prepared: Option<&SecurityStateVersion>,
    observed: Option<&AnchorObservation>,
    expected_challenge: Uuid,
) -> RecoveryDisposition {
    use RecoveryDisposition::*;
    let Some(anchor) = observed else {
        return Unverifiable;
    };
    if expected_challenge.is_nil()
        || !committed.valid_shape()
        || !anchor.valid_shape()
        || anchor.fresh_challenge_id != expected_challenge
        || !committed.same_domain(&anchor.version)
    {
        return Unverifiable;
    }
    if prepared.is_some_and(|p| !p.is_successor_of(committed)) {
        return Unverifiable;
    }
    if anchor.version == *committed {
        return if prepared.is_some() {
            PreparedNotAnchored
        } else {
            ExactMatch
        };
    }
    if prepared.is_some_and(|p| *p == anchor.version) {
        return PromotePrepared;
    }
    if counter(&anchor.version.commit_index) > counter(&committed.commit_index) {
        return RollbackOrLostEvidence;
    }
    Unverifiable
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EvidenceDurabilityClass {
    Session,
    CoreRestart,
    HostReboot,
    RollbackAwareAudit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RollbackAwareEvidenceEnvelope {
    pub evidence_id: Uuid,
    pub action_id: Uuid,
    pub canonical_record_digest: String,
    pub durability: EvidenceDurabilityClass,
    pub security_state: SecurityStateVersion,
    pub integrity_algorithm: String,
    pub signer_key_epoch: String,
    pub authentication_receipt_ref: String,
    pub anchor_commit_receipt_ref: String,
}
impl RollbackAwareEvidenceEnvelope {
    /// This is a versioned evidence schema, not signature or anchor proof.
    pub fn valid_shape(&self) -> bool {
        !self.evidence_id.is_nil()
            && !self.action_id.is_nil()
            && digest(&self.canonical_record_digest)
            && self.durability == EvidenceDurabilityClass::RollbackAwareAudit
            && self.security_state.valid_shape()
            && token(&self.integrity_algorithm)
            && token(&self.signer_key_epoch)
            && token(&self.authentication_receipt_ref)
            && token(&self.anchor_commit_receipt_ref)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn root() -> SecurityStateVersion {
        SecurityStateVersion {
            schema: SECURITY_STATE_SCHEMA.into(),
            host_id: Uuid::from_u128(1),
            lineage_id: Uuid::from_u128(2),
            anchor_id: Uuid::from_u128(3),
            anchor_class: AnchorClass::ExternalEnrollmentLedger,
            anchor_incarnation: "anchor".into(),
            security_epoch: "epoch".into(),
            commit_index: "9007199254740993".into(),
            commit_id: Uuid::from_u128(4),
            authenticated_state_root: "a".repeat(64),
            predecessor_root: Some("b".repeat(64)),
            signing_key_epoch: "key".into(),
        }
    }
    fn successor(a: &SecurityStateVersion) -> SecurityStateVersion {
        let mut n = a.clone();
        n.commit_index = (counter(&a.commit_index).unwrap() + 1).to_string();
        n.commit_id = Uuid::from_u128(5);
        n.predecessor_root = Some(a.authenticated_state_root.clone());
        n.authenticated_state_root = "c".repeat(64);
        n
    }
    fn observed(v: SecurityStateVersion) -> AnchorObservation {
        AnchorObservation {
            version: v,
            authority_qualification_ref: "fixture".into(),
            authentication_receipt_ref: "fixture".into(),
            fresh_challenge_id: Uuid::from_u128(6),
        }
    }
    #[test]
    fn crash_boundary_classification_preserves_exact_commit_and_never_redispatches() {
        let a = root();
        let b = successor(&a);
        let before = observed(a.clone());
        let after = observed(b.clone());
        let q = before.fresh_challenge_id;
        assert_eq!(
            classify_security_recovery(&a, None, Some(&before), q),
            RecoveryDisposition::ExactMatch
        );
        assert_eq!(
            classify_security_recovery(&a, Some(&b), Some(&before), q),
            RecoveryDisposition::PreparedNotAnchored
        );
        assert_eq!(
            classify_security_recovery(&a, Some(&b), Some(&after), q),
            RecoveryDisposition::PromotePrepared
        );
        assert_eq!(
            classify_security_recovery(&b, None, Some(&after), q),
            RecoveryDisposition::ExactMatch
        );
        assert_eq!(
            classify_security_recovery(&a, None, Some(&after), q),
            RecoveryDisposition::RollbackOrLostEvidence
        );
    }
    #[test]
    fn stale_or_wrong_anchor_and_unknown_state_fail_closed() {
        let a = root();
        let mut o = observed(a.clone());
        let q = o.fresh_challenge_id;
        assert_eq!(
            classify_security_recovery(&a, None, None, q),
            RecoveryDisposition::Unverifiable
        );
        assert_eq!(
            classify_security_recovery(&a, None, Some(&o), Uuid::from_u128(99)),
            RecoveryDisposition::Unverifiable
        );
        o.version.authenticated_state_root = "d".repeat(64);
        assert_eq!(
            classify_security_recovery(&a, None, Some(&o), q),
            RecoveryDisposition::Unverifiable
        );
        o = observed(a.clone());
        o.version.anchor_id = Uuid::from_u128(99);
        assert_eq!(
            classify_security_recovery(&a, None, Some(&o), q),
            RecoveryDisposition::Unverifiable
        );
        let mut b = successor(&a);
        b.signing_key_epoch = "unqualified-rekey".into();
        assert!(!b.is_successor_of(&a));
        assert_eq!(
            classify_security_recovery(&a, Some(&b), Some(&observed(a.clone())), q),
            RecoveryDisposition::Unverifiable
        );
    }
    #[test]
    fn rollback_schema_preserves_lossless_index_and_requires_authentication_refs() {
        let a = root();
        let mut e = RollbackAwareEvidenceEnvelope {
            evidence_id: Uuid::from_u128(10),
            action_id: Uuid::from_u128(11),
            canonical_record_digest: "f".repeat(64),
            durability: EvidenceDurabilityClass::RollbackAwareAudit,
            security_state: a,
            integrity_algorithm: "qualified-signature".into(),
            signer_key_epoch: "key".into(),
            authentication_receipt_ref: "signature-proof".into(),
            anchor_commit_receipt_ref: "anchor-proof".into(),
        };
        assert!(e.valid_shape());
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["security_state"]["commit_index"], "9007199254740993");
        assert_eq!(
            serde_json::from_value::<RollbackAwareEvidenceEnvelope>(v).unwrap(),
            e
        );
        e.anchor_commit_receipt_ref.clear();
        assert!(!e.valid_shape());
    }
}
