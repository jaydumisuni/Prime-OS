//! Durable, offline transaction-state journal for Prime component lifecycle work.
//!
//! This records the state machine already enforced by `component_package`.
//! It does not install files, alter the Prime base, or grant package admission.

use crate::component_package::{
    ComponentTransactionKind, ComponentTransactionPlan, ComponentTransactionState,
};
use prime_contracts::valid_component_identifier;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;

const JOURNAL_SCHEMA: &str = "prime.component-transaction-journal.v1";
const MAX_JOURNAL_BYTES: usize = 4 * 1024 * 1024;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentTransactionJournal {
    pub schema: String,
    pub plan: ComponentTransactionPlan,
    pub states: Vec<ComponentTransactionState>,
}

#[derive(Debug, Error)]
pub enum ComponentJournalError {
    #[error("component journal I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("component journal JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("component journal path is not a regular non-symlink file")]
    UnsafePath,
    #[error("component journal schema or history is invalid")]
    InvalidHistory,
    #[error("component transaction state transition is invalid")]
    InvalidTransition,
    #[error("component journal exceeds the 4 MiB evidence bound")]
    TooLarge,
    #[error("component journal already exists")]
    AlreadyExists,
}

impl ComponentTransactionJournal {
    pub fn create(
        path: &Path,
        plan: ComponentTransactionPlan,
    ) -> Result<Self, ComponentJournalError> {
        let parent = path.parent().ok_or(ComponentJournalError::UnsafePath)?;
        if !parent.is_dir() || parent.is_symlink() || path.exists() || path.is_symlink() {
            return if path.exists() || path.is_symlink() {
                Err(ComponentJournalError::AlreadyExists)
            } else {
                Err(ComponentJournalError::UnsafePath)
            };
        }
        validate_plan(&plan)?;
        let journal = Self {
            schema: JOURNAL_SCHEMA.to_owned(),
            plan,
            states: vec![ComponentTransactionState::Planned],
        };
        journal.write_new(path)?;
        Self::readback(path, &journal)
    }

    pub fn read(path: &Path) -> Result<Self, ComponentJournalError> {
        Self::read_with_post_read_hook(path, |_| Ok(()))
    }

    fn read_with_post_read_hook<F>(
        path: &Path,
        after_read: F,
    ) -> Result<Self, ComponentJournalError>
    where
        F: FnOnce(&File) -> io::Result<()>,
    {
        // The hook is a deterministic test seam for filesystem races. The
        // production entry point above supplies a no-op; it cannot change the
        // descriptor or bytes being validated.
        // Open the final path component without following a symlink and without
        // blocking if an attacker swaps a regular journal for a FIFO between
        // path inspection and open. Validate the opened descriptor, not a
        // separate pathname stat, before consuming bounded evidence.
        let mut options = OpenOptions::new();
        options
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK);
        let file = match options.open(path) {
            Ok(file) => file,
            Err(error) if error.raw_os_error() == Some(libc::ELOOP) => {
                return Err(ComponentJournalError::UnsafePath);
            }
            Err(error) => return Err(ComponentJournalError::Io(error)),
        };
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.nlink() != 1 {
            // A second hard-link name would let another writer mutate the
            // journal outside the path whose transaction history is tracked.
            return Err(ComponentJournalError::UnsafePath);
        }
        if metadata.len() > MAX_JOURNAL_BYTES as u64 {
            return Err(ComponentJournalError::TooLarge);
        }
        // Bound the actual read as well as the descriptor-size preflight: the
        // file may grow after fstat, and evidence ingestion must stay bounded.
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        Read::take(&file, (MAX_JOURNAL_BYTES + 1) as u64).read_to_end(&mut bytes)?;
        if bytes.len() > MAX_JOURNAL_BYTES {
            return Err(ComponentJournalError::TooLarge);
        }
        after_read(&file)?;
        // Recheck the same open descriptor after the bounded read. A hard link
        // added after the initial fstat must not be accepted as single-link
        // evidence; pathname replacement cannot redirect this descriptor.
        let post_read_metadata = file.metadata()?;
        if !post_read_metadata.is_file() || post_read_metadata.nlink() != 1 {
            return Err(ComponentJournalError::UnsafePath);
        }
        let journal: Self = serde_json::from_slice(&bytes)?;
        journal.validate()?;
        Ok(journal)
    }

    pub fn advance(
        path: &Path,
        next: ComponentTransactionState,
    ) -> Result<Self, ComponentJournalError> {
        let mut journal = Self::read(path)?;
        let current = journal
            .states
            .last()
            .cloned()
            .ok_or(ComponentJournalError::InvalidHistory)?;
        let accepted = current
            .advance(next)
            .map_err(|_| ComponentJournalError::InvalidTransition)?;
        journal.states.push(accepted);
        journal.replace_atomically(path)?;
        Self::readback(path, &journal)
    }

    // A successful fsync/rename is necessary but the caller also needs an
    // exact persisted-state readback before treating the journal operation as
    // complete. Keep the read bounded and validate the decoded history again.
    fn readback(path: &Path, expected: &Self) -> Result<Self, ComponentJournalError> {
        let persisted = Self::read(path)?;
        if &persisted != expected {
            return Err(ComponentJournalError::InvalidHistory);
        }
        Ok(persisted)
    }

    fn validate(&self) -> Result<(), ComponentJournalError> {
        validate_plan(&self.plan)?;
        if self.schema != JOURNAL_SCHEMA
            || self.states.first() != Some(&ComponentTransactionState::Planned)
        {
            return Err(ComponentJournalError::InvalidHistory);
        }
        for pair in self.states.windows(2) {
            pair[0]
                .clone()
                .advance(pair[1].clone())
                .map_err(|_| ComponentJournalError::InvalidHistory)?;
        }
        Ok(())
    }

    fn write_new(&self, path: &Path) -> Result<(), ComponentJournalError> {
        let bytes = serialize_bounded(self)?;
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        sync_parent(path)?;
        Ok(())
    }

    fn replace_atomically(&self, path: &Path) -> Result<(), ComponentJournalError> {
        let parent = path.parent().ok_or(ComponentJournalError::UnsafePath)?;
        let nonce = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(
            ".component-journal-{}-{nonce}.tmp",
            std::process::id()
        ));
        let bytes = serialize_bounded(self)?;
        let result = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&temp, path)?;
            sync_parent(path)?;
            Ok::<(), io::Error>(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result.map_err(ComponentJournalError::Io)
    }
}

fn serialize_bounded(
    journal: &ComponentTransactionJournal,
) -> Result<Vec<u8>, ComponentJournalError> {
    let bytes = serde_json::to_vec_pretty(journal)?;
    if bytes.len() > MAX_JOURNAL_BYTES {
        return Err(ComponentJournalError::TooLarge);
    }
    Ok(bytes)
}

fn validate_plan(plan: &ComponentTransactionPlan) -> Result<(), ComponentJournalError> {
    let digest_ok = |value: &str| {
        value.strip_prefix("sha256:").is_some_and(|hex| {
            hex.len() == 64
                && hex
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        })
    };
    // Removal plans intentionally use the canonical empty target sentinel:
    // no package revision/digest remains active after removal. All other
    // transaction kinds must identify a concrete positive revision and digest.
    let target_is_valid = match &plan.kind {
        ComponentTransactionKind::Remove { .. } => {
            plan.target_revision == 0 && plan.target_package_digest.is_empty()
        }
        _ => plan.target_revision > 0 && digest_ok(&plan.target_package_digest),
    };
    if !valid_component_identifier(&plan.component_id) || !target_is_valid {
        return Err(ComponentJournalError::InvalidHistory);
    }
    let previous = match &plan.kind {
        ComponentTransactionKind::Install => None,
        ComponentTransactionKind::Update {
            previous_revision,
            previous_package_digest,
        }
        | ComponentTransactionKind::Remove {
            previous_revision,
            previous_package_digest,
        }
        | ComponentTransactionKind::Rollback {
            previous_revision,
            previous_package_digest,
        } => Some((*previous_revision, previous_package_digest.as_str())),
    };
    if previous.is_some_and(|(revision, digest)| revision == 0 || !digest_ok(digest)) {
        return Err(ComponentJournalError::InvalidHistory);
    }
    Ok(())
}

fn sync_parent(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        File::open(parent)?.sync_all()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_package::{
        plan_component_removal, ComponentTransactionKind, ComponentTransactionState as State,
        InstalledComponent,
    };

    fn plan() -> ComponentTransactionPlan {
        ComponentTransactionPlan {
            component_id: "runtime.python".to_owned(),
            target_revision: 2,
            target_package_digest: format!("sha256:{}", "b".repeat(64)),
            kind: ComponentTransactionKind::Install,
        }
    }

    #[test]
    fn journal_persists_success_and_failure_recovery_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transaction.json");
        ComponentTransactionJournal::create(&path, plan()).unwrap();
        ComponentTransactionJournal::advance(&path, State::Applying).unwrap();
        ComponentTransactionJournal::advance(
            &path,
            State::Failed {
                reason: "staging failed".into(),
            },
        )
        .unwrap();
        let failed = ComponentTransactionJournal::read(&path).unwrap();
        assert!(!failed.states.last().unwrap().is_success());
        assert!(failed.states.last().unwrap().requires_recovery());
        assert!(ComponentTransactionJournal::advance(&path, State::RolledBack).is_err());
        ComponentTransactionJournal::advance(
            &path,
            State::RecoveryRequired {
                reason: "restore inventory and retained data".into(),
            },
        )
        .unwrap();
        let recovered = ComponentTransactionJournal::advance(&path, State::RolledBack).unwrap();
        assert!(recovered.states.last().unwrap().is_success());
        assert!(!recovered.states.last().unwrap().requires_recovery());
        assert_eq!(ComponentTransactionJournal::read(&path).unwrap(), recovered);
    }

    #[test]
    fn journal_rejects_oversized_evidence_before_unbounded_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("oversized-transaction.json");
        let file = File::create(&path).unwrap();
        file.set_len((MAX_JOURNAL_BYTES + 1) as u64).unwrap();

        assert!(matches!(
            ComponentTransactionJournal::read(&path),
            Err(ComponentJournalError::TooLarge)
        ));
    }

    #[test]
    fn journal_refuses_overwrite_and_symlink_reads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transaction.json");
        ComponentTransactionJournal::create(&path, plan()).unwrap();
        assert!(matches!(
            ComponentTransactionJournal::create(&path, plan()),
            Err(ComponentJournalError::AlreadyExists)
        ));
        let link = dir.path().join("link.json");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&path, &link).unwrap();
        #[cfg(unix)]
        assert!(matches!(
            ComponentTransactionJournal::read(&link),
            Err(ComponentJournalError::UnsafePath)
        ));
    }
    #[cfg(unix)]
    #[test]
    fn journal_rejects_hard_linked_evidence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transaction.json");
        ComponentTransactionJournal::create(&path, plan()).unwrap();
        let alias = dir.path().join("transaction-alias.json");
        fs::hard_link(&path, &alias).unwrap();

        assert!(matches!(
            ComponentTransactionJournal::read(&path),
            Err(ComponentJournalError::UnsafePath)
        ));
        assert!(matches!(
            ComponentTransactionJournal::read(&alias),
            Err(ComponentJournalError::UnsafePath)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn journal_rejects_hard_link_added_after_read_before_post_read_check() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transaction.json");
        let alias = dir.path().join("late-alias.json");
        ComponentTransactionJournal::create(&path, plan()).unwrap();

        let result = ComponentTransactionJournal::read_with_post_read_hook(&path, |_| {
            fs::hard_link(&path, &alias)
        });

        assert!(matches!(result, Err(ComponentJournalError::UnsafePath)));
        assert_eq!(fs::metadata(&path).unwrap().nlink(), 2);
    }

    #[test]
    fn journal_rejects_fifo_without_blocking() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transaction.pipe");
        let c_path = CString::new(path.as_os_str().as_bytes()).unwrap();
        let created = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
        assert_eq!(created, 0);

        assert!(matches!(
            ComponentTransactionJournal::read(&path),
            Err(ComponentJournalError::UnsafePath)
        ));
    }

    fn removal_plan() -> ComponentTransactionPlan {
        let installed = vec![InstalledComponent {
            component_id: "runtime.python".to_owned(),
            revision: 2,
            package_digest: format!("sha256:{}", "c".repeat(64)),
        }];
        plan_component_removal("runtime.python", &installed).unwrap()
    }

    #[test]
    fn journal_accepts_and_records_a_valid_remove_plan() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("remove-transaction.json");
        let plan = removal_plan();
        assert_eq!(plan.target_revision, 0);
        assert!(plan.target_package_digest.is_empty());

        ComponentTransactionJournal::create(&path, plan).unwrap();
        ComponentTransactionJournal::advance(&path, State::Applying).unwrap();
        let applied = ComponentTransactionJournal::advance(&path, State::Applied).unwrap();

        assert_eq!(applied.states.last(), Some(&State::Applied));
        assert!(ComponentTransactionJournal::read(&path)
            .unwrap()
            .states
            .last()
            .unwrap()
            .is_success());
    }

    #[test]
    fn journal_rejects_noncanonical_remove_target_sentinels() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invalid-remove.json");

        let mut invalid_revision = removal_plan();
        invalid_revision.target_revision = 1;
        assert!(matches!(
            ComponentTransactionJournal::create(&path, invalid_revision),
            Err(ComponentJournalError::InvalidHistory)
        ));

        let mut invalid_digest = removal_plan();
        invalid_digest.target_package_digest = format!("sha256:{}", "d".repeat(64));
        assert!(matches!(
            ComponentTransactionJournal::create(&path, invalid_digest),
            Err(ComponentJournalError::InvalidHistory)
        ));
    }
}
