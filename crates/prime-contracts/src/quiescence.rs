//! PM0 transition eligibility and exclusive lease candidate. This module
//! never performs a transition. Qualified witnesses, fences and authority
//! synchronization must be established by Prime Update/Recovery/Core.
use crate::{
    AdmissionFenceState, ClosureCertificate, ClosureComparison, ClosureQualification,
    QuiescenceResult, TransitionKind, WorkAdmissionSource,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
fn token(s: &str) -> bool {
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransitionBinding {
    pub transaction_id: Uuid,
    pub host_id: Uuid,
    pub lineage_id: Uuid,
    pub boot_epoch: String,
    pub core_epoch: String,
    pub authority_id: Uuid,
    pub authority_epoch: String,
    pub transition: TransitionKind,
    pub clock_domain: Uuid,
}
impl TransitionBinding {
    pub fn valid_shape(&self) -> bool {
        [
            self.transaction_id,
            self.host_id,
            self.lineage_id,
            self.authority_id,
            self.clock_domain,
        ]
        .iter()
        .all(|x| !x.is_nil())
            && [&self.boot_epoch, &self.core_epoch, &self.authority_epoch]
                .iter()
                .all(|s| token(s))
    }
    pub fn operation(&self) -> &'static str {
        match self.transition {
            TransitionKind::Reboot => "reboot",
            TransitionKind::Suspend => "suspend",
            TransitionKind::PowerOff => "power-off",
            TransitionKind::GenerationSwitch => "generation-switch",
            TransitionKind::Recovery => "recovery",
        }
    }
    pub fn scope(&self) -> String {
        format!("{}:{}", self.host_id, self.transaction_id)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum QuiescenceClass {
    SafeToStop,
    Checkpointable,
    DurableExternalState,
    NonResumable,
    Critical,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BlockerDisposition {
    Cleared,
    DurablyCarried,
    Blocked,
    RequiresConfirmation,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransitionBlocker {
    pub blocker_id: Uuid,
    pub authority_id: Uuid,
    pub authority_epoch: String,
    pub revision: String,
    pub class: QuiescenceClass,
    pub disposition: BlockerDisposition,
    pub qualified_evidence_ref: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdmissionPathBinding {
    pub authority_id: Uuid,
    pub incarnation: String,
    pub universe_revision: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualifiedAdmissionPath {
    pub source: WorkAdmissionSource,
    pub transition_id: Uuid,
    pub clock_domain: Uuid,
    pub expiry_tick: String,
    pub qualification_ref: String,
    pub fence_receipt_ref: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuiescenceWorld {
    pub binding: TransitionBinding,
    pub current_blocker_revision: String,
    pub future_admission_revision: String,
    pub current_blocker_closure: ClosureCertificate,
    pub current_blocker_qualification: ClosureQualification,
    pub future_admission_closure: ClosureCertificate,
    pub future_admission_qualification: ClosureQualification,
    pub blockers: Vec<TransitionBlocker>,
    /// Complete independently qualified source registry, not derived from
    /// the sources that happened to respond.
    pub expected_paths: Vec<AdmissionPathBinding>,
    pub paths: Vec<QualifiedAdmissionPath>,
    pub unresolved_source_refs: Vec<String>,
    pub transition_fence_ref: String,
}
fn exact(
    c: &ClosureCertificate,
    q: &ClosureQualification,
    b: &TransitionBinding,
    kind: &str,
    rev: &str,
    now: u64,
) -> bool {
    c.collection_kind == kind
        && c.operation == b.operation()
        && c.scope == b.scope()
        && c.compare_exact(q, rev, b.clock_domain, now)
            == ClosureComparison::EligibleForVerification
}
/// Compare fully qualified inputs. No evidence reference authenticates
/// itself. The caller must verify witnesses and ensure fences remain in
/// force through the actual destructive commit boundary.
pub fn evaluate_quiescence(w: &QuiescenceWorld, now: u64) -> QuiescenceResult {
    use QuiescenceResult::*;
    let b = &w.binding;
    if !b.valid_shape()
        || !token(&w.current_blocker_revision)
        || !token(&w.future_admission_revision)
        || !token(&w.transition_fence_ref)
        || w.blockers.len() > 4096
        || w.expected_paths.is_empty()
        || w.expected_paths.len() > 256
        || w.paths.len() != w.expected_paths.len()
        || !w.unresolved_source_refs.is_empty()
        || w.current_blocker_closure.certificate_id == w.future_admission_closure.certificate_id
        || !exact(
            &w.current_blocker_closure,
            &w.current_blocker_qualification,
            b,
            "transition-blockers",
            &w.current_blocker_revision,
            now,
        )
        || !exact(
            &w.future_admission_closure,
            &w.future_admission_qualification,
            b,
            "transition-admission-paths",
            &w.future_admission_revision,
            now,
        )
    {
        return Unknown;
    }
    if w.blockers
        .windows(2)
        .any(|p| p[0].blocker_id >= p[1].blocker_id)
        || w.blockers.iter().any(|x| {
            x.blocker_id.is_nil()
                || x.authority_id.is_nil()
                || !token(&x.authority_epoch)
                || !token(&x.revision)
                || !token(&x.qualified_evidence_ref)
        })
    {
        return Unknown;
    }
    if w.expected_paths
        .windows(2)
        .any(|p| p[0].authority_id >= p[1].authority_id)
    {
        return Unknown;
    }
    for (expected, path) in w.expected_paths.iter().zip(&w.paths) {
        let source = &path.source;
        if expected.authority_id.is_nil()
            || !token(&expected.incarnation)
            || !token(&expected.universe_revision)
            || source.authority_id != expected.authority_id
            || source.incarnation != expected.incarnation
            || source.universe_revision != expected.universe_revision
            || !token(&source.fence_revision)
            || path.transition_id != b.transaction_id
            || path.clock_domain != b.clock_domain
            || counter(&path.expiry_tick).is_none_or(|e| now >= e)
            || !token(&path.qualification_ref)
            || !token(&path.fence_receipt_ref)
            || source.state == AdmissionFenceState::Unknown
        {
            return Unknown;
        }
    }
    if w.blockers
        .iter()
        .any(|x| x.disposition == BlockerDisposition::Blocked)
    {
        return Blocked;
    }
    if w.blockers.iter().any(|x| {
        x.class == QuiescenceClass::Unknown || x.disposition == BlockerDisposition::Unknown
    }) {
        return Unknown;
    }
    if w.blockers
        .iter()
        .any(|x| x.disposition == BlockerDisposition::RequiresConfirmation)
    {
        return RequiresConfirmation;
    }
    // SAFE is not inferred from SAFE_TO_STOP or CHECKPOINTABLE classification.
    // Every enumerated blocker needs an independently qualified cleared or
    // durable-carry receipt. Durable carry of non-resumable/critical work
    // requires a separate authority-specific contract, not this default.
    if w.blockers.iter().any(|x| {
        x.disposition == BlockerDisposition::DurablyCarried
            && !matches!(
                x.class,
                QuiescenceClass::Checkpointable | QuiescenceClass::DurableExternalState
            )
    }) {
        return Unknown;
    }
    Safe
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionLeaseState {
    Preparing,
    Quiescing,
    HandoffPending,
    ReconciliationRequired,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionLeaseError {
    Invalid,
    Busy,
    Expired,
    Stale,
    Unsafe,
    ReconcileFirst,
    Replay,
    Capacity,
}
struct Lease {
    binding: TransitionBinding,
    deadline: u64,
    last_tick: u64,
    state: TransitionLeaseState,
    quiescent_world: Option<QuiescenceWorld>,
}
/// Single-Host, single-writer candidate. Loss or expiration is not release.
/// Production must make this registry durable and atomically enforce all
/// transition/source fences; it cannot rely on this in-memory map alone.
pub struct TransitionLeaseRegistry {
    host_id: Uuid,
    lease: Option<Lease>,
    retired: std::collections::BTreeSet<Uuid>,
}
impl TransitionLeaseRegistry {
    pub fn new(host_id: Uuid) -> Option<Self> {
        if host_id.is_nil() {
            None
        } else {
            Some(Self {
                host_id,
                lease: None,
                retired: std::collections::BTreeSet::new(),
            })
        }
    }
    pub fn state(&self) -> Option<TransitionLeaseState> {
        self.lease.as_ref().map(|l| l.state)
    }
    pub fn acquire(
        &mut self,
        binding: TransitionBinding,
        now: u64,
        deadline: u64,
    ) -> Result<(), TransitionLeaseError> {
        use TransitionLeaseError::*;
        if self.lease.is_some() {
            return Err(Busy);
        }
        if !binding.valid_shape() || binding.host_id != self.host_id || now >= deadline {
            return Err(Invalid);
        }
        if self.retired.contains(&binding.transaction_id) {
            return Err(Replay);
        }
        if self.retired.len() >= 4096 {
            return Err(Capacity);
        }
        self.lease = Some(Lease {
            binding,
            deadline,
            last_tick: now,
            state: TransitionLeaseState::Preparing,
            quiescent_world: None,
        });
        Ok(())
    }
    fn current(
        &mut self,
        b: &TransitionBinding,
        now: u64,
    ) -> Result<&mut Lease, TransitionLeaseError> {
        use TransitionLeaseError::*;
        let l = self.lease.as_mut().ok_or(Invalid)?;
        if &l.binding != b {
            return Err(Stale);
        }
        if l.state == TransitionLeaseState::ReconciliationRequired {
            return Err(ReconcileFirst);
        }
        if now < l.last_tick || now >= l.deadline {
            l.state = TransitionLeaseState::ReconciliationRequired;
            return Err(Expired);
        }
        l.last_tick = now;
        Ok(l)
    }
    pub fn enter_quiescing(
        &mut self,
        w: &QuiescenceWorld,
        now: u64,
    ) -> Result<(), TransitionLeaseError> {
        use TransitionLeaseError::*;
        let l = self.current(&w.binding, now)?;
        if l.state != TransitionLeaseState::Preparing {
            return Err(Busy);
        }
        if evaluate_quiescence(w, now) != QuiescenceResult::Safe {
            return Err(Unsafe);
        }
        l.quiescent_world = Some(w.clone());
        l.state = TransitionLeaseState::Quiescing;
        Ok(())
    }
    pub fn mark_handoff_pending(
        &mut self,
        w: &QuiescenceWorld,
        now: u64,
    ) -> Result<(), TransitionLeaseError> {
        use TransitionLeaseError::*;
        let l = self.current(&w.binding, now)?;
        if l.state != TransitionLeaseState::Quiescing {
            return Err(Busy);
        }
        if evaluate_quiescence(w, now) != QuiescenceResult::Safe
            || l.quiescent_world.as_ref() != Some(w)
        {
            l.state = TransitionLeaseState::ReconciliationRequired;
            return Err(Unsafe);
        }
        l.state = TransitionLeaseState::HandoffPending;
        Ok(())
    }
    pub fn mark_lost(&mut self) {
        if let Some(l) = self.lease.as_mut() {
            l.state = TransitionLeaseState::ReconciliationRequired;
        }
    }
    /// A reconciliation receipt must prove the old transition is terminal
    /// and its incompatible effects/fences are reconciled. The caller must
    /// independently verify that receipt. An opaque ID is not proof.
    pub fn release_reconciled(
        &mut self,
        b: &TransitionBinding,
        verified_terminal_receipt_ref: &str,
    ) -> Result<(), TransitionLeaseError> {
        use TransitionLeaseError::*;
        let l = self.lease.as_ref().ok_or(Invalid)?;
        if &l.binding != b {
            return Err(Stale);
        }
        if l.state != TransitionLeaseState::ReconciliationRequired
            || !token(verified_terminal_receipt_ref)
        {
            return Err(ReconcileFirst);
        }
        self.retired.insert(b.transaction_id);
        self.lease = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClosureGrade, QualificationState};
    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }
    fn cert(
        b: &TransitionBinding,
        n: u128,
        kind: &str,
        rev: &str,
    ) -> (ClosureCertificate, ClosureQualification) {
        let q = ClosureQualification {
            qualification_id: id(n),
            authority_id: b.authority_id,
            authority_epoch: b.authority_epoch.clone(),
            collection_kind: kind.into(),
            operation: b.operation().into(),
            scope: b.scope(),
            enumeration_method: "fixture".into(),
            maximum_grade: ClosureGrade::Exact,
            state: QualificationState::Active,
        };
        let c = ClosureCertificate {
            certificate_id: id(n + 1),
            qualification_id: q.qualification_id,
            authority_id: q.authority_id,
            authority_epoch: q.authority_epoch.clone(),
            collection_kind: q.collection_kind.clone(),
            operation: q.operation.clone(),
            scope: q.scope.clone(),
            enumeration_method: q.enumeration_method.clone(),
            universe_revision: rev.into(),
            witness_ref: "verified-fixture".into(),
            grade: ClosureGrade::Exact,
            clock_domain: b.clock_domain,
            expiry_tick: "100".into(),
        };
        (c, q)
    }
    fn fixture() -> QuiescenceWorld {
        let b = TransitionBinding {
            transaction_id: id(1),
            host_id: id(2),
            lineage_id: id(3),
            boot_epoch: "b".into(),
            core_epoch: "c".into(),
            authority_id: id(4),
            authority_epoch: "a".into(),
            transition: TransitionKind::Reboot,
            clock_domain: id(5),
        };
        let (c, cq) = cert(&b, 10, "transition-blockers", "blockers");
        let (f, fq) = cert(&b, 20, "transition-admission-paths", "paths");
        QuiescenceWorld {
            binding: b.clone(),
            current_blocker_revision: "blockers".into(),
            future_admission_revision: "paths".into(),
            current_blocker_closure: c,
            current_blocker_qualification: cq,
            future_admission_closure: f,
            future_admission_qualification: fq,
            blockers: vec![],
            expected_paths: vec![AdmissionPathBinding {
                authority_id: id(6),
                incarnation: "a".into(),
                universe_revision: "u".into(),
            }],
            paths: vec![QualifiedAdmissionPath {
                source: WorkAdmissionSource {
                    authority_id: id(6),
                    incarnation: "a".into(),
                    universe_revision: "u".into(),
                    fence_revision: "f".into(),
                    state: AdmissionFenceState::RejectConflicting,
                },
                transition_id: b.transaction_id,
                clock_domain: b.clock_domain,
                expiry_tick: "90".into(),
                qualification_ref: "fixture".into(),
                fence_receipt_ref: "receipt".into(),
            }],
            unresolved_source_refs: vec![],
            transition_fence_ref: "transition-fence".into(),
        }
    }
    #[test]
    fn safe_requires_both_closed_universes_and_current_fences() {
        let mut w = fixture();
        assert_eq!(evaluate_quiescence(&w, 1), QuiescenceResult::Safe);
        w.paths.clear();
        assert_eq!(evaluate_quiescence(&w, 1), QuiescenceResult::Unknown);
        let mut w = fixture();
        w.future_admission_qualification.state = QualificationState::Revoked;
        assert_eq!(evaluate_quiescence(&w, 1), QuiescenceResult::Unknown);
        let w = fixture();
        assert_eq!(evaluate_quiescence(&w, 90), QuiescenceResult::Unknown);
    }
    #[test]
    fn classification_is_not_clearance() {
        let mut w = fixture();
        w.blockers.push(TransitionBlocker {
            blocker_id: id(7),
            authority_id: id(8),
            authority_epoch: "a".into(),
            revision: "r".into(),
            class: QuiescenceClass::SafeToStop,
            disposition: BlockerDisposition::Blocked,
            qualified_evidence_ref: "fixture".into(),
        });
        assert_eq!(evaluate_quiescence(&w, 1), QuiescenceResult::Blocked);
        w.blockers[0].disposition = BlockerDisposition::RequiresConfirmation;
        assert_eq!(
            evaluate_quiescence(&w, 1),
            QuiescenceResult::RequiresConfirmation
        );
        w.blockers[0].disposition = BlockerDisposition::Cleared;
        assert_eq!(evaluate_quiescence(&w, 1), QuiescenceResult::Safe);
    }
    #[test]
    fn changed_world_or_expired_lease_never_releases_for_another_transition() {
        let mut w = fixture();
        let mut r = TransitionLeaseRegistry::new(w.binding.host_id).unwrap();
        r.acquire(w.binding.clone(), 1, 80).unwrap();
        r.enter_quiescing(&w, 2).unwrap();
        let mut other = w.binding.clone();
        other.transaction_id = id(99);
        assert_eq!(
            r.acquire(other.clone(), 3, 80),
            Err(TransitionLeaseError::Busy)
        );
        w.paths[0].source.fence_revision = "changed".into();
        assert_eq!(
            r.mark_handoff_pending(&w, 3),
            Err(TransitionLeaseError::Unsafe)
        );
        assert_eq!(
            r.state(),
            Some(TransitionLeaseState::ReconciliationRequired)
        );
        assert_eq!(
            r.acquire(other.clone(), 81, 90),
            Err(TransitionLeaseError::Busy)
        );
        assert_eq!(
            r.release_reconciled(&other, "proof"),
            Err(TransitionLeaseError::Stale)
        );
        r.release_reconciled(&w.binding, "verified-fixture-terminal")
            .unwrap();
        assert_eq!(
            r.acquire(w.binding.clone(), 1, 10),
            Err(TransitionLeaseError::Replay)
        );
        let mut w = fixture();
        w.binding.transaction_id = id(100);
        w.current_blocker_closure.scope = w.binding.scope();
        w.current_blocker_qualification.scope = w.binding.scope();
        w.future_admission_closure.scope = w.binding.scope();
        w.future_admission_qualification.scope = w.binding.scope();
        w.paths[0].transition_id = w.binding.transaction_id;
        r.acquire(w.binding.clone(), 1, 10).unwrap();
        r.enter_quiescing(&w, 2).unwrap();
        assert_eq!(
            r.mark_handoff_pending(&w, 10),
            Err(TransitionLeaseError::Expired)
        );
        assert_eq!(
            r.state(),
            Some(TransitionLeaseState::ReconciliationRequired)
        );
    }
}
