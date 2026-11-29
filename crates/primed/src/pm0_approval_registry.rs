//! Candidate Core-owned in-memory approval redemption registry. No authority
//! is issued from renderer input. Real trusted issuer and complete admission
//! verification are separate mandatory dependencies.
use prime_contracts::{
    ApprovalPurpose, ApprovalReceipt, ControlBundleState, ControlSessionBinding,
    ControlSessionState, LoginState,
};
use std::collections::BTreeMap;
use std::time::Duration;
use uuid::Uuid;

const MAX_RECORDS: usize = 1024;
const MAX_PER_CLIENT: usize = 8;
const MAX_LEASE_NS: u64 = 30_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalError {
    Invalid,
    Capacity,
    Duplicate,
    Denied,
    Expired,
    Terminal,
    ClockUnavailable,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Issued,
    Redeemed,
    Invalidated,
    Expired,
}
struct Entry {
    receipt: ApprovalReceipt,
    grant_id: Uuid,
    expiry: u64,
    state: State,
}

/// Non-serialized redemption result. The Core owns it, never the renderer.
/// It is evidence that a particular approval was consumed, not authority to
/// execute an effect or skip the complete admission obligation set.
#[derive(Debug)]
pub struct RedeemedApproval {
    grant_id: Uuid,
    challenge_id: Uuid,
    purpose: ApprovalPurpose,
}
impl RedeemedApproval {
    pub fn evidence(&self) -> (Uuid, Uuid, &ApprovalPurpose) {
        (self.grant_id, self.challenge_id, &self.purpose)
    }
}

pub struct ApprovalRegistry {
    entries: BTreeMap<Uuid, Entry>,
    last_tick: Option<u64>,
    invalidated: bool,
}

fn now_boottime() -> Result<u64, ApprovalError> {
    // SAFETY: Linux CLOCK_BOOTTIME includes suspend. A writable timespec is
    // valid for this kernel call; no wall-clock or caller-provided time.
    let mut t: libc::timespec = unsafe { std::mem::zeroed() };
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t) } != 0 {
        return Err(ApprovalError::ClockUnavailable);
    }
    let sec = u64::try_from(t.tv_sec).map_err(|_| ApprovalError::ClockUnavailable)?;
    let ns = u64::try_from(t.tv_nsec).map_err(|_| ApprovalError::ClockUnavailable)?;
    if ns >= 1_000_000_000 {
        return Err(ApprovalError::ClockUnavailable);
    }
    sec.checked_mul(1_000_000_000)
        .and_then(|s| s.checked_add(ns))
        .ok_or(ApprovalError::ClockUnavailable)
}
impl ApprovalRegistry {
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            last_tick: None,
            invalidated: false,
        }
    }
    fn tick(&mut self) -> Result<u64, ApprovalError> {
        match now_boottime() {
            Ok(t) if !self.invalidated && self.last_tick.is_none_or(|n| t >= n) => {
                self.last_tick = Some(t);
                Ok(t)
            }
            _ => {
                self.invalidate_all();
                Err(ApprovalError::ClockUnavailable)
            }
        }
    }
    pub fn invalidate_all(&mut self) {
        self.invalidated = true;
        for e in self.entries.values_mut() {
            if e.state == State::Issued {
                e.state = State::Invalidated;
            }
        }
    }

    /// Called only by a trusted Core Auth adapter after independently
    /// verifying issuer, trusted presentation/input, principal and purpose.
    /// A receipt's shape is not verification. No wire route invokes this.
    pub fn record_verified_issuer_approval(
        &mut self,
        receipt: ApprovalReceipt,
        lease: Duration,
    ) -> Result<Uuid, ApprovalError> {
        let now = self.tick()?;
        let lease = u64::try_from(lease.as_nanos()).map_err(|_| ApprovalError::Invalid)?;
        if !receipt.valid_shape() || lease == 0 || lease > MAX_LEASE_NS {
            return Err(ApprovalError::Invalid);
        }
        if self.entries.values().any(|e| {
            e.receipt.challenge_id == receipt.challenge_id
                || e.receipt.purpose.candidate_id == receipt.purpose.candidate_id
        }) {
            return Err(ApprovalError::Duplicate);
        }
        if self.entries.len() >= MAX_RECORDS {
            return Err(ApprovalError::Capacity);
        }
        for e in self.entries.values_mut() {
            if e.state == State::Issued && now >= e.expiry {
                e.state = State::Expired;
            }
        }
        if self
            .entries
            .values()
            .filter(|e| {
                e.state == State::Issued
                    && e.receipt.purpose.session.client_instance_id
                        == receipt.purpose.session.client_instance_id
            })
            .count()
            >= MAX_PER_CLIENT
        {
            return Err(ApprovalError::Capacity);
        }
        let expiry = now.checked_add(lease).ok_or(ApprovalError::Invalid)?;
        let grant_id = Uuid::now_v7();
        if self.entries.contains_key(&grant_id) {
            return Err(ApprovalError::Duplicate);
        }
        self.entries.insert(
            grant_id,
            Entry {
                receipt,
                grant_id,
                expiry,
                state: State::Issued,
            },
        );
        Ok(grant_id)
    }

    /// Caller identity must come from the mechanically bound Core transport.
    /// 'current' is the source-owned coherent purpose at redemption time;
    /// requested purpose is separately checked. ID possession is not a grant.
    /// Mismatched foreign client cannot consume a valid grant. Changed world
    /// invalidates an otherwise matching client's grant; no resurrection.
    pub fn redeem(
        &mut self,
        id: Uuid,
        caller: &ControlSessionBinding,
        requested: &ApprovalPurpose,
        current: &ApprovalPurpose,
        login: LoginState,
        session: ControlSessionState,
        bundle: ControlBundleState,
    ) -> Result<RedeemedApproval, ApprovalError> {
        let now = self.tick()?;
        let e = self.entries.get_mut(&id).ok_or(ApprovalError::Denied)?;
        if &e.receipt.purpose.session != caller {
            return Err(ApprovalError::Denied);
        }
        if e.state != State::Issued {
            return Err(ApprovalError::Terminal);
        }
        if now >= e.expiry {
            e.state = State::Expired;
            return Err(ApprovalError::Expired);
        }
        if &e.receipt.purpose != current
            || !current.valid_shape()
            || login != LoginState::ActiveUnlocked
            || session != ControlSessionState::Active
            || bundle != ControlBundleState::Active
        {
            e.state = State::Invalidated;
            return Err(ApprovalError::Denied);
        }
        if requested != current {
            return Err(ApprovalError::Denied);
        }
        // Consume exactly once before admission. If admission subsequently
        // fails, evidence must say redeemed-not-admitted; no automatic retry.
        e.state = State::Redeemed;
        Ok(RedeemedApproval {
            grant_id: e.grant_id,
            challenge_id: e.receipt.challenge_id,
            purpose: e.receipt.purpose.clone(),
        })
    }

    /// Core must call this on authoritative lock/logout/issuer/session change
    /// even while no requests arrive. A later unlock never revives entries.
    pub fn invalidate_session(&mut self, binding: &ControlSessionBinding) {
        for e in self.entries.values_mut() {
            if e.state == State::Issued
                && e.receipt.purpose.session.login_session_id == binding.login_session_id
                && e.receipt.purpose.session.host_id == binding.host_id
            {
                e.state = State::Invalidated;
            }
        }
    }
}
impl Default for ApprovalRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prime_contracts::*;
    fn receipt() -> ApprovalReceipt {
        let id = Uuid::now_v7;
        ApprovalReceipt {
            challenge_id: id(),
            purpose: ApprovalPurpose {
                candidate_id: id(),
                session: ControlSessionBinding {
                    host_id: id(),
                    lineage_id: id(),
                    generation_id: "g".into(),
                    boot_epoch: "b".into(),
                    core_epoch: "c".into(),
                    security_epoch: "s".into(),
                    auth_epoch: "a".into(),
                    principal_id: id(),
                    login_session_id: id(),
                    client_instance_id: id(),
                    workload_instance_id: id(),
                    control_session_id: id(),
                    control_incarnation: id(),
                    transport_incarnation: id(),
                    clock_domain: id(),
                },
                permission: PermissionFamily::ProcessControl,
                descriptor_id: "fixture.process.terminate".into(),
                descriptor_version: "1".into(),
                bundle_generation: "cab".into(),
                target_digest: "a".repeat(64),
                request_digest: "b".repeat(64),
                preflight_digest: "c".repeat(64),
                consent_semantic_digest: "d".repeat(64),
                policy_revision: "policy".into(),
                security_state_version: "security".into(),
                required_assurance: AssuranceKind::TrustedLocalUserPresence,
                interaction_provider_id: id(),
                issuer_id: id(),
                issuer_epoch: "issuer".into(),
            },
            assurance: AssuranceKind::TrustedLocalUserPresence,
            trusted_render_receipt_ref: "fixture-render".into(),
            trusted_input_receipt_ref: "fixture-input".into(),
            issuer_authentication_ref: "fixture-issuer".into(),
        }
    }
    fn redeem(
        r: &mut ApprovalRegistry,
        id: Uuid,
        caller: &ControlSessionBinding,
        p: &ApprovalPurpose,
        current: &ApprovalPurpose,
    ) -> Result<RedeemedApproval, ApprovalError> {
        r.redeem(
            id,
            caller,
            p,
            current,
            LoginState::ActiveUnlocked,
            ControlSessionState::Active,
            ControlBundleState::Active,
        )
    }
    #[test]
    fn exact_one_use_foreign_client_and_target_substitution() {
        let mut r = ApprovalRegistry::new();
        let receipt = receipt();
        let p = receipt.purpose.clone();
        let id = r
            .record_verified_issuer_approval(receipt.clone(), Duration::from_secs(10))
            .unwrap();
        let mut other = p.session.clone();
        other.client_instance_id = Uuid::now_v7();
        assert!(matches!(
            redeem(&mut r, id, &other, &p, &p),
            Err(ApprovalError::Denied)
        ));
        let mut wrong = p.clone();
        wrong.target_digest = "e".repeat(64);
        assert!(matches!(
            redeem(&mut r, id, &p.session, &wrong, &p),
            Err(ApprovalError::Denied)
        ));
        assert_eq!(
            redeem(&mut r, id, &p.session, &p, &p).unwrap().evidence().0,
            id
        );
        assert!(matches!(
            redeem(&mut r, id, &p.session, &p, &p),
            Err(ApprovalError::Terminal)
        ));
        assert_eq!(
            r.record_verified_issuer_approval(receipt, Duration::from_secs(10)),
            Err(ApprovalError::Duplicate)
        );
    }
    #[test]
    fn consent_change_and_lock_are_terminal() {
        let mut r = ApprovalRegistry::new();
        let v = receipt();
        let p = v.purpose.clone();
        let id = r
            .record_verified_issuer_approval(v, Duration::from_secs(10))
            .unwrap();
        let mut current = p.clone();
        current.consent_semantic_digest = "e".repeat(64);
        assert!(matches!(
            redeem(&mut r, id, &p.session, &p, &current),
            Err(ApprovalError::Denied)
        ));
        assert!(matches!(
            redeem(&mut r, id, &p.session, &p, &p),
            Err(ApprovalError::Terminal)
        ));
        let v = receipt();
        let p = v.purpose.clone();
        let id = r
            .record_verified_issuer_approval(v, Duration::from_secs(10))
            .unwrap();
        r.invalidate_session(&p.session);
        assert!(matches!(
            redeem(&mut r, id, &p.session, &p, &p),
            Err(ApprovalError::Terminal)
        ));
    }
    #[test]
    fn unrelated_assurance_is_not_a_scalar_upgrade() {
        let mut r = ApprovalRegistry::new();
        let mut v = receipt();
        v.assurance = AssuranceKind::RecoveryAuthority;
        assert_eq!(
            r.record_verified_issuer_approval(v, Duration::from_secs(10)),
            Err(ApprovalError::Invalid)
        );
    }
    #[test]
    fn per_client_capacity_and_expiry_fail_closed() {
        let mut r = ApprovalRegistry::new();
        let base = receipt();
        for _ in 0..MAX_PER_CLIENT {
            let mut v = base.clone();
            v.challenge_id = Uuid::now_v7();
            v.purpose.candidate_id = Uuid::now_v7();
            r.record_verified_issuer_approval(v, Duration::from_secs(10))
                .unwrap();
        }
        assert_eq!(
            r.record_verified_issuer_approval(base, Duration::from_secs(10)),
            Err(ApprovalError::Capacity)
        );
        let v = receipt();
        let p = v.purpose.clone();
        let id = r
            .record_verified_issuer_approval(v, Duration::from_secs(10))
            .unwrap();
        // Deterministically arrange an already-expired record, not a sleep.
        r.entries.get_mut(&id).unwrap().expiry = 0;
        assert!(matches!(
            redeem(&mut r, id, &p.session, &p, &p),
            Err(ApprovalError::Expired)
        ));
        assert!(matches!(
            redeem(&mut r, id, &p.session, &p, &p),
            Err(ApprovalError::Terminal)
        ));
    }
}
