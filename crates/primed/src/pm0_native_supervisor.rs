//! Candidate Core-owned native launch supervision. No production route is
//! connected. The trusted Core must supply an independently authorized
//! admission and exclusive, private state directory. A systemd-run helper
//! is not the workload, and its status never proves live process membership.
use crate::launcher::{systemd_run_args, PreparedNativeLaunch};
use prime_contracts::{WorkloadActor, WorkloadLifecycle, WorkloadObservation};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use uuid::Uuid;

const LIMIT: usize = 256;
const MAX_RECORD: usize = 128 * 1024;
const SCHEMA: &str = "prime.native-supervision-candidate.v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupervisorAdmission {
    pub workload: WorkloadObservation,
    pub profile_digest: String,
    pub policy_digest: String,
    pub artifact_identity: String,
    pub unit_name: String,
    pub authorization_decision_ref: String,
}
fn bounded(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}
fn digest(s: &str) -> bool {
    s.strip_prefix("sha256:").is_some_and(|v| {
        v.len() == 64
            && v.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}
impl SupervisorAdmission {
    fn valid_shape(&self) -> bool {
        self.workload.valid_shape()
            && self.workload.lifecycle == WorkloadLifecycle::Admitted
            && !matches!(self.workload.owner, WorkloadActor::Unknown)
            && !matches!(self.workload.initiator, WorkloadActor::Unknown)
            && [
                &self.profile_digest,
                &self.policy_digest,
                &self.artifact_identity,
            ]
            .iter()
            .all(|v| digest(v))
            && bounded(&self.authorization_decision_ref)
            && self.unit_name.len() <= 255
            && self.unit_name.starts_with("prime-app-")
            && self.unit_name.ends_with(".service")
            && self
                .unit_name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    }
    fn matches_prepared(&self, p: &PreparedNativeLaunch) -> bool {
        self.valid_shape()
            && self.workload.launch_id == p.launch_id
            && self.workload.application_id == p.profile.application_id
            && self.workload.profile_revision == p.profile.profile_revision.to_string()
            && self.workload.policy_id == p.policy_id
            && self.workload.policy_revision == p.policy_revision.to_string()
            && self.profile_digest == p.profile.profile_digest
            && self.policy_digest == p.policy_digest
            && self.artifact_identity == p.profile.artifact.identity
            && self.unit_name == p.unit_name
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum SupervisorState {
    Admitted,
    HelperPending,
    HelperExited { code: Option<i32> },
    SpawnFailed,
    LostOrUnknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordBody {
    schema: String,
    sequence: u8,
    admission: SupervisorAdmission,
    state: SupervisorState,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    body: RecordBody,
    digest: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupervisionError {
    Invalid,
    Io,
    Corrupt,
    Capacity,
    Duplicate,
    ReconcileFirst,
}

struct Entry {
    admission: SupervisorAdmission,
    state: SupervisorState,
    child: Option<Child>,
}
pub struct NativeSupervisionRegistry {
    root: PathBuf,
    entries: BTreeMap<Uuid, Entry>,
    recovery_only: bool,
    poisoned: bool,
}
fn hash(body: &RecordBody) -> Result<String, SupervisionError> {
    let raw = serde_json::to_vec(body).map_err(|_| SupervisionError::Invalid)?;
    Ok(format!("{:x}", Sha256::digest(raw)))
}
fn sync_dir(p: &Path) -> Result<(), SupervisionError> {
    File::open(p)
        .and_then(|f| f.sync_all())
        .map_err(|_| SupervisionError::Io)
}
fn mkdir(p: &Path) -> Result<(), SupervisionError> {
    fs::DirBuilder::new()
        .mode(0o700)
        .create(p)
        .map_err(|_| SupervisionError::Io)?;
    sync_dir(p.parent().ok_or(SupervisionError::Invalid)?)
}
fn persist(
    dir: &Path,
    a: &SupervisorAdmission,
    seq: u8,
    state: SupervisorState,
) -> Result<(), SupervisionError> {
    let body = RecordBody {
        schema: SCHEMA.into(),
        sequence: seq,
        admission: a.clone(),
        state,
    };
    let digest = hash(&body)?;
    let bytes =
        serde_json::to_vec(&Record { body, digest }).map_err(|_| SupervisionError::Invalid)?;
    if bytes.len() > MAX_RECORD {
        return Err(SupervisionError::Capacity);
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.join(format!("{seq:02}.json")))
        .map_err(|_| SupervisionError::Io)?;
    file.write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| SupervisionError::Io)?;
    sync_dir(dir)
}
fn read_record(p: &Path) -> Result<RecordBody, SupervisionError> {
    let m = fs::symlink_metadata(p).map_err(|_| SupervisionError::Io)?;
    if !m.is_file() || m.file_type().is_symlink() || m.len() > MAX_RECORD as u64 {
        return Err(SupervisionError::Corrupt);
    }
    let mut bytes = vec![];
    File::open(p)
        .map_err(|_| SupervisionError::Io)?
        .take((MAX_RECORD + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| SupervisionError::Io)?;
    if bytes.len() > MAX_RECORD {
        return Err(SupervisionError::Corrupt);
    }
    let r: Record = serde_json::from_slice(&bytes).map_err(|_| SupervisionError::Corrupt)?;
    if r.body.schema != SCHEMA || !r.body.admission.valid_shape() || hash(&r.body)? != r.digest {
        return Err(SupervisionError::Corrupt);
    }
    Ok(r.body)
}

impl NativeSupervisionRegistry {
    /// A fresh, private, exclusively owned directory under Core state.
    /// Recovered directories are reconciliation-only and never re-dispatch.
    pub fn create(root: &Path) -> Result<Self, SupervisionError> {
        mkdir(root)?;
        Ok(Self {
            root: root.into(),
            entries: BTreeMap::new(),
            recovery_only: false,
            poisoned: false,
        })
    }

    /// This is a candidate internal boundary, not the admission authority.
    /// Call only after the actual Core authorization/obligation and
    /// reservation gate has been implemented and passed. The trusted runner
    /// path is Core configuration, never supplied by a renderer.
    pub fn begin_prepared(
        &mut self,
        a: SupervisorAdmission,
        p: &PreparedNativeLaunch,
        systemd_run: &Path,
    ) -> Result<Uuid, SupervisionError> {
        if !a.matches_prepared(p) || !systemd_run.is_absolute() {
            return Err(SupervisionError::Invalid);
        }
        self.begin_with(a, || {
            Command::new(systemd_run)
                .args(systemd_run_args(p))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        })
    }

    // Only the typed production adapter above and nonprivileged tests select
    // the runner. There is no renderer-exposed arbitrary command interface.
    fn begin_with(
        &mut self,
        a: SupervisorAdmission,
        spawn: impl FnOnce() -> std::io::Result<Child>,
    ) -> Result<Uuid, SupervisionError> {
        if self.recovery_only || self.poisoned {
            return Err(SupervisionError::ReconcileFirst);
        }
        if !a.valid_shape() {
            return Err(SupervisionError::Invalid);
        }
        if self.entries.len() >= LIMIT {
            return Err(SupervisionError::Capacity);
        }
        let id = a.workload.launch_id;
        if self.entries.contains_key(&id)
            || self.entries.values().any(|e| {
                e.admission.workload.workload_instance_id == a.workload.workload_instance_id
            })
        {
            return Err(SupervisionError::Duplicate);
        }
        let dir = self.root.join(id.to_string());
        // The parent and minimum admission record reach the durability barrier
        // before invoking the trusted runner, including when spawn fails.
        if let Err(e) = mkdir(&dir).and_then(|_| persist(&dir, &a, 1, SupervisorState::Admitted)) {
            self.poisoned = true;
            return Err(e);
        }
        let (state, child) = match spawn() {
            Ok(child) => (SupervisorState::HelperPending, Some(child)),
            Err(_) => (SupervisorState::SpawnFailed, None),
        };
        self.entries.insert(
            id,
            Entry {
                admission: a.clone(),
                state,
                child,
            },
        );
        if let Err(e) = persist(&dir, &a, 2, state) {
            self.poisoned = true;
            return Err(e);
        }
        Ok(id)
    }

    /// Poll one native launcher helper without waiting for workload completion.
    /// Helper exit is not a claim that all descendant processes are gone.
    pub fn poll(&mut self, id: Uuid) -> Result<SupervisorState, SupervisionError> {
        let e = self.entries.get_mut(&id).ok_or(SupervisionError::Invalid)?;
        if let Some(child) = e.child.as_mut() {
            match child.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => {
                    e.child.take();
                    let state = SupervisorState::HelperExited {
                        code: status.code(),
                    };
                    if self.poisoned
                        || persist(&self.root.join(id.to_string()), &e.admission, 3, state).is_err()
                    {
                        self.poisoned = true;
                        e.state = SupervisorState::LostOrUnknown;
                        return Err(SupervisionError::ReconcileFirst);
                    }
                    e.state = state;
                }
                Err(_) => {
                    self.poisoned = true;
                    return Err(SupervisionError::ReconcileFirst);
                }
            }
        }
        if self.poisoned {
            return Err(SupervisionError::ReconcileFirst);
        }
        Ok(e.state)
    }

    pub fn state(&self, id: Uuid) -> Option<SupervisorState> {
        self.entries.get(&id).map(|e| {
            if self.poisoned {
                SupervisorState::LostOrUnknown
            } else {
                e.state
            }
        })
    }

    /// Resolve only a previously admitted launch and exact independently
    /// obtained invocation. No caller-supplied arbitrary unit selection.
    /// Recovery can inspect, but never re-dispatch or assert continuity.
    #[cfg(target_os = "linux")]
    pub fn observe_activation(
        &self,
        id: Uuid,
        scope: crate::pm0_native_readback::ManagerScope,
        expected_invocation: Uuid,
    ) -> Result<
        crate::pm0_native_readback::NativeActivationReadback,
        crate::pm0_native_readback::ReadbackError,
    > {
        use crate::pm0_native_readback::{NativeActivationReadback, ReadbackError};
        if self.poisoned {
            return Err(ReadbackError::Unavailable);
        }
        let e = self.entries.get(&id).ok_or(ReadbackError::Unavailable)?;
        if e.state == SupervisorState::SpawnFailed {
            return Err(ReadbackError::Unavailable);
        }
        NativeActivationReadback::capture(scope, &e.admission.unit_name, expected_invocation)
    }

    /// Strict bounded replay, with no current live-workload claim. A missing
    /// final record is unresolved; no recovered entry is ever dispatched.
    pub fn recover(root: &Path) -> Result<Self, SupervisionError> {
        let m = fs::symlink_metadata(root).map_err(|_| SupervisionError::Io)?;
        if !m.is_dir() || m.file_type().is_symlink() {
            return Err(SupervisionError::Corrupt);
        }
        let mut registry = Self {
            root: root.into(),
            entries: BTreeMap::new(),
            recovery_only: true,
            poisoned: false,
        };
        for entry in fs::read_dir(root).map_err(|_| SupervisionError::Io)? {
            if registry.entries.len() >= LIMIT {
                return Err(SupervisionError::Capacity);
            }
            let dir = entry.map_err(|_| SupervisionError::Io)?.path();
            let m = fs::symlink_metadata(&dir).map_err(|_| SupervisionError::Io)?;
            if !m.is_dir() || m.file_type().is_symlink() {
                return Err(SupervisionError::Corrupt);
            }
            let id = dir
                .file_name()
                .and_then(|v| v.to_str())
                .and_then(|v| Uuid::parse_str(v).ok().filter(|id| id.to_string() == v))
                .ok_or(SupervisionError::Corrupt)?;
            let mut names = vec![];
            for e in fs::read_dir(&dir).map_err(|_| SupervisionError::Io)? {
                if names.len() == 3 {
                    return Err(SupervisionError::Corrupt);
                }
                names.push(e.map_err(|_| SupervisionError::Io)?.file_name());
            }
            names.sort();
            if names.is_empty()
                || names
                    .iter()
                    .enumerate()
                    .any(|(i, n)| n.to_str() != Some(format!("{:02}.json", i + 1).as_str()))
            {
                return Err(SupervisionError::Corrupt);
            }
            let first = read_record(&dir.join("01.json"))?;
            if first.sequence != 1
                || first.state != SupervisorState::Admitted
                || first.admission.workload.launch_id != id
            {
                return Err(SupervisionError::Corrupt);
            }
            if registry.entries.values().any(|e| {
                e.admission.workload.workload_instance_id
                    == first.admission.workload.workload_instance_id
            }) {
                return Err(SupervisionError::Corrupt);
            }
            let mut last = first.state;
            for i in 2..=names.len() {
                let r = read_record(&dir.join(format!("{i:02}.json")))?;
                if r.sequence != i as u8 || r.admission != first.admission {
                    return Err(SupervisionError::Corrupt);
                }
                match (last, r.state) {
                    (
                        SupervisorState::Admitted,
                        SupervisorState::HelperPending | SupervisorState::SpawnFailed,
                    )
                    | (SupervisorState::HelperPending, SupervisorState::HelperExited { .. }) => {}
                    _ => return Err(SupervisionError::Corrupt),
                }
                last = r.state;
            }
            let state = match last {
                SupervisorState::HelperExited { .. } | SupervisorState::SpawnFailed => last,
                _ => SupervisorState::LostOrUnknown,
            };
            registry.entries.insert(
                id,
                Entry {
                    admission: first.admission,
                    state,
                    child: None,
                },
            );
        }
        Ok(registry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prime_contracts::*;
    use std::time::{Duration, Instant};
    fn admission() -> SupervisorAdmission {
        let id = Uuid::now_v7;
        let host = id();
        let actor = WorkloadActor::Human {
            principal_id: id(),
            client_instance_id: id(),
        };
        SupervisorAdmission {
            workload: WorkloadObservation {
                workload_instance_id: id(),
                launch_id: id(),
                application_id: id(),
                profile_revision: "1".into(),
                policy_id: id(),
                policy_revision: "1".into(),
                owner: actor.clone(),
                initiator: actor,
                execution_credential_ref: None,
                placement: ExecutionPlacement {
                    domain: WorkloadDomain {
                        host_id: host,
                        lineage_id: id(),
                        generation_id: "fixture".into(),
                        boot_epoch: "boot".into(),
                        core_epoch: "core".into(),
                        execution_domain_id: id(),
                    },
                    placement_revision: "initial".into(),
                    layers: vec![ExecutionLayer {
                        layer_id: host,
                        kind: ExecutionLayerKind::Host,
                        provider_id: None,
                        provider_epoch: None,
                        clock_domain: None,
                        observation_scope: None,
                        fence_revision: None,
                    }],
                },
                lifecycle_revision: "admitted".into(),
                lifecycle: WorkloadLifecycle::Admitted,
                completion: None,
            },
            profile_digest: format!("sha256:{}", "a".repeat(64)),
            policy_digest: format!("sha256:{}", "b".repeat(64)),
            artifact_identity: format!("sha256:{}", "c".repeat(64)),
            unit_name: "prime-app-fixture.service".into(),
            authorization_decision_ref: "fixture-only".into(),
        }
    }
    #[test]
    fn helper_fixture() {
        if std::env::var_os("PRIME_PM0_SUPERVISOR_HELPER").is_none() {
            return;
        }
        let _ = std::io::stdin().read(&mut [0u8; 1]);
    }
    #[test]
    fn actual_child_is_async_and_durable_admission_precedes_spawn() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("registry");
        let mut r = NativeSupervisionRegistry::create(&root).unwrap();
        let a = admission();
        let id = a.workload.launch_id;
        let saved = r
            .begin_with(a.clone(), || {
                // Check the exact durable record at the actual spawn boundary.
                assert_eq!(
                    read_record(&root.join(id.to_string()).join("01.json"))
                        .unwrap()
                        .state,
                    SupervisorState::Admitted
                );
                Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "pm0_native_supervisor::tests::helper_fixture"])
                    .env("PRIME_PM0_SUPERVISOR_HELPER", "1")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
            })
            .unwrap();
        assert_eq!(saved, id);
        assert_eq!(r.poll(id), Ok(SupervisorState::HelperPending));
        assert_eq!(
            r.begin_with(a, || panic!("duplicate must not spawn")),
            Err(SupervisionError::Duplicate)
        );
        let recovered = NativeSupervisionRegistry::recover(&root).unwrap();
        assert_eq!(recovered.state(id), Some(SupervisorState::LostOrUnknown));
        // Close the helper's pipe, then nonblocking-poll to capture exit.
        drop(
            r.entries
                .get_mut(&id)
                .unwrap()
                .child
                .as_mut()
                .unwrap()
                .stdin
                .take(),
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match r.poll(id).unwrap() {
                SupervisorState::HelperPending => {
                    assert!(Instant::now() < deadline);
                    std::thread::sleep(Duration::from_millis(5));
                }
                SupervisorState::HelperExited { code } => {
                    assert_eq!(code, Some(0));
                    break;
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        let mut recovered = NativeSupervisionRegistry::recover(&root).unwrap();
        assert_eq!(
            recovered.state(id),
            Some(SupervisorState::HelperExited { code: Some(0) })
        );
        assert_eq!(
            recovered.begin_with(admission(), || panic!("recovery must not spawn")),
            Err(SupervisionError::ReconcileFirst)
        );
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn durable_launch_registry_reads_only_its_own_native_activation() {
        use crate::pm0_native_readback::{ManagerScope, ReadbackError};
        if std::env::var("PRIME_PM0_SYSTEMD_PROOF").as_deref() != Ok("1") {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("registry");
        let mut r = NativeSupervisionRegistry::create(&root).unwrap();
        let mut a = admission();
        let id = a.workload.launch_id;
        a.unit_name = format!("prime-app-pm0-registry-{}.service", id.simple());
        let unit = a.unit_name.clone();
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = Command::new("/usr/bin/systemctl")
                    .args(["--user", "stop", "--", &self.0])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
        let _cleanup = Cleanup(unit.clone());
        r.begin_with(a, || {
            assert_eq!(
                read_record(&root.join(id.to_string()).join("01.json"))
                    .unwrap()
                    .state,
                SupervisorState::Admitted
            );
            Command::new("/usr/bin/systemd-run")
                .args([
                    "--user",
                    "--quiet",
                    "--collect",
                    "--service-type=exec",
                    &format!("--unit={unit}"),
                    "/usr/bin/sleep",
                    "30",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        })
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match r.poll(id).unwrap() {
                SupervisorState::HelperPending => {
                    assert!(Instant::now() < deadline);
                    std::thread::sleep(Duration::from_millis(5));
                }
                SupervisorState::HelperExited { code: Some(0) } => break,
                other => panic!("unexpected {other:?}"),
            }
        }
        // This independent manager read is a test fixture for the invocation
        // receipt. Production needs a qualified systemd launch-job binding.
        let out = Command::new("/usr/bin/systemctl")
            .args([
                "--user",
                "show",
                "-p",
                "InvocationID",
                "--value",
                "--",
                &unit,
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
        let invocation = Uuid::parse_str(std::str::from_utf8(&out.stdout).unwrap().trim()).unwrap();
        assert!(!invocation.is_nil());
        assert!(matches!(
            r.observe_activation(Uuid::now_v7(), ManagerScope::User, invocation),
            Err(ReadbackError::Unavailable)
        ));
        assert!(matches!(
            r.observe_activation(id, ManagerScope::User, Uuid::now_v7()),
            Err(ReadbackError::Changed)
        ));
        let live = r
            .observe_activation(id, ManagerScope::User, invocation)
            .unwrap();
        assert_eq!(live.invocation(), invocation);
        let one = live.sample_resources().unwrap();
        let two = live.sample_resources().unwrap();
        assert!(two.cpu_delta_usec(&one).is_some());
        let mut recovered = NativeSupervisionRegistry::recover(&root).unwrap();
        let new = recovered
            .observe_activation(id, ManagerScope::User, invocation)
            .unwrap()
            .sample_resources()
            .unwrap();
        assert!(new.cpu_delta_usec(&two).is_none());
        assert_eq!(
            recovered.begin_with(admission(), || panic!("recovery cannot dispatch")),
            Err(SupervisionError::ReconcileFirst)
        );
        assert!(Command::new("/usr/bin/systemctl")
            .args(["--user", "stop", "--", &unit])
            .status()
            .unwrap()
            .success());
        assert!(live.sample_resources().is_err());
        assert!(recovered
            .observe_activation(id, ManagerScope::User, invocation)
            .is_err());
    }

    #[test]
    fn spawn_failure_and_corrupt_evidence_are_explicit() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("registry");
        let mut r = NativeSupervisionRegistry::create(&root).unwrap();
        let a = admission();
        let id = a.workload.launch_id;
        r.begin_with(a, || Err(std::io::Error::other("fixture spawn failure")))
            .unwrap();
        assert_eq!(r.state(id), Some(SupervisorState::SpawnFailed));
        fs::write(root.join(id.to_string()).join("02.json"), b"corrupt").unwrap();
        assert!(matches!(
            NativeSupervisionRegistry::recover(&root),
            Err(SupervisionError::Corrupt)
        ));
    }
}
