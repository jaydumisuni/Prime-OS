//! PM0 closure and commit metadata. These comparisons never establish a
//! qualified source, an atomic world or actual privileged mutation authority.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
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
pub enum ClosureGrade {
    Exact,
    ConservativeSuperset,
    Partial,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum QualificationState {
    Active,
    Revoked,
    Expired,
    Superseded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosureQualification {
    pub qualification_id: Uuid,
    pub authority_id: Uuid,
    pub authority_epoch: String,
    pub collection_kind: String,
    pub operation: String,
    pub scope: String,
    pub enumeration_method: String,
    pub maximum_grade: ClosureGrade,
    pub state: QualificationState,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosureCertificate {
    pub certificate_id: Uuid,
    pub qualification_id: Uuid,
    pub authority_id: Uuid,
    pub authority_epoch: String,
    pub collection_kind: String,
    pub operation: String,
    pub scope: String,
    pub enumeration_method: String,
    pub universe_revision: String,
    pub witness_ref: String,
    pub grade: ClosureGrade,
    pub clock_domain: Uuid,
    pub expiry_tick: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosureComparison {
    EligibleForVerification,
    Unavailable,
}
impl ClosureCertificate {
    /// Exact metadata comparison with a current registry entry. The caller
    /// must verify witness, source, validity lifecycle, scope and lease.
    pub fn compare_exact(
        &self,
        q: &ClosureQualification,
        revision: &str,
        clock: Uuid,
        now: u64,
    ) -> ClosureComparison {
        let expiry = self
            .expiry_tick
            .parse::<u64>()
            .ok()
            .filter(|n| n.to_string() == self.expiry_tick);
        if self.certificate_id.is_nil()
            || self.qualification_id.is_nil()
            || self.authority_id.is_nil()
            || self.clock_domain.is_nil()
            || self.clock_domain != clock
            || expiry.is_none_or(|n| now >= n)
            || [
                &self.authority_epoch,
                &self.collection_kind,
                &self.operation,
                &self.scope,
                &self.enumeration_method,
                &self.universe_revision,
                &self.witness_ref,
            ]
            .iter()
            .any(|v| !bounded(v))
            || self.grade != ClosureGrade::Exact
            || q.maximum_grade != ClosureGrade::Exact
            || q.state != QualificationState::Active
            || self.qualification_id != q.qualification_id
            || self.authority_id != q.authority_id
            || self.authority_epoch != q.authority_epoch
            || self.collection_kind != q.collection_kind
            || self.operation != q.operation
            || self.scope != q.scope
            || self.enumeration_method != q.enumeration_method
            || self.universe_revision != revision
        {
            return ClosureComparison::Unavailable;
        }
        ClosureComparison::EligibleForVerification
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TransitionKind {
    Reboot,
    Suspend,
    PowerOff,
    GenerationSwitch,
    Recovery,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum QuiescenceResult {
    Safe,
    Blocked,
    RequiresConfirmation,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AdmissionFenceState {
    RejectConflicting,
    QueueBeyondTransition,
    QualifiedNonconflicting,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkAdmissionSource {
    pub authority_id: Uuid,
    pub incarnation: String,
    pub universe_revision: String,
    pub fence_revision: String,
    pub state: AdmissionFenceState,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuiescenceAssessment {
    pub transition: TransitionKind,
    pub host_id: Uuid,
    pub core_epoch: String,
    pub current_blocker_closure: ClosureCertificate,
    pub future_admission_closure: ClosureCertificate,
    pub admission_sources: Vec<WorkAdmissionSource>,
    pub unresolved_source_refs: Vec<String>,
    pub result: QuiescenceResult,
    pub transition_fence_ref: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CoherenceMode {
    CoreAtomic,
    FencedRevision,
    LeasedAssertion,
    RevalidateAtCommit,
    HistoricalOnly,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ValidityHorizon {
    AdmissionFinal,
    ValidUntilCommit,
    RevalidateAtPhase,
    ContinuousLease,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SafetyInputFence {
    pub obligation_id: String,
    pub authority_id: Uuid,
    pub authority_incarnation: String,
    pub revision: String,
    pub coherence: CoherenceMode,
    pub horizon: ValidityHorizon,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionWorldFence {
    pub action_id: Uuid,
    pub host_id: Uuid,
    pub core_epoch: String,
    pub security_state_version: String,
    pub control_session_revision: String,
    pub bundle_generation: String,
    pub inputs: Vec<SafetyInputFence>,
}
impl DecisionWorldFence {
    /// Structural check; does not prove the mandatory obligation universe is
    /// complete or establish overlapping validity at a commit boundary.
    pub fn valid_shape(&self) -> bool {
        if self.action_id.is_nil()
            || self.host_id.is_nil()
            || self.inputs.is_empty()
            || self.inputs.len() > 256
            || [
                &self.core_epoch,
                &self.security_state_version,
                &self.control_session_revision,
                &self.bundle_generation,
            ]
            .iter()
            .any(|v| !bounded(v))
        {
            return false;
        }
        let mut ids = BTreeSet::new();
        self.inputs.iter().all(|f| {
            !f.authority_id.is_nil()
                && ids.insert(&f.obligation_id)
                && [&f.obligation_id, &f.authority_incarnation, &f.revision]
                    .iter()
                    .all(|v| bounded(v))
                && f.coherence != CoherenceMode::HistoricalOnly
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitGuardBinding {
    pub action_id: Uuid,
    pub executor_id: Uuid,
    pub executor_incarnation: String,
    pub world_digest: String,
    pub unit_digest: String,
    pub commit_boundary: String,
    pub clock_domain: Uuid,
}
impl CommitGuardBinding {
    pub fn valid_shape(&self) -> bool {
        !self.action_id.is_nil()
            && !self.executor_id.is_nil()
            && !self.clock_domain.is_nil()
            && digest(&self.world_digest)
            && digest(&self.unit_digest)
            && bounded(&self.executor_incarnation)
            && bounded(&self.commit_boundary)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardFailure {
    Invalid,
    Expired,
    ClockDiscontinuity,
    Stale,
    Terminal,
}
/// Candidate one-use in-memory state machine, not a durable commit guard.
/// Production must enforce guard consumption atomically with the effect.
pub struct CommitGuardFixture {
    binding: CommitGuardBinding,
    last_tick: u64,
    expiry_tick: u64,
    terminal: bool,
}
impl CommitGuardFixture {
    pub fn new(binding: CommitGuardBinding, now: u64, expiry: u64) -> Result<Self, GuardFailure> {
        if !binding.valid_shape() {
            return Err(GuardFailure::Invalid);
        }
        if now >= expiry {
            return Err(GuardFailure::Expired);
        }
        Ok(Self {
            binding,
            last_tick: now,
            expiry_tick: expiry,
            terminal: false,
        })
    }
    pub fn invalidate(&mut self) {
        self.terminal = true;
    }
    pub fn consume_fixture(
        &mut self,
        current: &CommitGuardBinding,
        now: u64,
    ) -> Result<(), GuardFailure> {
        if self.terminal {
            return Err(GuardFailure::Terminal);
        }
        self.terminal = true; // success and mismatch are both terminal.
        if now < self.last_tick {
            return Err(GuardFailure::ClockDiscontinuity);
        }
        if now >= self.expiry_tick {
            return Err(GuardFailure::Expired);
        }
        if !current.valid_shape() {
            return Err(GuardFailure::Invalid);
        }
        if current != &self.binding {
            return Err(GuardFailure::Stale);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CommitTopology {
    AtomicSingleCommit,
    SequentialCommitUnits,
    ParallelIndependentCommitUnits,
    DomainTransactionalCommit,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitUnit {
    pub unit_id: String,
    pub target_digest: String,
    pub unit_digest: String,
    pub dependencies: Vec<String>,
    pub guard_policy_ref: String,
    pub postcondition_ref: String,
    pub may_alter_later_safety: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitPlan {
    pub topology: CommitTopology,
    pub units: Vec<CommitUnit>,
    pub independence_qualification_ref: Option<String>,
    pub transaction_authority_ref: Option<String>,
}
impl CommitPlan {
    pub fn valid_shape(&self) -> bool {
        if self.units.is_empty() || self.units.len() > 128 {
            return false;
        }
        match self.topology {
            CommitTopology::AtomicSingleCommit if self.units.len() != 1 => return false,
            CommitTopology::ParallelIndependentCommitUnits
                if self
                    .independence_qualification_ref
                    .as_ref()
                    .is_none_or(|v| !bounded(v)) =>
            {
                return false
            }
            CommitTopology::DomainTransactionalCommit
                if self
                    .transaction_authority_ref
                    .as_ref()
                    .is_none_or(|v| !bounded(v)) =>
            {
                return false
            }
            _ => {}
        }
        let mut known = BTreeMap::new();
        for (i, u) in self.units.iter().enumerate() {
            if !bounded(&u.unit_id)
                || !digest(&u.target_digest)
                || !digest(&u.unit_digest)
                || !bounded(&u.guard_policy_ref)
                || !bounded(&u.postcondition_ref)
                || u.dependencies.len() > 128
                || known.insert(u.unit_id.as_str(), i).is_some()
            {
                return false;
            }
        }
        // Candidate uses canonical topological order: every predecessor is
        // earlier. It rejects cycles, duplicates and missing references.
        for (i, u) in self.units.iter().enumerate() {
            let mut seen = BTreeSet::new();
            if u.dependencies
                .iter()
                .any(|d| !seen.insert(d) || known.get(d.as_str()).is_none_or(|p| *p >= i))
            {
                return false;
            }
            if self.topology == CommitTopology::ParallelIndependentCommitUnits
                && (!u.dependencies.is_empty() || u.may_alter_later_safety)
            {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn closure() -> (ClosureCertificate, ClosureQualification) {
        let q = ClosureQualification {
            qualification_id: Uuid::from_u128(1),
            authority_id: Uuid::from_u128(2),
            authority_epoch: "epoch".into(),
            collection_kind: "admissions".into(),
            operation: "reboot".into(),
            scope: "fixture".into(),
            enumeration_method: "fixture-registry".into(),
            maximum_grade: ClosureGrade::Exact,
            state: QualificationState::Active,
        };
        let c = ClosureCertificate {
            certificate_id: Uuid::from_u128(3),
            qualification_id: q.qualification_id,
            authority_id: q.authority_id,
            authority_epoch: q.authority_epoch.clone(),
            collection_kind: q.collection_kind.clone(),
            operation: q.operation.clone(),
            scope: q.scope.clone(),
            enumeration_method: q.enumeration_method.clone(),
            universe_revision: "u".into(),
            witness_ref: "fixture".into(),
            grade: ClosureGrade::Exact,
            clock_domain: Uuid::from_u128(4),
            expiry_tick: "100".into(),
        };
        (c, q)
    }
    #[test]
    fn exact_closure_does_not_self_qualify() {
        let (c, q) = closure();
        assert_eq!(
            c.compare_exact(&q, "u", c.clock_domain, 99),
            ClosureComparison::EligibleForVerification
        );
        assert_eq!(
            c.compare_exact(&q, "new", c.clock_domain, 99),
            ClosureComparison::Unavailable
        );
        assert_eq!(
            c.compare_exact(&q, "u", c.clock_domain, 100),
            ClosureComparison::Unavailable
        );
        let mut q = q;
        q.state = QualificationState::Revoked;
        assert_eq!(
            c.compare_exact(&q, "u", c.clock_domain, 99),
            ClosureComparison::Unavailable
        );
        q.state = QualificationState::Active;
        q.maximum_grade = ClosureGrade::ConservativeSuperset;
        assert_eq!(
            c.compare_exact(&q, "u", c.clock_domain, 99),
            ClosureComparison::Unavailable
        );
    }
    fn guard() -> CommitGuardBinding {
        CommitGuardBinding {
            action_id: Uuid::from_u128(1),
            executor_id: Uuid::from_u128(2),
            executor_incarnation: "e".into(),
            world_digest: "a".repeat(64),
            unit_digest: "b".repeat(64),
            commit_boundary: "fixture".into(),
            clock_domain: Uuid::from_u128(3),
        }
    }
    #[test]
    fn guard_is_one_use_and_transplant_or_expiry_is_terminal() {
        let b = guard();
        let mut g = CommitGuardFixture::new(b.clone(), 1, 10).unwrap();
        assert_eq!(g.consume_fixture(&b, 2), Ok(()));
        assert_eq!(g.consume_fixture(&b, 3), Err(GuardFailure::Terminal));
        let mut g = CommitGuardFixture::new(b.clone(), 1, 10).unwrap();
        let mut other = b.clone();
        other.executor_incarnation = "new".into();
        assert_eq!(g.consume_fixture(&other, 2), Err(GuardFailure::Stale));
        assert_eq!(g.consume_fixture(&b, 3), Err(GuardFailure::Terminal));
        let mut g = CommitGuardFixture::new(b.clone(), 1, 10).unwrap();
        assert_eq!(g.consume_fixture(&b, 10), Err(GuardFailure::Expired));
    }
    fn unit(id: &str) -> CommitUnit {
        CommitUnit {
            unit_id: id.into(),
            target_digest: "a".repeat(64),
            unit_digest: "b".repeat(64),
            dependencies: vec![],
            guard_policy_ref: "guard".into(),
            postcondition_ref: "post".into(),
            may_alter_later_safety: false,
        }
    }
    #[test]
    fn commit_plan_rejects_cycles_ambiguous_order_and_unqualified_parallelism() {
        let mut p = CommitPlan {
            topology: CommitTopology::SequentialCommitUnits,
            units: vec![unit("a"), unit("b")],
            independence_qualification_ref: None,
            transaction_authority_ref: None,
        };
        p.units[1].dependencies.push("a".into());
        assert!(p.valid_shape());
        p.units[0].dependencies.push("b".into());
        assert!(!p.valid_shape());
        p.units[0].dependencies.clear();
        p.units[1].dependencies.clear();
        p.topology = CommitTopology::ParallelIndependentCommitUnits;
        assert!(!p.valid_shape());
        p.independence_qualification_ref = Some("fixture".into());
        assert!(p.valid_shape());
        p.units[0].may_alter_later_safety = true;
        assert!(!p.valid_shape());
    }
}
