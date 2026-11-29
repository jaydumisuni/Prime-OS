//! PM0 Provider mutation semantics. Authentication and atomic effects belong
//! to the actual Provider adapter, not to these serializable data structures.
use crate::{AuthorizationCutover, EvidenceStrength, ReplayClass};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
fn token(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}
fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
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
pub enum ProviderTrustState {
    Discovered,
    AuthenticatedUnadmitted,
    AdmittedForScope,
    Quarantined,
    Revoked,
    Retired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderMutationBinding {
    pub host_id: Uuid,
    pub core_epoch: String,
    pub provider_id: Uuid,
    pub provider_incarnation: String,
    pub transport_incarnation: Uuid,
    pub capability_id: String,
    pub capability_version: String,
    pub action_id: Uuid,
    pub target_digest: String,
    pub request_digest: String,
    pub target_fence: String,
    pub placement_revision: String,
    pub commit_boundary: String,
    pub commit_guard_digest: String,
    pub replay: ReplayClass,
    pub cutover: AuthorizationCutover,
    /// Deadline in the selected Provider's independently qualified clock.
    pub clock_domain: Uuid,
    pub lease_start_tick: String,
    pub expiry_tick: String,
}
impl ProviderMutationBinding {
    pub fn valid_shape(&self) -> bool {
        [
            self.host_id,
            self.provider_id,
            self.transport_incarnation,
            self.action_id,
            self.clock_domain,
        ]
        .iter()
        .all(|v| !v.is_nil())
            && [
                &self.core_epoch,
                &self.provider_incarnation,
                &self.capability_id,
                &self.capability_version,
                &self.target_fence,
                &self.placement_revision,
                &self.commit_boundary,
            ]
            .iter()
            .all(|v| token(v))
            && [
                &self.target_digest,
                &self.request_digest,
                &self.commit_guard_digest,
            ]
            .iter()
            .all(|v| digest(v))
            && matches!((counter(&self.lease_start_tick),counter(&self.expiry_tick)),(Some(a),Some(b)) if a<b)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProviderOutcome {
    Committed,
    CancelledBeforeCommit,
    RejectedBeforeCommit,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderMutationReceipt {
    pub receipt_id: Uuid,
    pub binding: ProviderMutationBinding,
    pub outcome: ProviderOutcome,
    pub commit_tick: Option<String>,
    pub resulting_revision: Option<String>,
    pub evidence_strength: EvidenceStrength,
    pub evidence_ref: String,
}
impl ProviderMutationReceipt {
    pub fn valid_shape(&self) -> bool {
        !self.receipt_id.is_nil()
            && self.binding.valid_shape()
            && token(&self.evidence_ref)
            && self.resulting_revision.as_ref().is_none_or(|v| token(v))
            && match self.outcome {
                ProviderOutcome::Committed => {
                    self.commit_tick.as_ref().and_then(|v| counter(v)).is_some()
                }
                _ => self.commit_tick.is_none(),
            }
    }
}

/// Context obtained by the trusted transport verifier, never a renderer
/// field or a self-declared Provider credential. Equality is necessary but
/// not independently sufficient for authentication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedProviderContext {
    pub provider_id: Uuid,
    pub provider_incarnation: String,
    pub transport_incarnation: Uuid,
    pub core_epoch: String,
    pub clock_domain: Uuid,
    pub capability_id: String,
    pub capability_version: String,
    pub trust: ProviderTrustState,
    pub mutation_scope_qualified: bool,
    pub receipt_authentication_ref: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderResolution {
    Pending,
    ReconcileRequired,
    CommitReported,
    NoEffectReported,
    ProtocolViolationReconcile,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderReceiptError {
    Invalid,
    Unqualified,
    WrongBinding,
    Conflicting,
    Terminal,
}

/// A Core-owned single-dispatch correlation state machine. On any uncertain
/// response there is no redispatch method. The production caller must persist
/// admission and dispatch before effect and journal/reconcile every result.
/// A reported commit is not proof that an effect occurred; independently
/// qualified evidence determines the Host action outcome.
pub struct ProviderMutationTracker {
    binding: ProviderMutationBinding,
    resolution: ProviderResolution,
    receipts: std::collections::BTreeMap<Uuid, ProviderMutationReceipt>,
    sealed: bool,
}
impl ProviderMutationTracker {
    pub fn from_durable_dispatch(
        binding: ProviderMutationBinding,
    ) -> Result<Self, ProviderReceiptError> {
        if !binding.valid_shape() {
            return Err(ProviderReceiptError::Invalid);
        }
        Ok(Self {
            binding,
            resolution: ProviderResolution::Pending,
            receipts: std::collections::BTreeMap::new(),
            sealed: false,
        })
    }
    pub fn resolution(&self) -> ProviderResolution {
        self.resolution
    }
    pub fn transport_lost(&mut self) {
        if !self.sealed {
            self.resolution = ProviderResolution::ReconcileRequired;
        }
    }
    pub fn observe_verified(
        &mut self,
        ctx: &VerifiedProviderContext,
        receipt: ProviderMutationReceipt,
    ) -> Result<ProviderResolution, ProviderReceiptError> {
        use ProviderReceiptError::*;
        let b = &self.binding;
        if ctx.trust != ProviderTrustState::AdmittedForScope
            || !ctx.mutation_scope_qualified
            || !token(&ctx.receipt_authentication_ref)
        {
            self.transport_lost();
            return Err(Unqualified);
        }
        if ctx.provider_id != b.provider_id
            || ctx.provider_incarnation != b.provider_incarnation
            || ctx.transport_incarnation != b.transport_incarnation
            || ctx.core_epoch != b.core_epoch
            || ctx.clock_domain != b.clock_domain
            || ctx.capability_id != b.capability_id
            || ctx.capability_version != b.capability_version
            || receipt.binding != *b
        {
            self.transport_lost();
            return Err(WrongBinding);
        }
        if !receipt.valid_shape() {
            self.transport_lost();
            return Err(Invalid);
        }
        if let Some(prior) = self.receipts.get(&receipt.receipt_id) {
            if prior == &receipt {
                return Ok(self.resolution);
            }
            self.resolution = ProviderResolution::ProtocolViolationReconcile;
            self.sealed = true;
            return Err(Conflicting);
        }
        if self.sealed || self.receipts.len() >= 32 {
            self.resolution = ProviderResolution::ProtocolViolationReconcile;
            self.sealed = true;
            return Err(Terminal);
        }
        let next = match receipt.outcome {
            ProviderOutcome::Committed => {
                let t = receipt
                    .commit_tick
                    .as_ref()
                    .and_then(|v| counter(v))
                    .ok_or(Invalid)?;
                let start = counter(&b.lease_start_tick).ok_or(Invalid)?;
                let expiry = counter(&b.expiry_tick).ok_or(Invalid)?;
                if t < start || t >= expiry {
                    ProviderResolution::ProtocolViolationReconcile
                } else if matches!(
                    receipt.evidence_strength,
                    EvidenceStrength::ProviderAttested | EvidenceStrength::CausalityProven
                ) {
                    ProviderResolution::CommitReported
                } else {
                    ProviderResolution::ReconcileRequired
                }
            }
            ProviderOutcome::CancelledBeforeCommit | ProviderOutcome::RejectedBeforeCommit => {
                if receipt.evidence_strength == EvidenceStrength::CausalityProven {
                    ProviderResolution::NoEffectReported
                } else {
                    ProviderResolution::ReconcileRequired
                }
            }
            ProviderOutcome::Unknown => ProviderResolution::ReconcileRequired,
        };
        self.sealed = next != ProviderResolution::ReconcileRequired;
        self.receipts.insert(receipt.receipt_id, receipt);
        self.resolution = next;
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn binding() -> ProviderMutationBinding {
        let id = Uuid::now_v7;
        ProviderMutationBinding {
            host_id: id(),
            core_epoch: "core".into(),
            provider_id: id(),
            provider_incarnation: "provider".into(),
            transport_incarnation: id(),
            capability_id: "fixture.stop".into(),
            capability_version: "1.0".into(),
            action_id: id(),
            target_digest: "a".repeat(64),
            request_digest: "b".repeat(64),
            target_fence: "target".into(),
            placement_revision: "placement".into(),
            commit_boundary: "fixture".into(),
            commit_guard_digest: "c".repeat(64),
            replay: ReplayClass::QueryableByActionId,
            cutover: AuthorizationCutover::SecurityFenceUntilCommit,
            clock_domain: id(),
            lease_start_tick: "10".into(),
            expiry_tick: "20".into(),
        }
    }
    fn ctx(b: &ProviderMutationBinding) -> VerifiedProviderContext {
        VerifiedProviderContext {
            provider_id: b.provider_id,
            provider_incarnation: b.provider_incarnation.clone(),
            transport_incarnation: b.transport_incarnation,
            core_epoch: b.core_epoch.clone(),
            clock_domain: b.clock_domain,
            capability_id: b.capability_id.clone(),
            capability_version: b.capability_version.clone(),
            trust: ProviderTrustState::AdmittedForScope,
            mutation_scope_qualified: true,
            receipt_authentication_ref: "test-verifier".into(),
        }
    }
    fn receipt(b: &ProviderMutationBinding) -> ProviderMutationReceipt {
        ProviderMutationReceipt {
            receipt_id: Uuid::now_v7(),
            binding: b.clone(),
            outcome: ProviderOutcome::Committed,
            commit_tick: Some("19".into()),
            resulting_revision: Some("next".into()),
            evidence_strength: EvidenceStrength::ProviderAttested,
            evidence_ref: "fixture".into(),
        }
    }
    #[test]
    fn foreign_provider_or_epoch_never_establishes_completion() {
        let b = binding();
        let mut t = ProviderMutationTracker::from_durable_dispatch(b.clone()).unwrap();
        let r = receipt(&b);
        let mut c = ctx(&b);
        c.provider_incarnation = "replacement".into();
        assert_eq!(
            t.observe_verified(&c, r.clone()),
            Err(ProviderReceiptError::WrongBinding)
        );
        assert_eq!(t.resolution(), ProviderResolution::ReconcileRequired);
        c = ctx(&b);
        c.mutation_scope_qualified = false;
        assert_eq!(
            t.observe_verified(&c, r.clone()),
            Err(ProviderReceiptError::Unqualified)
        );
        let mut wrong = r.clone();
        wrong.binding.target_fence = "changed".into();
        assert_eq!(
            t.observe_verified(&ctx(&b), wrong),
            Err(ProviderReceiptError::WrongBinding)
        );
        assert_eq!(
            t.observe_verified(&ctx(&b), r.clone()),
            Ok(ProviderResolution::CommitReported)
        );
        assert_eq!(
            t.observe_verified(&ctx(&b), r.clone()),
            Ok(ProviderResolution::CommitReported)
        );
        let mut changed = r;
        changed.resulting_revision = Some("contradiction".into());
        assert_eq!(
            t.observe_verified(&ctx(&b), changed),
            Err(ProviderReceiptError::Conflicting)
        );
        assert_eq!(
            t.resolution(),
            ProviderResolution::ProtocolViolationReconcile
        );
    }
    #[test]
    fn replay_history_survives_intermediate_unknown_receipts() {
        let b = binding();
        let mut t = ProviderMutationTracker::from_durable_dispatch(b.clone()).unwrap();
        let mut first = receipt(&b);
        first.outcome = ProviderOutcome::Unknown;
        first.commit_tick = None;
        assert_eq!(
            t.observe_verified(&ctx(&b), first.clone()),
            Ok(ProviderResolution::ReconcileRequired)
        );
        let mut second = first.clone();
        second.receipt_id = Uuid::now_v7();
        t.observe_verified(&ctx(&b), second).unwrap();
        assert_eq!(
            t.observe_verified(&ctx(&b), first.clone()),
            Ok(ProviderResolution::ReconcileRequired)
        );
        first.evidence_ref = "altered".into();
        assert_eq!(
            t.observe_verified(&ctx(&b), first),
            Err(ProviderReceiptError::Conflicting)
        );
        assert_eq!(
            t.resolution(),
            ProviderResolution::ProtocolViolationReconcile
        );
    }

    #[test]
    fn exhausted_receipt_capacity_fences_without_forgetting_history() {
        let b = binding();
        let mut t = ProviderMutationTracker::from_durable_dispatch(b.clone()).unwrap();
        let mut r = receipt(&b);
        r.outcome = ProviderOutcome::Unknown;
        r.commit_tick = None;
        for _ in 0..32 {
            r.receipt_id = Uuid::now_v7();
            assert_eq!(
                t.observe_verified(&ctx(&b), r.clone()),
                Ok(ProviderResolution::ReconcileRequired)
            );
        }
        r.receipt_id = Uuid::now_v7();
        assert_eq!(
            t.observe_verified(&ctx(&b), r),
            Err(ProviderReceiptError::Terminal)
        );
        assert_eq!(
            t.resolution(),
            ProviderResolution::ProtocolViolationReconcile
        );
    }
    #[test]
    fn deadline_and_no_effect_semantics() {
        let b = binding();
        let mut t = ProviderMutationTracker::from_durable_dispatch(b.clone()).unwrap();
        let mut r = receipt(&b);
        t.transport_lost();
        r.commit_tick = Some("20".into());
        assert_eq!(
            t.observe_verified(&ctx(&b), r),
            Ok(ProviderResolution::ProtocolViolationReconcile)
        );
        let mut t = ProviderMutationTracker::from_durable_dispatch(b.clone()).unwrap();
        let mut r = receipt(&b);
        r.commit_tick = None;
        r.outcome = ProviderOutcome::CancelledBeforeCommit;
        r.evidence_strength = EvidenceStrength::CurrentStateMatchesNoCausality;
        assert_eq!(
            t.observe_verified(&ctx(&b), r.clone()),
            Ok(ProviderResolution::ReconcileRequired)
        );
        r.receipt_id = Uuid::now_v7();
        r.evidence_strength = EvidenceStrength::CausalityProven;
        assert_eq!(
            t.observe_verified(&ctx(&b), r),
            Ok(ProviderResolution::NoEffectReported)
        );
    }
}
