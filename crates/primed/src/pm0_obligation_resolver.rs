//! Candidate Core-owned deterministic resolution of a *qualified* closed
//! obligation universe. No positive result is a grant. Call only with
//! current mechanically verified authority data and under the decision-world
//! fence. The verifier must independently qualify each closure and verdict.
use prime_contracts::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

const MAX_SOURCES: usize = 32;
const MAX_RULES: usize = 256;
const MAX_DEPS: usize = 32;
const MAX_STRATUM: u8 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionError {
    Invalid,
    Incomplete,
    Stale,
    Graph,
    Denied,
    Unknown,
}

fn token(v: &str) -> bool {
    !v.is_empty() && v.len() <= 1024 && !v.chars().any(char::is_control)
}
fn binding(b: &ObligationSourceBinding) -> bool {
    !b.authority_id.is_nil() && token(&b.incarnation) && token(&b.revision)
}
fn digest<T: serde::Serialize>(v: &T) -> Result<String, ResolutionError> {
    let bytes = canonical_pm0_bytes(v).map_err(|_| ResolutionError::Invalid)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}
fn closure(
    c: &ClosureCertificate,
    q: &ClosureQualification,
    kind: &str,
    op: &str,
    scope: &str,
    revision: &str,
    clock: Uuid,
    now: u64,
) -> bool {
    c.collection_kind == kind
        && c.operation == op
        && c.scope == scope
        && c.compare_exact(q, revision, clock, now) == ClosureComparison::EligibleForVerification
}
/// Caller must verify the certificates' actual witnesses and evaluated
/// evidence before invoking this routine. It cannot manufacture completeness
/// by giving an empty expected source list or selecting a subset of rules.
pub fn resolve_obligations(
    world: &ObligationUniverse,
    evaluated: &[ObligationEvaluation],
    clock: Uuid,
    now: u64,
) -> Result<ObligationResolutionReceipt, ResolutionError> {
    use ResolutionError::*;
    if world.candidate_id.is_nil()
        || clock.is_nil()
        || [
            &world.operation,
            &world.scope,
            &world.bundle_generation,
            &world.registry_revision,
        ]
        .iter()
        .any(|v| !token(v))
        || world.expected_sources.is_empty()
        || world.expected_sources.len() > MAX_SOURCES
        || world.sources.len() > MAX_SOURCES
        || evaluated.len() > MAX_RULES
    {
        return Err(Invalid);
    }
    if !closure(
        &world.source_registry_closure,
        &world.source_registry_qualification,
        "obligation-source-registry",
        &world.operation,
        &world.scope,
        &world.registry_revision,
        clock,
        now,
    ) {
        return Err(Incomplete);
    }
    // Require canonical ordering and unique identities. No implicit
    // first-match or sorting ambiguous duplicates away.
    if world.expected_sources.iter().any(|s| !binding(s))
        || world
            .expected_sources
            .windows(2)
            .any(|s| s[0].authority_id >= s[1].authority_id)
        || world.sources.len() != world.expected_sources.len()
    {
        return Err(Incomplete);
    }
    let mut rules = BTreeMap::new();
    let mut certificates = BTreeSet::from([world.source_registry_closure.certificate_id]);
    for (source, expected) in world.sources.iter().zip(&world.expected_sources) {
        if &source.binding != expected {
            return Err(Stale);
        }
        let c = &source.closure;
        if c.authority_id != expected.authority_id
            || c.authority_epoch != expected.incarnation
            || !certificates.insert(c.certificate_id)
            || !closure(
                c,
                &source.qualification,
                "obligation-rules",
                &world.operation,
                &world.scope,
                &expected.revision,
                clock,
                now,
            )
        {
            return Err(Incomplete);
        }
        if source.rules.len() > MAX_RULES
            || source
                .rules
                .windows(2)
                .any(|r| r[0].rule_id >= r[1].rule_id)
        {
            return Err(Invalid);
        }
        for rule in &source.rules {
            if rules.len() >= MAX_RULES
                || !token(&rule.rule_id)
                || &rule.source != expected
                || rule.stratum > MAX_STRATUM
                || rule.dependencies.len() > MAX_DEPS
                || rule.dependencies.windows(2).any(|d| d[0] >= d[1])
                || rule.fence.obligation_id != rule.rule_id
                || rule.fence.authority_id != expected.authority_id
                || rule.fence.authority_incarnation != expected.incarnation
                || !token(&rule.fence.revision)
                || rule.fence.coherence == CoherenceMode::HistoricalOnly
                || rules.insert(rule.rule_id.as_str(), rule).is_some()
            {
                return Err(Invalid);
            }
        }
    }
    if rules.is_empty() {
        return Err(Incomplete);
    }
    // Strictly lower-stratum dependencies prove acyclicity and bound depth.
    for rule in rules.values() {
        for dep in &rule.dependencies {
            let d = rules.get(dep.as_str()).ok_or(Graph)?;
            if d.stratum >= rule.stratum {
                return Err(Graph);
            }
        }
    }
    if evaluated.len() != rules.len() || evaluated.windows(2).any(|e| e[0].rule_id >= e[1].rule_id)
    {
        return Err(Incomplete);
    }
    let universe_digest = digest(&("prime.obligation-universe.v1", world))?;
    for ((id, rule), evaluation) in rules.iter().zip(evaluated) {
        if *id != evaluation.rule_id
            || evaluation.universe_digest != universe_digest
            || rule.source != evaluation.source
            || !token(&evaluation.evidence_ref)
        {
            return Err(Stale);
        }
    }
    // Every potential mandatory instance must have a qualified applicability
    // or positive result. UNKNOWN never collapses into not-applicable.
    if evaluated.iter().any(|e| e.verdict == RuleVerdict::Denied) {
        return Err(Denied);
    }
    if evaluated.iter().any(|e| e.verdict == RuleVerdict::Unknown) {
        return Err(Unknown);
    }
    let resolution_digest = digest(&(
        "prime.obligation-resolution.v1",
        &universe_digest,
        evaluated,
    ))?;
    Ok(ObligationResolutionReceipt {
        candidate_id: world.candidate_id,
        operation: world.operation.clone(),
        scope: world.scope.clone(),
        bundle_generation: world.bundle_generation.clone(),
        registry_revision: world.registry_revision.clone(),
        universe_digest,
        resolution_digest,
        evaluations: evaluated.to_vec(),
    })
}

/// Commit/release must resolve the *whole current universe*, not just the
/// prior set. This detects newly applicable rules, revisions or witnesses.
pub fn recheck_resolution(
    prior: &ObligationResolutionReceipt,
    current: &ObligationUniverse,
    evaluated: &[ObligationEvaluation],
    clock: Uuid,
    now: u64,
) -> Result<(), ResolutionError> {
    let next = resolve_obligations(current, evaluated, clock, now)?;
    if &next != prior {
        return Err(ResolutionError::Stale);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }
    fn cert(
        n: u128,
        authority: Uuid,
        kind: &str,
        rev: &str,
    ) -> (ClosureCertificate, ClosureQualification) {
        let q = ClosureQualification {
            qualification_id: id(n),
            authority_id: authority,
            authority_epoch: "epoch".into(),
            collection_kind: kind.into(),
            operation: "stop".into(),
            scope: "fixture".into(),
            enumeration_method: "registry".into(),
            maximum_grade: ClosureGrade::Exact,
            state: QualificationState::Active,
        };
        let c = ClosureCertificate {
            certificate_id: id(n + 1),
            qualification_id: q.qualification_id,
            authority_id: authority,
            authority_epoch: q.authority_epoch.clone(),
            collection_kind: kind.into(),
            operation: q.operation.clone(),
            scope: q.scope.clone(),
            enumeration_method: q.enumeration_method.clone(),
            universe_revision: rev.into(),
            witness_ref: "qualified-fixture-witness".into(),
            grade: ClosureGrade::Exact,
            clock_domain: id(99),
            expiry_tick: "20".into(),
        };
        (c, q)
    }
    fn fixture() -> (ObligationUniverse, Vec<ObligationEvaluation>) {
        let b = ObligationSourceBinding {
            authority_id: id(3),
            incarnation: "epoch".into(),
            revision: "r1".into(),
        };
        let (c, q) = cert(10, id(1), "obligation-source-registry", "registry-1");
        let (sc, sq) = cert(20, b.authority_id, "obligation-rules", &b.revision);
        let rules = ["a", "b"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| ObligationRule {
                rule_id: name.into(),
                source: b.clone(),
                stratum: i as u8,
                dependencies: if i == 0 { vec![] } else { vec!["a".into()] },
                fence: SafetyInputFence {
                    obligation_id: name.into(),
                    authority_id: b.authority_id,
                    authority_incarnation: b.incarnation.clone(),
                    revision: "fact".into(),
                    coherence: CoherenceMode::CoreAtomic,
                    horizon: ValidityHorizon::ValidUntilCommit,
                },
            })
            .collect();
        let world = ObligationUniverse {
            candidate_id: id(50),
            operation: "stop".into(),
            scope: "fixture".into(),
            bundle_generation: "cab".into(),
            registry_revision: "registry-1".into(),
            expected_sources: vec![b.clone()],
            source_registry_closure: c,
            source_registry_qualification: q,
            sources: vec![ObligationSource {
                binding: b.clone(),
                closure: sc,
                qualification: sq,
                rules,
            }],
        };
        let ud = digest(&("prime.obligation-universe.v1", &world)).unwrap();
        let e = ["a", "b"]
            .into_iter()
            .map(|v| ObligationEvaluation {
                universe_digest: ud.clone(),
                rule_id: v.into(),
                source: b.clone(),
                verdict: RuleVerdict::Satisfied,
                evidence_ref: "verified-fixture".into(),
            })
            .collect();
        (world, e)
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn compose_approval_closed_obligations_and_durable_journal() {
        use crate::pm0_approval_registry::ApprovalRegistry;
        use crate::pm0_journal_fixture::{FixtureJournal, JournalError, Phase};
        use std::time::Duration;
        let (mut w, mut evaluations) = fixture();
        let target = "a".repeat(64);
        w.scope = target.clone();
        w.source_registry_closure.scope = target.clone();
        w.source_registry_qualification.scope = target.clone();
        for source in &mut w.sources {
            source.closure.scope = target.clone();
            source.qualification.scope = target.clone();
        }
        let ud = digest(&("prime.obligation-universe.v1", &w)).unwrap();
        for e in &mut evaluations {
            e.universe_digest = ud.clone();
        }
        let resolution = resolve_obligations(&w, &evaluations, id(99), 1).unwrap();
        let session = ControlSessionBinding {
            host_id: id(101),
            lineage_id: id(102),
            generation_id: "g".into(),
            boot_epoch: "b".into(),
            core_epoch: "c".into(),
            security_epoch: "s".into(),
            auth_epoch: "a".into(),
            principal_id: id(103),
            login_session_id: id(104),
            client_instance_id: id(105),
            workload_instance_id: id(106),
            control_session_id: id(107),
            control_incarnation: id(108),
            transport_incarnation: id(109),
            clock_domain: id(110),
        };
        let purpose = ApprovalPurpose {
            candidate_id: w.candidate_id,
            session: session.clone(),
            permission: PermissionFamily::WorkloadControl,
            descriptor_id: w.operation.clone(),
            descriptor_version: "1".into(),
            bundle_generation: w.bundle_generation.clone(),
            target_digest: target,
            request_digest: "b".repeat(64),
            preflight_digest: "c".repeat(64),
            consent_semantic_digest: "d".repeat(64),
            policy_revision: "policy".into(),
            security_state_version: "security".into(),
            required_assurance: AssuranceKind::TrustedLocalUserPresence,
            interaction_provider_id: id(111),
            issuer_id: id(112),
            issuer_epoch: "issuer".into(),
        };
        let decision = DecisionWorldFence {
            action_id: w.candidate_id,
            host_id: session.host_id,
            core_epoch: session.core_epoch.clone(),
            security_state_version: purpose.security_state_version.clone(),
            control_session_revision: "session".into(),
            bundle_generation: w.bundle_generation.clone(),
            inputs: w.sources[0].rules.iter().map(|r| r.fence.clone()).collect(),
        };
        let mut approval = ApprovalRegistry::new();
        let grant = approval
            .record_verified_issuer_approval(
                ApprovalReceipt {
                    challenge_id: id(113),
                    purpose: purpose.clone(),
                    assurance: purpose.required_assurance,
                    trusted_render_receipt_ref: "fixture-render".into(),
                    trusted_input_receipt_ref: "fixture-input".into(),
                    issuer_authentication_ref: "fixture-issuer".into(),
                },
                Duration::from_secs(10),
            )
            .unwrap();
        let mut certs = vec![
            w.source_registry_closure.certificate_id.to_string(),
            w.sources[0].closure.certificate_id.to_string(),
        ];
        certs.sort();
        let binding = ActionAdmissionBinding {
            action_id: w.candidate_id,
            session: session.clone(),
            descriptor_id: purpose.descriptor_id.clone(),
            descriptor_version: purpose.descriptor_version.clone(),
            bundle_generation: w.bundle_generation.clone(),
            request_digest: purpose.request_digest.clone(),
            target_digest: purpose.target_digest.clone(),
            preflight_digest: purpose.preflight_digest.clone(),
            consent_semantic_digest: purpose.consent_semantic_digest.clone(),
            world_fence_digest: digest(&("prime.decision-world-fence.v1", &decision)).unwrap(),
            obligation_digest: resolution.universe_digest.clone(),
            obligation_resolution_ref: resolution.resolution_digest.clone(),
            closure_certificate_refs: certs,
            authorization_decision_ref: grant.to_string(),
            support_assessment_ref: "fixture-support".into(),
            evidence_reservation_ref: "fixture-reservation".into(),
            audit_reservation_ref: "fixture-audit".into(),
            commit_guard_policy_ref: "fixture-guard".into(),
            replay: ReplayClass::QueryableByActionId,
            cutover: AuthorizationCutover::SecurityFenceUntilCommit,
            expected_disconnect: DisconnectScope::None,
        };
        let mut tampered = binding.clone();
        tampered.preflight_digest = "e".repeat(64);
        assert_eq!(
            check_admission_binding(
                &tampered,
                &purpose,
                &w,
                &resolution,
                &decision,
                &evaluations,
                id(99),
                1
            ),
            Err(ResolutionError::Stale)
        );
        let mut missing = decision.clone();
        missing.inputs.pop();
        let mut tampered = binding.clone();
        tampered.world_fence_digest = digest(&("prime.decision-world-fence.v1", &missing)).unwrap();
        assert_eq!(
            check_admission_binding(
                &tampered,
                &purpose,
                &w,
                &resolution,
                &missing,
                &evaluations,
                id(99),
                1
            ),
            Err(ResolutionError::Incomplete)
        );
        check_admission_binding(
            &binding,
            &purpose,
            &w,
            &resolution,
            &decision,
            &evaluations,
            id(99),
            1,
        )
        .unwrap();
        let redeemed = approval
            .redeem(
                grant,
                &session,
                &purpose,
                &purpose,
                LoginState::ActiveUnlocked,
                ControlSessionState::Active,
                ControlBundleState::Active,
            )
            .unwrap();
        assert_eq!(
            redeemed.evidence().0.to_string(),
            binding.authorization_decision_ref
        );
        assert_eq!(redeemed.evidence().2, &purpose);
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("journal");
        let mut journal = FixtureJournal::create(&root).unwrap();
        journal
            .append(ActionJournalEvent::Admitted {
                binding: Box::new(binding.clone()),
            })
            .unwrap();
        assert_eq!(journal.phase(binding.action_id), Some(Phase::Admitted));
        assert_eq!(
            journal.append(ActionJournalEvent::Admitted {
                binding: Box::new(binding.clone())
            }),
            Err(JournalError::Duplicate)
        );
        assert!(approval
            .redeem(
                grant,
                &session,
                &purpose,
                &purpose,
                LoginState::ActiveUnlocked,
                ControlSessionState::Active,
                ControlBundleState::Active
            )
            .is_err());
        let recovered = FixtureJournal::recover(&root).unwrap();
        assert_eq!(
            recovered.phase(binding.action_id),
            Some(Phase::ReconciliationRequired)
        );
    }

    #[test]
    fn exact_closed_resolution_and_stale_world() {
        let (mut w, e) = fixture();
        let r = resolve_obligations(&w, &e, id(99), 1).unwrap();
        assert_eq!(recheck_resolution(&r, &w, &e, id(99), 2), Ok(()));
        w.sources[0].rules[0].fence.revision = "changed".into();
        assert_eq!(
            recheck_resolution(&r, &w, &e, id(99), 2),
            Err(ResolutionError::Stale)
        );
        assert_eq!(
            resolve_obligations(&w, &e, id(99), 20),
            Err(ResolutionError::Incomplete)
        );
    }
    #[test]
    fn missing_source_unknown_rule_and_cycles_fail_closed() {
        let (mut w, mut e) = fixture();
        assert_eq!(
            resolve_obligations(&w, &e[..1], id(99), 1),
            Err(ResolutionError::Incomplete)
        );
        e[0].verdict = RuleVerdict::Unknown;
        assert_eq!(
            resolve_obligations(&w, &e, id(99), 1),
            Err(ResolutionError::Unknown)
        );
        e[0].verdict = RuleVerdict::NotApplicable;
        assert!(resolve_obligations(&w, &e, id(99), 1).is_ok());
        w.sources[0].rules[0].dependencies = vec!["b".into()];
        assert_eq!(
            resolve_obligations(&w, &e, id(99), 1),
            Err(ResolutionError::Graph)
        );
        w.sources.clear();
        assert_eq!(
            resolve_obligations(&w, &e, id(99), 1),
            Err(ResolutionError::Incomplete)
        );
    }
    #[test]
    fn qualification_revocation_and_foreign_verdict() {
        let (mut w, mut e) = fixture();
        e[0].source.revision = "stale".into();
        assert_eq!(
            resolve_obligations(&w, &e, id(99), 1),
            Err(ResolutionError::Stale)
        );
        w.sources[0].qualification.state = QualificationState::Revoked;
        assert_eq!(
            resolve_obligations(&w, &e, id(99), 1),
            Err(ResolutionError::Incomplete)
        );
    }
}

/// Necessary exact cross-contract checks before a durable admission.
/// Consumes no approval and produces no authorization. The caller still
/// owes trusted source qualification, reservations, issuer verification and
/// a coherent admission boundary. Scope is a typed target digest here.
pub fn check_admission_binding(
    admission: &ActionAdmissionBinding,
    purpose: &ApprovalPurpose,
    world: &ObligationUniverse,
    resolution: &ObligationResolutionReceipt,
    decision: &DecisionWorldFence,
    evaluated: &[ObligationEvaluation],
    clock: Uuid,
    now: u64,
) -> Result<(), ResolutionError> {
    use ResolutionError::*;
    if !admission.valid_shape() || !purpose.valid_shape() || !decision.valid_shape() {
        return Err(Invalid);
    }
    if admission.action_id != purpose.candidate_id
        || admission.action_id != world.candidate_id
        || admission.action_id != decision.action_id
        || admission.session != purpose.session
        || admission.session.host_id != decision.host_id
        || admission.session.core_epoch != decision.core_epoch
        || purpose.security_state_version != decision.security_state_version
        || admission.descriptor_id != purpose.descriptor_id
        || admission.descriptor_id != world.operation
        || admission.descriptor_version != purpose.descriptor_version
        || admission.bundle_generation != purpose.bundle_generation
        || admission.bundle_generation != world.bundle_generation
        || admission.bundle_generation != decision.bundle_generation
        || admission.target_digest != purpose.target_digest
        || admission.target_digest != world.scope
        || admission.request_digest != purpose.request_digest
        || admission.preflight_digest != purpose.preflight_digest
        || admission.consent_semantic_digest != purpose.consent_semantic_digest
        || admission.obligation_digest != resolution.universe_digest
        || admission.obligation_resolution_ref != resolution.resolution_digest
        || admission.world_fence_digest != digest(&("prime.decision-world-fence.v1", decision))?
    {
        return Err(Stale);
    }
    recheck_resolution(resolution, world, evaluated, clock, now)?;
    let mut expected = world
        .sources
        .iter()
        .flat_map(|s| s.rules.iter().map(|r| r.fence.clone()))
        .collect::<Vec<_>>();
    expected.sort_by(|a, b| a.obligation_id.cmp(&b.obligation_id));
    if decision.inputs != expected {
        return Err(Incomplete);
    }
    let mut certs = vec![world.source_registry_closure.certificate_id.to_string()];
    certs.extend(
        world
            .sources
            .iter()
            .map(|s| s.closure.certificate_id.to_string()),
    );
    certs.sort();
    if admission.closure_certificate_refs != certs {
        return Err(Incomplete);
    }
    Ok(())
}
