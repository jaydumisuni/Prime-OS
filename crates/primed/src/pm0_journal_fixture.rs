//! Offline PM0 journal fixture, not a production evidence store.
//! Single writer, dedicated private directory, no effects or authorization.
//! SHA-256 checksums detect corruption; no rollback-resistant trust anchor.
//! A reopened journal is reconciliation-only, never an admission/dispatch path.
use prime_contracts::{
    ActionAdmissionBinding, ActionJournalEvent, ActionOutcome, EvidenceStrength, NoEffectOutcome,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use uuid::Uuid;

const MAX_RECORD: usize = 64 * 1024;
const MAX_RECORDS: usize = 4096;
const SCHEMA: &str = "prime.action-journal-fixture.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Admitted,
    Dispatched,
    CommitObserved,
    ReconciliationRequired,
    Final(ActionOutcome),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    binding: ActionAdmissionBinding,
    phase: Phase,
    commit_observed: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum JournalError {
    Io,
    Corrupt,
    Capacity,
    Invalid,
    Duplicate,
    Conflict,
    ReconcileFirst,
    Terminal,
    Poisoned,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordBody {
    schema: String,
    sequence: u32,
    previous_digest: String,
    event: ActionJournalEvent,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    body: RecordBody,
    digest: String,
}

fn checksum(body: &RecordBody) -> Result<String, JournalError> {
    let bytes = serde_json::to_vec(body).map_err(|_| JournalError::Invalid)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn apply(
    states: &mut BTreeMap<Uuid, State>,
    event: &ActionJournalEvent,
) -> Result<(), JournalError> {
    if !event.valid_shape() {
        return Err(JournalError::Invalid);
    }
    let id = event.action_id();
    if let ActionJournalEvent::Admitted { binding } = event {
        if let Some(old) = states.get(&id) {
            return Err(if &old.binding == binding.as_ref() {
                JournalError::Duplicate
            } else {
                JournalError::Conflict
            });
        }
        states.insert(
            id,
            State {
                binding: binding.as_ref().clone(),
                phase: Phase::Admitted,
                commit_observed: false,
            },
        );
        return Ok(());
    }
    let s = states.get_mut(&id).ok_or(JournalError::Invalid)?;
    if matches!(s.phase, Phase::Final(_)) {
        return Err(JournalError::Terminal);
    }
    let next = match event {
        ActionJournalEvent::Dispatched { .. } if s.phase == Phase::Admitted => Phase::Dispatched,
        ActionJournalEvent::CommitObserved { evidence, .. }
            if matches!(s.phase, Phase::Dispatched | Phase::ReconciliationRequired)
                && !matches!(
                    evidence.strength,
                    EvidenceStrength::Unknown
                        | EvidenceStrength::ConflictingEvidence
                        | EvidenceStrength::CurrentStateMatchesNoCausality
                ) =>
        {
            Phase::CommitObserved
        }
        ActionJournalEvent::ReconciliationRequired { .. }
            if matches!(
                s.phase,
                Phase::Admitted | Phase::Dispatched | Phase::CommitObserved
            ) =>
        {
            Phase::ReconciliationRequired
        }
        ActionJournalEvent::NoEffectReconciled {
            outcome, evidence, ..
        } => {
            // Fixture policy requires a specifically qualified causal/no-effect
            // receipt. Mere current-state equality or a generic observation
            // is not a proof that an earlier dispatched effect did not occur.
            if evidence.strength != EvidenceStrength::CausalityProven {
                return Err(JournalError::ReconcileFirst);
            }
            match outcome {
                NoEffectOutcome::CancelledBeforeCommit if !s.commit_observed => {
                    Phase::Final(ActionOutcome::Cancelled)
                }
                NoEffectOutcome::NoChange => Phase::Final(ActionOutcome::NoChange),
                _ => return Err(JournalError::ReconcileFirst),
            }
        }
        ActionJournalEvent::Final {
            outcome, evidence, ..
        } => {
            if *outcome == ActionOutcome::UnknownFinalState {
                Phase::ReconciliationRequired
            } else if matches!(
                evidence.strength,
                EvidenceStrength::Unknown | EvidenceStrength::ConflictingEvidence
            ) {
                return Err(JournalError::ReconcileFirst);
            } else if s.phase == Phase::Admitted
                && matches!(
                    outcome,
                    ActionOutcome::Cancelled | ActionOutcome::NoChange | ActionOutcome::Failed
                )
            {
                Phase::Final(*outcome)
            } else if s.phase == Phase::CommitObserved
                && matches!(
                    outcome,
                    ActionOutcome::Succeeded | ActionOutcome::Failed | ActionOutcome::Partial
                )
            {
                Phase::Final(*outcome)
            } else {
                return Err(JournalError::ReconcileFirst);
            }
        }
        _ => return Err(JournalError::ReconcileFirst),
    };
    if matches!(event, ActionJournalEvent::CommitObserved { .. }) {
        s.commit_observed = true;
    }
    s.phase = next;
    Ok(())
}

pub struct FixtureJournal {
    root: PathBuf,
    states: BTreeMap<Uuid, State>,
    sequence: u32,
    digest: String,
    recovered: bool,
    poisoned: bool,
}

impl FixtureJournal {
    /// Fresh, never-reused fixture directory. The parent must already be a
    /// trusted, exclusive fixture workspace. Not an untrusted path API.
    pub fn create(root: &Path) -> Result<Self, JournalError> {
        fs::DirBuilder::new()
            .mode(0o700)
            .create(root)
            .map_err(|_| JournalError::Io)?;
        File::open(root.parent().ok_or(JournalError::Invalid)?)
            .and_then(|f| f.sync_all())
            .map_err(|_| JournalError::Io)?;
        Ok(Self {
            root: root.into(),
            states: BTreeMap::new(),
            sequence: 0,
            digest: "0".repeat(64),
            recovered: false,
            poisoned: false,
        })
    }

    pub fn recover(root: &Path) -> Result<Self, JournalError> {
        let m = fs::symlink_metadata(root).map_err(|_| JournalError::Io)?;
        if !m.is_dir() || m.file_type().is_symlink() {
            return Err(JournalError::Corrupt);
        }
        let mut paths = Vec::new();
        for entry in fs::read_dir(root).map_err(|_| JournalError::Io)? {
            if paths.len() >= MAX_RECORDS {
                return Err(JournalError::Capacity);
            }
            paths.push(entry.map_err(|_| JournalError::Io)?.path());
        }
        paths.sort();
        let mut j = Self {
            root: root.into(),
            states: BTreeMap::new(),
            sequence: 0,
            digest: "0".repeat(64),
            recovered: true,
            poisoned: false,
        };
        for path in paths {
            let expected = j.sequence + 1;
            if path.file_name().and_then(|v| v.to_str())
                != Some(format!("{expected:08}.json").as_str())
            {
                return Err(JournalError::Corrupt);
            }
            let m = fs::symlink_metadata(&path).map_err(|_| JournalError::Io)?;
            if !m.is_file() || m.file_type().is_symlink() || m.len() > MAX_RECORD as u64 {
                return Err(JournalError::Corrupt);
            }
            let mut bytes = Vec::new();
            File::open(&path)
                .map_err(|_| JournalError::Io)?
                .take((MAX_RECORD + 1) as u64)
                .read_to_end(&mut bytes)
                .map_err(|_| JournalError::Io)?;
            if bytes.len() > MAX_RECORD {
                return Err(JournalError::Corrupt);
            }
            let r: Record = serde_json::from_slice(&bytes).map_err(|_| JournalError::Corrupt)?;
            if r.body.schema != SCHEMA
                || r.body.sequence != expected
                || r.body.previous_digest != j.digest
                || checksum(&r.body).map_err(|_| JournalError::Corrupt)? != r.digest
            {
                return Err(JournalError::Corrupt);
            }
            apply(&mut j.states, &r.body.event).map_err(|_| JournalError::Corrupt)?;
            j.sequence = expected;
            j.digest = r.digest;
        }
        Ok(j)
    }

    pub fn phase(&self, id: Uuid) -> Option<Phase> {
        if self.poisoned {
            return Some(Phase::ReconciliationRequired);
        }
        self.states.get(&id).map(|s| {
            if self.recovered && !matches!(s.phase, Phase::Final(_)) {
                Phase::ReconciliationRequired
            } else {
                s.phase
            }
        })
    }

    /// Persist then publish the in-memory transition. No caller may interpret
    /// this as permission to dispatch a real effect. Failed I/O poisons this
    /// instance; caller must recover/reconcile, never retry the write blindly.
    pub fn append(&mut self, event: ActionJournalEvent) -> Result<(), JournalError> {
        if self.poisoned {
            return Err(JournalError::Poisoned);
        }
        if self.recovered
            && matches!(
                event,
                ActionJournalEvent::Admitted { .. } | ActionJournalEvent::Dispatched { .. }
            )
        {
            return Err(JournalError::ReconcileFirst);
        }
        if self.sequence as usize >= MAX_RECORDS {
            return Err(JournalError::Capacity);
        }
        let mut next = self.states.clone();
        apply(&mut next, &event)?;
        let body = RecordBody {
            schema: SCHEMA.into(),
            sequence: self.sequence + 1,
            previous_digest: self.digest.clone(),
            event,
        };
        let digest = checksum(&body)?;
        let r = Record { body, digest };
        let bytes = serde_json::to_vec(&r).map_err(|_| JournalError::Invalid)?;
        if bytes.len() > MAX_RECORD {
            return Err(JournalError::Capacity);
        }
        let path = self.root.join(format!("{:08}.json", r.body.sequence));
        let result = (|| -> std::io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            File::open(&self.root)?.sync_all()
        })();
        if result.is_err() {
            self.poisoned = true;
            return Err(JournalError::Io);
        }
        self.sequence = r.body.sequence;
        self.digest = r.digest;
        self.states = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prime_contracts::{
        AuthorizationCutover, ControlSessionBinding, DisconnectScope, QualifiedEvidenceRef,
        ReplayClass,
    };
    fn admission() -> ActionAdmissionBinding {
        let id = Uuid::from_u128;
        ActionAdmissionBinding {
            action_id: id(1),
            session: ControlSessionBinding {
                host_id: id(2),
                lineage_id: id(3),
                generation_id: "g".into(),
                boot_epoch: "b".into(),
                core_epoch: "c".into(),
                security_epoch: "s".into(),
                auth_epoch: "a".into(),
                principal_id: id(4),
                login_session_id: id(5),
                client_instance_id: id(6),
                workload_instance_id: id(7),
                control_session_id: id(8),
                control_incarnation: id(9),
                transport_incarnation: id(10),
                clock_domain: id(11),
            },
            descriptor_id: "fixture.action".into(),
            descriptor_version: "1".into(),
            bundle_generation: "cab".into(),
            request_digest: "a".repeat(64),
            target_digest: "b".repeat(64),
            preflight_digest: "e".repeat(64),
            consent_semantic_digest: "f".repeat(64),
            world_fence_digest: "c".repeat(64),
            obligation_digest: "d".repeat(64),
            obligation_resolution_ref: "oblig".into(),
            closure_certificate_refs: vec![],
            authorization_decision_ref: "decision".into(),
            support_assessment_ref: "support".into(),
            evidence_reservation_ref: "reserve".into(),
            audit_reservation_ref: "audit".into(),
            commit_guard_policy_ref: "guard".into(),
            replay: ReplayClass::QueryableByActionId,
            cutover: AuthorizationCutover::SecurityFenceUntilCommit,
            expected_disconnect: DisconnectScope::None,
        }
    }
    fn admit() -> ActionJournalEvent {
        ActionJournalEvent::Admitted {
            binding: Box::new(admission()),
        }
    }
    fn dispatch() -> ActionJournalEvent {
        ActionJournalEvent::Dispatched {
            action_id: admission().action_id,
            dispatch_ref: "dispatch".into(),
        }
    }
    fn evidence() -> QualifiedEvidenceRef {
        QualifiedEvidenceRef {
            record_ref: "record".into(),
            qualification_ref: "fixture-qualification".into(),
            strength: EvidenceStrength::CoreObserved,
        }
    }
    #[test]
    fn durable_admission_and_duplicate_conflict() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("journal");
        let mut j = FixtureJournal::create(&root).unwrap();
        assert_eq!(j.append(dispatch()), Err(JournalError::Invalid));
        j.append(admit()).unwrap();
        assert!(root.join("00000001.json").is_file());
        assert_eq!(j.append(admit()), Err(JournalError::Duplicate));
        let mut a = admission();
        a.request_digest = "e".repeat(64);
        assert_eq!(
            j.append(ActionJournalEvent::Admitted {
                binding: Box::new(a)
            }),
            Err(JournalError::Conflict)
        );
        j.append(dispatch()).unwrap();
        assert_eq!(j.append(dispatch()), Err(JournalError::ReconcileFirst));
        let mut recovered = FixtureJournal::recover(&root).unwrap();
        assert_eq!(
            recovered.phase(admission().action_id),
            Some(Phase::ReconciliationRequired)
        );
        assert_eq!(
            recovered.append(dispatch()),
            Err(JournalError::ReconcileFirst)
        );
        assert_eq!(recovered.append(admit()), Err(JournalError::ReconcileFirst));
    }
    #[test]
    fn unknown_outcome_fences_retry_and_reconciliation_can_append_evidence() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("journal");
        let mut j = FixtureJournal::create(&root).unwrap();
        let id = admission().action_id;
        j.append(admit()).unwrap();
        j.append(dispatch()).unwrap();
        j.append(ActionJournalEvent::Final {
            action_id: id,
            outcome: ActionOutcome::UnknownFinalState,
            evidence: evidence(),
        })
        .unwrap();
        assert_eq!(j.phase(id), Some(Phase::ReconciliationRequired));
        assert_eq!(j.append(dispatch()), Err(JournalError::ReconcileFirst));
        j.append(ActionJournalEvent::CommitObserved {
            action_id: id,
            evidence: evidence(),
        })
        .unwrap();
        j.append(ActionJournalEvent::Final {
            action_id: id,
            outcome: ActionOutcome::Succeeded,
            evidence: evidence(),
        })
        .unwrap();
        assert_eq!(j.phase(id), Some(Phase::Final(ActionOutcome::Succeeded)));
        assert_eq!(j.append(dispatch()), Err(JournalError::Terminal));
        assert_eq!(
            FixtureJournal::recover(&root).unwrap().phase(id),
            Some(Phase::Final(ActionOutcome::Succeeded))
        );
    }
    #[test]
    fn corruption_gap_and_failed_write_are_not_green() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("journal");
        let mut j = FixtureJournal::create(&root).unwrap();
        j.append(admit()).unwrap();
        j.append(dispatch()).unwrap();
        fs::write(root.join("00000002.json"), b"broken").unwrap();
        assert!(matches!(
            FixtureJournal::recover(&root),
            Err(JournalError::Corrupt)
        ));
        fs::remove_file(root.join("00000001.json")).unwrap();
        assert!(matches!(
            FixtureJournal::recover(&root),
            Err(JournalError::Corrupt)
        ));
        let root2 = d.path().join("collision");
        let mut j = FixtureJournal::create(&root2).unwrap();
        fs::write(root2.join("00000001.json"), b"preexisting").unwrap();
        assert_eq!(j.append(admit()), Err(JournalError::Io));
        assert_eq!(j.append(admit()), Err(JournalError::Poisoned));
    }
    #[test]
    fn qualified_no_effect_reconciliation_finalizes_after_dispatch_or_recovery() {
        for (outcome, expected) in [
            (NoEffectOutcome::NoChange, ActionOutcome::NoChange),
            (
                NoEffectOutcome::CancelledBeforeCommit,
                ActionOutcome::Cancelled,
            ),
        ] {
            let d = tempfile::tempdir().unwrap();
            let root = d.path().join("journal");
            let mut j = FixtureJournal::create(&root).unwrap();
            let id = admission().action_id;
            j.append(admit()).unwrap();
            j.append(dispatch()).unwrap();
            j.append(ActionJournalEvent::Final {
                action_id: id,
                outcome: ActionOutcome::UnknownFinalState,
                evidence: evidence(),
            })
            .unwrap();
            drop(j);
            let mut j = FixtureJournal::recover(&root).unwrap();
            let weak = ActionJournalEvent::NoEffectReconciled {
                action_id: id,
                outcome,
                evidence: evidence(),
            };
            assert_eq!(j.append(weak), Err(JournalError::ReconcileFirst));
            let mut qualified = evidence();
            qualified.strength = EvidenceStrength::CausalityProven;
            j.append(ActionJournalEvent::NoEffectReconciled {
                action_id: id,
                outcome,
                evidence: qualified,
            })
            .unwrap();
            assert_eq!(j.phase(id), Some(Phase::Final(expected)));
            assert_eq!(
                FixtureJournal::recover(&root).unwrap().phase(id),
                Some(Phase::Final(expected))
            );
        }
    }

    #[test]
    fn cancellation_cannot_erase_prior_commit_but_qualified_no_change_can_finalize() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("journal");
        let mut j = FixtureJournal::create(&root).unwrap();
        let id = admission().action_id;
        j.append(admit()).unwrap();
        j.append(dispatch()).unwrap();
        j.append(ActionJournalEvent::CommitObserved {
            action_id: id,
            evidence: evidence(),
        })
        .unwrap();
        j.append(ActionJournalEvent::ReconciliationRequired {
            action_id: id,
            reason: "fixture".into(),
        })
        .unwrap();
        drop(j);
        let mut j = FixtureJournal::recover(&root).unwrap();
        let mut qualified = evidence();
        qualified.strength = EvidenceStrength::CausalityProven;
        assert_eq!(
            j.append(ActionJournalEvent::NoEffectReconciled {
                action_id: id,
                outcome: NoEffectOutcome::CancelledBeforeCommit,
                evidence: qualified.clone()
            }),
            Err(JournalError::ReconcileFirst)
        );
        j.append(ActionJournalEvent::NoEffectReconciled {
            action_id: id,
            outcome: NoEffectOutcome::NoChange,
            evidence: qualified,
        })
        .unwrap();
        assert_eq!(j.phase(id), Some(Phase::Final(ActionOutcome::NoChange)));
    }

    #[test]
    fn no_final_success_from_admission_or_unknown_evidence() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("journal");
        let mut j = FixtureJournal::create(&root).unwrap();
        j.append(admit()).unwrap();
        let id = admission().action_id;
        assert_eq!(
            j.append(ActionJournalEvent::Final {
                action_id: id,
                outcome: ActionOutcome::Succeeded,
                evidence: evidence()
            }),
            Err(JournalError::ReconcileFirst)
        );
        j.append(dispatch()).unwrap();
        let mut e = evidence();
        e.strength = EvidenceStrength::Unknown;
        assert_eq!(
            j.append(ActionJournalEvent::CommitObserved {
                action_id: id,
                evidence: e
            }),
            Err(JournalError::ReconcileFirst)
        );
    }
}
