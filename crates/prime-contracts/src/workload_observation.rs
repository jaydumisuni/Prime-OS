//! PM0 candidate: workload, placement, process and service observation identities.
//! This module never resolves native PIDs into authority or performs effects.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

fn token(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}
fn ids(values: &[Uuid]) -> bool {
    values.iter().all(|v| !v.is_nil())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkloadDomain {
    pub host_id: Uuid,
    pub lineage_id: Uuid,
    pub generation_id: String,
    pub boot_epoch: String,
    pub core_epoch: String,
    pub execution_domain_id: Uuid,
}

impl WorkloadDomain {
    pub fn valid_shape(&self) -> bool {
        ids(&[self.host_id, self.lineage_id, self.execution_domain_id])
            && [&self.generation_id, &self.boot_epoch, &self.core_epoch]
                .iter()
                .all(|s| token(s))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExecutionLayerKind {
    Host,
    Provider,
    VirtualMachine,
    Container,
    Runtime,
    ProcessDomain,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionLayer {
    pub layer_id: Uuid,
    pub kind: ExecutionLayerKind,
    pub provider_id: Option<String>,
    pub provider_epoch: Option<String>,
    pub clock_domain: Option<Uuid>,
    pub observation_scope: Option<String>,
    // This is a source-owned precondition reference, not a grant.
    pub fence_revision: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionPlacement {
    pub domain: WorkloadDomain,
    pub placement_revision: String,
    pub layers: Vec<ExecutionLayer>,
}

impl ExecutionPlacement {
    pub fn valid_shape(&self) -> bool {
        if !self.domain.valid_shape()
            || !token(&self.placement_revision)
            || self.layers.is_empty()
            || self.layers.len() > 16
            || self.layers[0].kind != ExecutionLayerKind::Host
            || self.layers[0].layer_id != self.domain.host_id
        {
            return false;
        }
        let mut seen = BTreeSet::new();
        self.layers.iter().enumerate().all(|(i, l)| {
            !l.layer_id.is_nil()
                && seen.insert(l.layer_id)
                && (i == 0 || l.kind != ExecutionLayerKind::Host)
                && l.provider_id.is_some() == l.provider_epoch.is_some()
                && (l.kind != ExecutionLayerKind::Provider || l.provider_id.is_some())
                && [
                    &l.provider_id,
                    &l.provider_epoch,
                    &l.observation_scope,
                    &l.fence_revision,
                ]
                .into_iter()
                .flatten()
                .all(|s| token(s))
                && l.clock_domain.is_none_or(|v| !v.is_nil())
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WorkloadLifecycle {
    Admitted,
    Starting,
    Running,
    Suspended,
    Stopping,
    Completed,
    Failed,
    Interrupted,
    LostOrUnknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WorkloadCompletion {
    Succeeded,
    Failed,
    Terminated,
    Crashed,
    Interrupted,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum WorkloadActor {
    Human {
        principal_id: Uuid,
        client_instance_id: Uuid,
    },
    System {
        authority_id: Uuid,
        authority_epoch: String,
    },
    Unknown,
}
impl WorkloadActor {
    fn valid_shape(&self) -> bool {
        match self {
            Self::Human {
                principal_id,
                client_instance_id,
            } => ids(&[*principal_id, *client_instance_id]),
            Self::System {
                authority_id,
                authority_epoch,
            } => !authority_id.is_nil() && token(authority_epoch),
            Self::Unknown => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkloadObservation {
    pub workload_instance_id: Uuid,
    pub launch_id: Uuid,
    pub application_id: Uuid,
    pub profile_revision: String,
    pub policy_id: Uuid,
    pub policy_revision: String,
    pub owner: WorkloadActor,
    pub initiator: WorkloadActor,
    pub execution_credential_ref: Option<String>,
    pub placement: ExecutionPlacement,
    pub lifecycle_revision: String,
    pub lifecycle: WorkloadLifecycle,
    pub completion: Option<WorkloadCompletion>,
}

impl WorkloadObservation {
    pub fn valid_shape(&self) -> bool {
        let completion_matches = match self.lifecycle {
            WorkloadLifecycle::Completed => matches!(
                self.completion,
                Some(
                    WorkloadCompletion::Succeeded
                        | WorkloadCompletion::Terminated
                        | WorkloadCompletion::Unknown
                )
            ),
            WorkloadLifecycle::Failed => matches!(
                self.completion,
                Some(
                    WorkloadCompletion::Failed
                        | WorkloadCompletion::Crashed
                        | WorkloadCompletion::Unknown
                )
            ),
            WorkloadLifecycle::Interrupted => matches!(
                self.completion,
                Some(WorkloadCompletion::Interrupted | WorkloadCompletion::Unknown)
            ),
            _ => self.completion.is_none(),
        };
        ids(&[
            self.workload_instance_id,
            self.launch_id,
            self.application_id,
            self.policy_id,
        ]) && [
            &self.profile_revision,
            &self.policy_revision,
            &self.lifecycle_revision,
        ]
        .iter()
        .all(|s| token(s))
            && self.owner.valid_shape()
            && self.initiator.valid_shape()
            && self
                .execution_credential_ref
                .as_ref()
                .is_none_or(|s| token(s))
            && self.placement.valid_shape()
            && completion_matches
    }
    /// A prior persisted observation alone cannot establish a live instance
    /// after Core recovery. This candidate preserves the historical record
    /// and exposes an explicit unknown continuity observation.
    pub fn recover_without_continuity(
        &self,
        new_core_epoch: &str,
        new_revision: &str,
    ) -> Option<Self> {
        if !self.valid_shape()
            || !token(new_core_epoch)
            || !token(new_revision)
            || new_core_epoch == self.placement.domain.core_epoch
            || new_revision == self.lifecycle_revision
        {
            return None;
        }
        if matches!(
            self.lifecycle,
            WorkloadLifecycle::Completed
                | WorkloadLifecycle::Failed
                | WorkloadLifecycle::Interrupted
        ) {
            return None; // terminal history stays under its original epoch.
        }
        let mut next = self.clone();
        next.placement.domain.core_epoch = new_core_epoch.into();
        next.lifecycle_revision = new_revision.into();
        next.lifecycle = WorkloadLifecycle::LostOrUnknown;
        next.completion = None;
        // Prior placement/fence material is not current mutation authority.
        for layer in &mut next.placement.layers {
            layer.fence_revision = None;
        }
        Some(next)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum ProcessStartIdentity {
    Native {
        pid_alias: u32,
        start_identity: String,
        handle_revision: String,
    },
    Provider {
        provider_id: String,
        provider_epoch: String,
        object_id: String,
        fence_revision: String,
    },
    Unverified {
        pid_alias: Option<u32>,
    },
}
impl ProcessStartIdentity {
    fn valid_shape(&self) -> bool {
        match self {
            Self::Native {
                pid_alias,
                start_identity,
                handle_revision,
            } => *pid_alias > 0 && token(start_identity) && token(handle_revision),
            Self::Provider {
                provider_id,
                provider_epoch,
                object_id,
                fence_revision,
            } => [provider_id, provider_epoch, object_id, fence_revision]
                .iter()
                .all(|s| token(s)),
            Self::Unverified { pid_alias } => pid_alias.is_none_or(|v| v > 0),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessRevisionSet {
    pub lifecycle: String,
    pub image: String,
    pub credentials: String,
    pub membership: String,
    pub placement: String,
    pub protection: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessObservationIdentity {
    pub domain: WorkloadDomain,
    pub process_instance_id: Uuid,
    pub start: ProcessStartIdentity,
    pub revisions: ProcessRevisionSet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessFenceComparison {
    EligibleForAuthoritativeRecheck,
    WeakIdentity,
    StaleOrDifferent,
    Invalid,
}

impl ProcessObservationIdentity {
    pub fn valid_shape(&self) -> bool {
        let r = &self.revisions;
        self.domain.valid_shape()
            && !self.process_instance_id.is_nil()
            && self.start.valid_shape()
            && [
                &r.lifecycle,
                &r.image,
                &r.credentials,
                &r.membership,
                &r.placement,
                &r.protection,
            ]
            .iter()
            .all(|v| token(v))
    }
    /// Equal metadata is not mechanical verification. Current must be supplied
    /// by the authoritative process owner; recheck at commit is still mandatory.
    pub fn compare_fence(&self, current: &Self) -> ProcessFenceComparison {
        if !self.valid_shape() || !current.valid_shape() {
            return ProcessFenceComparison::Invalid;
        }
        if matches!(self.start, ProcessStartIdentity::Unverified { .. })
            || matches!(current.start, ProcessStartIdentity::Unverified { .. })
        {
            return ProcessFenceComparison::WeakIdentity;
        }
        if self != current {
            return ProcessFenceComparison::StaleOrDifferent;
        }
        ProcessFenceComparison::EligibleForAuthoritativeRecheck
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ServiceActivationPolicy {
    Boot,
    Login,
    OnDemand,
    Event,
    Scheduled,
    Manual,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ServicePersistence {
    Persistent,
    TransientWorkload,
    Session,
    ProviderOwned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceDefinitionObservation {
    pub domain: WorkloadDomain,
    pub definition_id: Uuid,
    pub definition_revision: String,
    pub override_revision: Option<String>,
    pub activation_policy: ServiceActivationPolicy,
    pub persistence: ServicePersistence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum ServiceTarget {
    Definition {
        definition_id: Uuid,
        definition_revision: String,
    },
    Activation {
        definition_id: Uuid,
        definition_revision: String,
        activation_id: Uuid,
        activation_revision: String,
    },
    AllCurrentActivations {
        definition_id: Uuid,
        definition_revision: String,
        universe_revision: String,
        closure_certificate_ref: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    fn domain() -> WorkloadDomain {
        WorkloadDomain {
            host_id: Uuid::from_u128(1),
            lineage_id: Uuid::from_u128(2),
            generation_id: "g".into(),
            boot_epoch: "b".into(),
            core_epoch: "c".into(),
            execution_domain_id: Uuid::from_u128(3),
        }
    }
    fn placement() -> ExecutionPlacement {
        let d = domain();
        ExecutionPlacement {
            layers: vec![
                ExecutionLayer {
                    layer_id: d.host_id,
                    kind: ExecutionLayerKind::Host,
                    provider_id: None,
                    provider_epoch: None,
                    clock_domain: None,
                    observation_scope: None,
                    fence_revision: Some("old".into()),
                },
                ExecutionLayer {
                    layer_id: Uuid::from_u128(4),
                    kind: ExecutionLayerKind::Provider,
                    provider_id: Some("p".into()),
                    provider_epoch: Some("p1".into()),
                    clock_domain: None,
                    observation_scope: None,
                    fence_revision: Some("old".into()),
                },
            ],
            domain: d,
            placement_revision: "p".into(),
        }
    }
    fn process() -> ProcessObservationIdentity {
        ProcessObservationIdentity {
            domain: domain(),
            process_instance_id: Uuid::from_u128(5),
            start: ProcessStartIdentity::Native {
                pid_alias: 42,
                start_identity: "start".into(),
                handle_revision: "handle".into(),
            },
            revisions: ProcessRevisionSet {
                lifecycle: "a".into(),
                image: "b".into(),
                credentials: "c".into(),
                membership: "d".into(),
                placement: "e".into(),
                protection: "f".into(),
            },
        }
    }
    fn workload() -> WorkloadObservation {
        WorkloadObservation {
            workload_instance_id: Uuid::from_u128(6),
            launch_id: Uuid::from_u128(7),
            application_id: Uuid::from_u128(8),
            profile_revision: "1".into(),
            policy_id: Uuid::from_u128(9),
            policy_revision: "1".into(),
            owner: WorkloadActor::Unknown,
            initiator: WorkloadActor::Unknown,
            execution_credential_ref: None,
            placement: placement(),
            lifecycle_revision: "r".into(),
            lifecycle: WorkloadLifecycle::Running,
            completion: None,
        }
    }
    #[test]
    fn placement_identity_and_provider_incarnation_are_required() {
        let mut p = placement();
        assert!(p.valid_shape());
        p.layers[1].provider_epoch = None;
        assert!(!p.valid_shape());
        let mut p = placement();
        p.layers[1].layer_id = p.layers[0].layer_id;
        assert!(!p.valid_shape());
    }
    #[test]
    fn pid_reuse_exec_migration_and_credential_change_stale_fences() {
        let p = process();
        assert_eq!(
            p.compare_fence(&p),
            ProcessFenceComparison::EligibleForAuthoritativeRecheck
        );
        let mut variants = vec![p.clone(); 5];
        variants[0].start = ProcessStartIdentity::Native {
            pid_alias: 42,
            start_identity: "reused".into(),
            handle_revision: "new".into(),
        };
        variants[1].revisions.image = "exec".into();
        variants[2].revisions.credentials = "new".into();
        variants[3].revisions.placement = "migrated".into();
        variants[4].domain.core_epoch = "restarted".into();
        for v in variants {
            assert_eq!(
                p.compare_fence(&v),
                ProcessFenceComparison::StaleOrDifferent
            );
        }
    }
    #[test]
    fn weak_process_identity_never_becomes_a_fence() {
        let mut p = process();
        p.start = ProcessStartIdentity::Unverified {
            pid_alias: Some(42),
        };
        assert_eq!(p.compare_fence(&p), ProcessFenceComparison::WeakIdentity);
    }
    #[test]
    fn restart_without_mechanical_continuity_preserves_history_and_drops_fences() {
        let w = workload();
        let n = w
            .recover_without_continuity("new-core", "new-revision")
            .unwrap();
        assert_eq!(w.lifecycle, WorkloadLifecycle::Running);
        assert_eq!(n.lifecycle, WorkloadLifecycle::LostOrUnknown);
        assert!(n
            .placement
            .layers
            .iter()
            .all(|l| l.fence_revision.is_none()));
        assert!(n.valid_shape());
        assert!(w.recover_without_continuity("c", "new-revision").is_none());
    }
    #[test]
    fn terminal_workload_is_not_resurrected_and_completion_is_explicit() {
        let mut w = workload();
        w.lifecycle = WorkloadLifecycle::Completed;
        assert!(!w.valid_shape());
        w.completion = Some(WorkloadCompletion::Succeeded);
        assert!(w.valid_shape());
        assert!(w
            .recover_without_continuity("new-core", "new-revision")
            .is_none());
    }
    #[test]
    fn distinct_service_target_shapes_cannot_be_confused() {
        let t = ServiceTarget::Definition {
            definition_id: Uuid::from_u128(9),
            definition_revision: "1".into(),
        };
        let mut v = serde_json::to_value(&t).unwrap();
        v["activation_id"] = "00000000-0000-0000-0000-000000000001".into();
        assert!(serde_json::from_value::<ServiceTarget>(v).is_err());
    }
}
