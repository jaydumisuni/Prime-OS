//! PM0 candidate: exact control-session/disclosure fence metadata.
//! Identifiers are not credentials. The caller must mechanically authenticate
//! the peer and obtain all current state from trusted Prime authorities.
//! This module provides necessary conditions, never final authorization.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlSessionBinding {
    pub host_id: Uuid,
    pub lineage_id: Uuid,
    pub generation_id: String,
    pub boot_epoch: String,
    pub core_epoch: String,
    pub security_epoch: String,
    pub auth_epoch: String,
    pub principal_id: Uuid,
    pub login_session_id: Uuid,
    pub client_instance_id: Uuid,
    pub workload_instance_id: Uuid,
    pub control_session_id: Uuid,
    pub control_incarnation: Uuid,
    pub transport_incarnation: Uuid,
    pub clock_domain: Uuid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LoginState {
    Establishing,
    ActiveUnlocked,
    Locked,
    Terminated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ControlSessionState {
    Establishing,
    Active,
    Closing,
    Ended,
    LostOrUnknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ControlBundleState {
    Candidate,
    TestEligible,
    Active,
    Superseded,
    Retired,
    EmergencyRevoked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PermissionFamily {
    OrdinaryInventory,
    SensitiveInventory,
    ProcessControl,
    WorkloadControl,
    ServiceControl,
    ResourceControl,
    Diagnostics,
    Export,
    ProtectedRead,
    RecoveryTransition,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisclosureBinding {
    pub session: ControlSessionBinding,
    pub context_id: Uuid,
    pub bundle_generation: String,
    pub operation_descriptor: String,
    pub descriptor_version: String,
    pub obligation_digest: String,
    pub policy_revision: String,
    pub classification_revision: String,
    pub projection_id: Uuid,
    pub source_epoch: String,
    pub scope: String,
    pub permission: PermissionFamily,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FenceRejection {
    InvalidMetadata,
    Expired,
    ClockDiscontinuity,
    StateChanged,
    InactiveSession,
    InactiveBundle,
    Terminal,
}

// A successful fence comparison is NOT an authorization decision. Admission
// also requires descriptor resolution, complete obligation evaluation,
// independently qualified evidence, audit reservation and release/commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FenceCheck {
    EligibleForFurtherChecks,
}

fn bounded(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}
fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl ControlSessionBinding {
    pub fn valid_shape(&self) -> bool {
        [
            self.host_id,
            self.lineage_id,
            self.principal_id,
            self.login_session_id,
            self.client_instance_id,
            self.workload_instance_id,
            self.control_session_id,
            self.control_incarnation,
            self.transport_incarnation,
            self.clock_domain,
        ]
        .iter()
        .all(|v| !v.is_nil())
            && [
                &self.generation_id,
                &self.boot_epoch,
                &self.core_epoch,
                &self.security_epoch,
                &self.auth_epoch,
            ]
            .iter()
            .all(|s| bounded(s))
    }
}

impl DisclosureBinding {
    pub fn valid_shape(&self) -> bool {
        self.session.valid_shape()
            && !self.context_id.is_nil()
            && !self.projection_id.is_nil()
            && digest(&self.obligation_digest)
            && [
                &self.bundle_generation,
                &self.operation_descriptor,
                &self.descriptor_version,
                &self.policy_revision,
                &self.classification_revision,
                &self.source_epoch,
                &self.scope,
            ]
            .iter()
            .all(|s| bounded(s))
    }
}

/// Candidate, in-memory, one-way disclosure lease. No secrets, grant tokens,
/// credentials or OS handles are represented. Never serialize this guard as a
/// reusable authorization token. Tick units/domain must be issuer-owned.
pub struct DisclosureFence {
    binding: DisclosureBinding,
    last_tick: u64,
    expiry_tick: u64,
    terminal: bool,
}

impl DisclosureFence {
    pub fn from_trusted_snapshot(
        binding: DisclosureBinding,
        now_tick: u64,
        expiry_tick: u64,
    ) -> Result<Self, FenceRejection> {
        if !binding.valid_shape() {
            return Err(FenceRejection::InvalidMetadata);
        }
        if now_tick >= expiry_tick {
            return Err(FenceRejection::Expired);
        }
        Ok(Self {
            binding,
            last_tick: now_tick,
            expiry_tick,
            terminal: false,
        })
    }

    pub fn invalidate(&mut self) {
        self.terminal = true;
    }

    /// Current metadata, session and CAB state must come from Prime authority,
    /// not the client or wire. Recheck at every protected release boundary.
    pub fn check(
        &mut self,
        current: &DisclosureBinding,
        login: LoginState,
        session: ControlSessionState,
        bundle: ControlBundleState,
        now_tick: u64,
    ) -> Result<FenceCheck, FenceRejection> {
        if self.terminal {
            return Err(FenceRejection::Terminal);
        }
        let failure = if now_tick < self.last_tick {
            Some(FenceRejection::ClockDiscontinuity)
        } else if now_tick >= self.expiry_tick {
            Some(FenceRejection::Expired)
        } else if !current.valid_shape() {
            Some(FenceRejection::InvalidMetadata)
        } else if &self.binding != current {
            Some(FenceRejection::StateChanged)
        } else if login != LoginState::ActiveUnlocked || session != ControlSessionState::Active {
            Some(FenceRejection::InactiveSession)
        } else if bundle != ControlBundleState::Active {
            Some(FenceRejection::InactiveBundle)
        } else {
            None
        };
        if let Some(reason) = failure {
            self.invalidate();
            return Err(reason);
        }
        self.last_tick = now_tick;
        Ok(FenceCheck::EligibleForFurtherChecks)
    }
}

/// Deterministic descriptor resolution. Composition is not implemented:
/// zero or multiple exact matches cannot produce eligibility.
pub fn resolve_unique_descriptor<'a, T>(
    candidates: impl IntoIterator<Item = &'a T>,
    matches: impl Fn(&T) -> bool,
) -> Result<&'a T, DescriptorResolutionError>
where
    T: 'a,
{
    let mut found = candidates.into_iter().filter(|c| matches(c));
    let selected = found.next().ok_or(DescriptorResolutionError::Unsupported)?;
    if found.next().is_some() {
        return Err(DescriptorResolutionError::Ambiguous);
    }
    Ok(selected)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DescriptorResolutionError {
    Unsupported,
    Ambiguous,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> DisclosureBinding {
        let id = Uuid::from_u128;
        DisclosureBinding {
            session: ControlSessionBinding {
                host_id: id(1),
                lineage_id: id(2),
                generation_id: "generation".into(),
                boot_epoch: "boot".into(),
                core_epoch: "core".into(),
                security_epoch: "security".into(),
                auth_epoch: "auth".into(),
                principal_id: id(3),
                login_session_id: id(4),
                client_instance_id: id(5),
                workload_instance_id: id(6),
                control_session_id: id(7),
                control_incarnation: id(8),
                transport_incarnation: id(9),
                clock_domain: id(10),
            },
            context_id: id(11),
            bundle_generation: "cab".into(),
            operation_descriptor: "fixture.read".into(),
            descriptor_version: "1".into(),
            obligation_digest: "a".repeat(64),
            policy_revision: "policy".into(),
            classification_revision: "class".into(),
            projection_id: id(12),
            source_epoch: "source".into(),
            scope: "scope".into(),
            permission: PermissionFamily::ProtectedRead,
        }
    }

    fn check(
        f: &mut DisclosureFence,
        d: &DisclosureBinding,
        now: u64,
    ) -> Result<FenceCheck, FenceRejection> {
        f.check(
            d,
            LoginState::ActiveUnlocked,
            ControlSessionState::Active,
            ControlBundleState::Active,
            now,
        )
    }

    #[test]
    fn current_exact_context_is_only_eligible_for_further_checks() {
        let d = fixture();
        let mut f = DisclosureFence::from_trusted_snapshot(d.clone(), 10, 20).unwrap();
        assert_eq!(
            check(&mut f, &d, 11),
            Ok(FenceCheck::EligibleForFurtherChecks)
        );
    }

    #[test]
    fn context_changes_invalidate_without_resurrection() {
        let d = fixture();
        let mut variants = vec![d.clone(); 8];
        variants[0].session.client_instance_id = Uuid::from_u128(90);
        variants[1].session.transport_incarnation = Uuid::from_u128(90);
        variants[2].session.auth_epoch = "new".into();
        variants[3].bundle_generation = "new".into();
        variants[4].classification_revision = "new".into();
        variants[5].obligation_digest = "b".repeat(64);
        variants[6].scope = "other".into();
        variants[7].session.workload_instance_id = Uuid::from_u128(90);
        for v in variants {
            let mut f = DisclosureFence::from_trusted_snapshot(d.clone(), 10, 20).unwrap();
            assert_eq!(check(&mut f, &v, 11), Err(FenceRejection::StateChanged));
            assert_eq!(check(&mut f, &d, 12), Err(FenceRejection::Terminal));
        }
    }

    #[test]
    fn lock_loss_and_revoked_bundle_are_terminal() {
        let d = fixture();
        let mut f = DisclosureFence::from_trusted_snapshot(d.clone(), 10, 20).unwrap();
        assert_eq!(
            f.check(
                &d,
                LoginState::Locked,
                ControlSessionState::Active,
                ControlBundleState::Active,
                11
            ),
            Err(FenceRejection::InactiveSession)
        );
        assert_eq!(check(&mut f, &d, 12), Err(FenceRejection::Terminal));
        let mut f = DisclosureFence::from_trusted_snapshot(d.clone(), 10, 20).unwrap();
        assert_eq!(
            f.check(
                &d,
                LoginState::ActiveUnlocked,
                ControlSessionState::LostOrUnknown,
                ControlBundleState::Active,
                11
            ),
            Err(FenceRejection::InactiveSession)
        );
        let mut f = DisclosureFence::from_trusted_snapshot(d.clone(), 10, 20).unwrap();
        assert_eq!(
            f.check(
                &d,
                LoginState::ActiveUnlocked,
                ControlSessionState::Active,
                ControlBundleState::EmergencyRevoked,
                11
            ),
            Err(FenceRejection::InactiveBundle)
        );
    }

    #[test]
    fn monotonic_expiry_and_clock_rewind_fail_closed() {
        let d = fixture();
        for (tick, reason) in [
            (20, FenceRejection::Expired),
            (9, FenceRejection::ClockDiscontinuity),
        ] {
            let mut f = DisclosureFence::from_trusted_snapshot(d.clone(), 10, 20).unwrap();
            assert_eq!(check(&mut f, &d, tick), Err(reason));
            assert_eq!(check(&mut f, &d, 11), Err(FenceRejection::Terminal));
        }
    }

    #[test]
    fn descriptor_resolution_never_picks_first_of_multiple() {
        assert_eq!(resolve_unique_descriptor(&[1, 2], |v| *v == 1), Ok(&1));
        assert_eq!(
            resolve_unique_descriptor(&[1, 2], |v| *v == 3),
            Err(DescriptorResolutionError::Unsupported)
        );
        assert_eq!(
            resolve_unique_descriptor(&[1, 1], |v| *v == 1),
            Err(DescriptorResolutionError::Ambiguous)
        );
    }
}
