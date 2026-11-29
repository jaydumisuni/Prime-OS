//! Candidate Linux sender binding, not a production endpoint or authorization.
//! The trusted launcher must own the unreaped child, verified artifact,
//! workload membership, isolation and principal/session mapping. This module
//! pins process lifetime and checks kernel credentials on each message.
use prime_contracts::{
    select_disclosure, AssuranceKind, ClassificationFloor, ClosureGrade, ControlBundleState,
    ControlSessionBinding, ControlSessionState, DisclosureAudit, DisclosureDescriptor,
    DisclosureKey, DisclosureKind, DisclosurePresentation, ExistencePolicy, HostProjection,
    LoginState, ObservationCost, PermissionFamily, CAPABILITY_INTERFACE,
    CAPABILITY_INTERFACE_VERSION,
};
use serde::Deserialize;
use std::io;
use std::mem::{size_of, zeroed};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixDatagram;
use std::process::Child;
use std::time::Duration;
use uuid::Uuid;

const MAX_REQUEST: usize = 4096;
// Linux UAPI bits/socket.h SCM_PIDFD and linux/magic.h PID_FS_MAGIC.
// Require pidfs identity; never compare anonymous-inode pidfds.
const SCM_PIDFD: libc::c_int = 0x04;
const PID_FS_MAGIC: libc::c_long = 0x50494446;
const MAX_LEASE_NS: u64 = 30_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerError {
    KernelUnavailable,
    InvalidAdmission,
    Inactive,
    WrongSender,
    InvalidFrame,
    DisclosureUnavailable,
    Io,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadOperation {
    InventorySummary,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadRequest {
    operation: ReadOperation,
}

pub struct KernelRequest {
    sender: libc::ucred,
    sender_pidfd: OwnedFd,
    channel: Uuid,
    operation: ReadOperation,
}

pub struct CredentialReceiver {
    socket: UnixDatagram,
    incarnation: Uuid,
    claimed: bool,
}

impl CredentialReceiver {
    /// Configure before any sender can submit a packet. The caller owns the
    /// private socket namespace and must restrict sender/cardinality rates.
    pub fn new(socket: UnixDatagram) -> Result<Self, PeerError> {
        let enabled: libc::c_int = 1;
        // SAFETY: live socket and initialized int with exact option size.
        for option in [libc::SO_PASSCRED, libc::SO_PASSPIDFD] {
            let result = unsafe {
                libc::setsockopt(
                    socket.as_raw_fd(),
                    libc::SOL_SOCKET,
                    option,
                    (&enabled as *const libc::c_int).cast(),
                    size_of::<libc::c_int>() as libc::socklen_t,
                )
            };
            if result != 0 {
                return Err(PeerError::KernelUnavailable);
            }
        }
        Ok(Self {
            socket,
            incarnation: Uuid::now_v7(),
            claimed: false,
        })
    }

    pub fn incarnation(&self) -> Uuid {
        self.incarnation
    }

    pub fn set_read_timeout(&self, timeout: Duration) -> io::Result<()> {
        self.socket.set_read_timeout(Some(timeout))
    }

    pub fn receive(&self) -> Result<KernelRequest, PeerError> {
        let mut bytes = [0u8; MAX_REQUEST];
        // usize backing gives cmsghdr alignment. Kernel-supplied ancillary
        // records are bounded by msg_controllen; close every received right.
        let mut control = [0usize; 64];
        let mut iov = libc::iovec {
            iov_base: bytes.as_mut_ptr().cast(),
            iov_len: bytes.len(),
        };
        // SAFETY: zero is a valid initial msghdr; pointers below remain live
        // and writable for recvmsg, with lengths matching the allocations.
        let mut msg: libc::msghdr = unsafe { zeroed() };
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = size_of::<[usize; 64]>();
        let n = unsafe { libc::recvmsg(self.socket.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC) };
        if n < 0 {
            return Err(PeerError::Io);
        }
        let mut sender = None;
        let mut sender_pidfd = None;
        let mut invalid = msg.msg_flags & (libc::MSG_TRUNC | libc::MSG_CTRUNC) != 0
            || n == 0
            || n as usize > bytes.len();
        // SAFETY: kernel created these headers in our aligned control buffer.
        // CMSG_NXTHDR checks traversal bounds; payload lengths are checked.
        unsafe {
            let mut c = libc::CMSG_FIRSTHDR(&msg);
            while !c.is_null() {
                let h = &*c;
                let minimum = libc::CMSG_LEN(0) as usize;
                let offset = (c as usize).saturating_sub(control.as_ptr() as usize);
                if h.cmsg_len < minimum
                    || offset > msg.msg_controllen
                    || h.cmsg_len > msg.msg_controllen - offset
                {
                    invalid = true;
                    break;
                }
                let len = h.cmsg_len - minimum;
                if h.cmsg_level == libc::SOL_SOCKET
                    && h.cmsg_type == libc::SCM_CREDENTIALS
                    && len == size_of::<libc::ucred>()
                    && sender.is_none()
                {
                    sender = Some(std::ptr::read_unaligned(
                        libc::CMSG_DATA(c).cast::<libc::ucred>(),
                    ));
                } else if h.cmsg_level == libc::SOL_SOCKET
                    && h.cmsg_type == SCM_PIDFD
                    && len == size_of::<libc::c_int>()
                {
                    let fd = std::ptr::read_unaligned(libc::CMSG_DATA(c).cast::<libc::c_int>());
                    if fd < 0 {
                        invalid = true;
                    } else {
                        let received = OwnedFd::from_raw_fd(fd);
                        if sender_pidfd.is_some() {
                            invalid = true;
                        } else {
                            sender_pidfd = Some(received);
                        }
                    }
                } else {
                    invalid = true;
                    if h.cmsg_level == libc::SOL_SOCKET && h.cmsg_type == libc::SCM_RIGHTS {
                        for i in 0..len / size_of::<libc::c_int>() {
                            let fd = std::ptr::read_unaligned(
                                libc::CMSG_DATA(c).cast::<libc::c_int>().add(i),
                            );
                            if fd >= 0 {
                                libc::close(fd);
                            }
                        }
                    }
                }
                c = libc::CMSG_NXTHDR(&msg, c);
            }
        }
        if invalid {
            return Err(PeerError::InvalidFrame);
        }
        let sender = sender.ok_or(PeerError::InvalidFrame)?;
        let sender_pidfd = sender_pidfd.ok_or(PeerError::InvalidFrame)?;
        let request: ReadRequest =
            serde_json::from_slice(&bytes[..n as usize]).map_err(|_| PeerError::InvalidFrame)?;
        Ok(KernelRequest {
            sender,
            sender_pidfd,
            channel: self.incarnation,
            operation: request.operation,
        })
    }
}

fn boottime_ns() -> Result<u64, PeerError> {
    // SAFETY: valid writable timespec; Linux CLOCK_BOOTTIME includes suspend.
    let mut t: libc::timespec = unsafe { zeroed() };
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t) } != 0 {
        return Err(PeerError::KernelUnavailable);
    }
    let sec = u64::try_from(t.tv_sec).map_err(|_| PeerError::KernelUnavailable)?;
    let ns = u64::try_from(t.tv_nsec).map_err(|_| PeerError::KernelUnavailable)?;
    if ns >= 1_000_000_000 {
        return Err(PeerError::KernelUnavailable);
    }
    sec.checked_mul(1_000_000_000)
        .and_then(|s| s.checked_add(ns))
        .ok_or(PeerError::KernelUnavailable)
}

// pidfs assigns a unique inode to a pinned process identity. The two
// descriptors remain open through comparison; no numeric PID reuse alias.
fn pidfs_identity(fd: &OwnedFd) -> Result<(libc::dev_t, libc::ino_t), PeerError> {
    // SAFETY: live owned descriptor and initialized writable stat structs.
    let mut fs: libc::statfs = unsafe { zeroed() };
    let mut st: libc::stat = unsafe { zeroed() };
    if unsafe { libc::fstatfs(fd.as_raw_fd(), &mut fs) } != 0
        || fs.f_type != PID_FS_MAGIC
        || unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0
    {
        return Err(PeerError::KernelUnavailable);
    }
    Ok((st.st_dev, st.st_ino))
}

pub struct AdmittedPeer {
    binding: ControlSessionBinding,
    pid: libc::pid_t,
    uid: libc::uid_t,
    gid: libc::gid_t,
    pidfd: OwnedFd,
    last_tick: u64,
    expiry: u64,
    terminal: bool,
}

impl AdmittedPeer {
    /// Only a trusted launcher may call this with its own unreaped child.
    /// No external reaper or auto-reap policy may race pidfd_open. The caller
    /// must independently establish identity/artifact/sandbox and credentials;
    /// this primitive does not infer any of those from a PID or UID.
    pub fn pin_launcher_child(
        child: &mut Child,
        receiver: &mut CredentialReceiver,
        binding: ControlSessionBinding,
        uid: libc::uid_t,
        gid: libc::gid_t,
        lease: Duration,
    ) -> Result<Self, PeerError> {
        let lease = u64::try_from(lease.as_nanos()).map_err(|_| PeerError::InvalidAdmission)?;
        if receiver.claimed
            || binding.transport_incarnation != receiver.incarnation
            || uid == 0
            || gid == 0
            || !binding.valid_shape()
            || lease == 0
            || lease > MAX_LEASE_NS
            || child.try_wait().map_err(|_| PeerError::Io)?.is_some()
        {
            return Err(PeerError::InvalidAdmission);
        }
        let pid = libc::pid_t::try_from(child.id()).map_err(|_| PeerError::InvalidAdmission)?;
        // SAFETY: pid belongs to the launcher's unreaped child. Kernel returns
        // a new owned descriptor or a negative error. No fallback to PID-only.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0u32) };
        if fd < 0 {
            return Err(PeerError::KernelUnavailable);
        }
        let pidfd = unsafe { OwnedFd::from_raw_fd(fd as libc::c_int) };
        pidfs_identity(&pidfd)?;
        let now = boottime_ns()?;
        let expiry = now.checked_add(lease).ok_or(PeerError::InvalidAdmission)?;
        let peer = Self {
            binding,
            pid,
            uid,
            gid,
            pidfd,
            last_tick: now,
            expiry,
            terminal: false,
        };
        if !peer.alive()? {
            return Err(PeerError::Inactive);
        }
        receiver.claimed = true;
        Ok(peer)
    }

    fn alive(&self) -> Result<bool, PeerError> {
        let mut fd = libc::pollfd {
            fd: self.pidfd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one initialized pollfd, timeout zero.
        match unsafe { libc::poll(&mut fd, 1, 0) } {
            0 => Ok(true),
            1 => Ok(false), // exit, HUP, error or invalid descriptor: fail closed
            _ => Err(PeerError::KernelUnavailable),
        }
    }

    pub fn invalidate(&mut self) {
        self.terminal = true;
    }

    /// Eligibility for further Core checks only. Never a grant or final
    /// release decision. A request cannot supply its own current binding.
    pub fn check(
        &mut self,
        request: KernelRequest,
        current: &ControlSessionBinding,
        login: LoginState,
        session: ControlSessionState,
        cab: ControlBundleState,
    ) -> Result<ReadOperation, PeerError> {
        if self.terminal {
            return Err(PeerError::Inactive);
        }
        let now = match boottime_ns() {
            Ok(t) => t,
            Err(e) => {
                self.invalidate();
                return Err(e);
            }
        };
        let alive = match self.alive() {
            Ok(v) => v,
            Err(e) => {
                self.invalidate();
                return Err(e);
            }
        };
        if now < self.last_tick
            || now >= self.expiry
            || !alive
            || current != &self.binding
            || login != LoginState::ActiveUnlocked
            || session != ControlSessionState::Active
            || cab != ControlBundleState::Active
        {
            self.invalidate();
            return Err(PeerError::Inactive);
        }
        self.last_tick = now;
        if request.channel != self.binding.transport_incarnation
            || pidfs_identity(&request.sender_pidfd)? != pidfs_identity(&self.pidfd)?
            || request.sender.pid != self.pid
            || request.sender.uid != self.uid
            || request.sender.gid != self.gid
        {
            return Err(PeerError::WrongSender);
        }
        Ok(request.operation)
    }
}

/// Candidate Core-issued read authority. It is not a wire credential or a
/// renderer-supplied identity. Until real Auth/Profile/CAB admission exists,
/// only a trusted caller can supply this exact current decision snapshot.
/// No sensitive inventory, history, export or effect is covered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryReadDecision {
    pub binding: ControlSessionBinding,
    pub descriptor_version: String,
    pub bundle_generation: String,
    pub policy_revision: String,
    pub classification_revision: String,
    pub decision_id: Uuid,
    pub descriptor_id: Uuid,
    pub descriptor: DisclosureDescriptor,
    pub valid_until_boottime_ns: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScopedInventorySummary {
    pub host_id: Uuid,
    pub host_arch: String,
    pub generation_id: String,
}

/// One narrowly scoped Core read path. The caller must hold Core's current
/// admission/release world stable through this synchronous operation and
/// supply a source-owned HostProjection. No general IPC or mutation primitive.
pub struct InventoryReadGate {
    decision: InventoryReadDecision,
    terminal: bool,
    window_started: u64,
    requests: u32,
}

fn metadata(v: &str) -> bool {
    !v.is_empty() && v.len() <= 1024 && !v.chars().any(char::is_control)
}

fn host_summary_descriptor_matches(
    d: &InventoryReadDecision,
    registry: &[DisclosureDescriptor],
    cab: ControlBundleState,
) -> bool {
    let key = DisclosureKey {
        operation: "READ_HOST".into(),
        object_family: "host".into(),
        field_class: "ordinary_host_summary".into(),
    };
    let Ok(selected) = select_disclosure(
        registry,
        &d.bundle_generation,
        cab,
        &key,
        &d.descriptor_version,
    ) else {
        return false;
    };
    selected == &d.descriptor
        && selected.descriptor_id == d.descriptor_id
        && selected.kind == DisclosureKind::Summary
        && selected.permission == PermissionFamily::OrdinaryInventory
        && selected.assurance == AssuranceKind::AuthenticatedSession
        && selected.classification == ClassificationFloor::Ordinary
        && selected.cost == ObservationCost::Passive
        && selected.required_closure == ClosureGrade::Partial
        && selected.audit == DisclosureAudit::Ordinary
        && selected.existence == ExistencePolicy::RevealWithinAuthorizedScope
        && selected.presentation == DisclosurePresentation::ScopedView
        && selected.allowed_fields == ["generation_id", "host_arch", "host_id"]
        && !selected.externalization_allowed
        && selected.transform_ref.is_none()
        && selected.filter_fields.is_empty()
        && selected.sort_fields.is_empty()
        && selected.search_fields.is_empty()
}

impl InventoryReadGate {
    pub fn from_core_decision(
        d: InventoryReadDecision,
        registry: &[DisclosureDescriptor],
        cab: ControlBundleState,
    ) -> Result<Self, PeerError> {
        let now = boottime_ns()?;
        if !d.binding.valid_shape()
            || d.decision_id.is_nil()
            || d.descriptor_version != "1"
            || !host_summary_descriptor_matches(&d, registry, cab)
            || [
                &d.bundle_generation,
                &d.policy_revision,
                &d.classification_revision,
            ]
            .iter()
            .any(|v| !metadata(v))
            || d.valid_until_boottime_ns <= now
            || d.valid_until_boottime_ns - now > MAX_LEASE_NS
            || d.valid_until_boottime_ns - now
                > u64::from(d.descriptor.limits.max_release_lease_ms) * 1_000_000
        {
            return Err(PeerError::DisclosureUnavailable);
        }
        Ok(Self {
            decision: d,
            terminal: false,
            window_started: now,
            requests: 0,
        })
    }
    /// The input is a consumed kernel-authenticated request. Exact current
    /// Core policy, session, classification and CAB must still match; scope
    /// is fixed, not selected by a client. The result is a field allowlist.
    pub fn release(
        &mut self,
        peer: &mut AdmittedPeer,
        request: KernelRequest,
        current: &InventoryReadDecision,
        registry: &[DisclosureDescriptor],
        login: LoginState,
        session: ControlSessionState,
        cab: ControlBundleState,
        source: &HostProjection,
        source_observed_boottime_ns: u64,
    ) -> Result<ScopedInventorySummary, PeerError> {
        if self.terminal {
            return Err(PeerError::DisclosureUnavailable);
        }
        let now = match boottime_ns() {
            Ok(v) => v,
            Err(e) => {
                self.terminal = true;
                return Err(e);
            }
        };
        if &self.decision != current
            || !host_summary_descriptor_matches(current, registry, cab)
            || now < self.window_started
            || now >= self.decision.valid_until_boottime_ns
            || cab != ControlBundleState::Active
            || login != LoginState::ActiveUnlocked
            || session != ControlSessionState::Active
        {
            self.terminal = true;
            return Err(PeerError::DisclosureUnavailable);
        }
        if peer.check(request, &current.binding, login, session, cab)?
            != ReadOperation::InventorySummary
        {
            return Err(PeerError::DisclosureUnavailable);
        }
        let limits = &self.decision.descriptor.limits;
        if now - self.window_started >= u64::from(limits.rate_window_ms) * 1_000_000 {
            self.window_started = now;
            self.requests = 0;
        }
        if self.requests >= limits.max_requests_per_window {
            return Err(PeerError::DisclosureUnavailable);
        }
        self.requests += 1;
        if now
            .checked_sub(source_observed_boottime_ns)
            .is_none_or(|age| age > u64::from(limits.max_observation_age_ms) * 1_000_000)
            || source.interface != CAPABILITY_INTERFACE
            || source.interface_version != CAPABILITY_INTERFACE_VERSION
            || source.host.host_id != current.binding.host_id
            || source.host.generation_id != current.binding.generation_id
            || !metadata(&source.host.host_arch)
        {
            self.terminal = true;
            return Err(PeerError::DisclosureUnavailable);
        }
        let summary = ScopedInventorySummary {
            host_id: source.host.host_id,
            host_arch: source.host.host_arch.clone(),
            generation_id: source.host.generation_id.clone(),
        };
        if serde_json::to_vec(&summary)
            .map_err(|_| PeerError::DisclosureUnavailable)?
            .len()
            > limits.max_bytes as usize
        {
            return Err(PeerError::DisclosureUnavailable);
        }
        // Final local lease/liveness check. Real Core must additionally keep
        // issuer/policy/registry state coherent until protected bytes leave it.
        let final_tick = boottime_ns()?;
        if final_tick < now
            || final_tick >= self.decision.valid_until_boottime_ns
            || final_tick >= peer.expiry
            || final_tick
                .checked_sub(source_observed_boottime_ns)
                .is_none_or(|age| age > u64::from(limits.max_observation_age_ms) * 1_000_000)
            || !peer.alive()?
        {
            self.terminal = true;
            return Err(PeerError::DisclosureUnavailable);
        }
        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::process::{Command, Stdio};
    use uuid::Uuid;

    const FRAME: &[u8] = br#"{"operation":"inventory_summary"}"#;
    fn binding() -> ControlSessionBinding {
        let id = Uuid::from_u128;
        ControlSessionBinding {
            host_id: id(1),
            lineage_id: id(2),
            generation_id: "fixture".into(),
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
        }
    }

    #[test]
    fn sender_child_helper() {
        let Some(path) = std::env::var_os("PRIME_PM0_PEER_TEST_SOCKET") else {
            return;
        };
        let sender = UnixDatagram::unbound().unwrap();
        for _ in 0..4 {
            sender.send_to(FRAME, &path).unwrap();
        }
        let _ = std::io::stdin().read(&mut [0u8; 1]);
    }

    #[test]
    fn actual_kernel_sender_and_pidfd_reject_same_uid_and_exited_child() {
        // This test deliberately requires unprivileged execution; root is not
        // a meaningful demonstration of the Manager non-root boundary.
        let uid = unsafe { libc::getuid() };
        let gid = unsafe { libc::getgid() };
        assert_ne!(uid, 0);
        assert_ne!(gid, 0);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("peer.sock");
        let mut receiver = CredentialReceiver::new(UnixDatagram::bind(&path).unwrap()).unwrap();
        receiver.set_read_timeout(Duration::from_secs(5)).unwrap();
        // Queue a real packet from the test parent: same UID/GID, wrong PID.
        UnixDatagram::unbound()
            .unwrap()
            .send_to(FRAME, &path)
            .unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "pm0_peer_binding::tests::sender_child_helper",
                "--nocapture",
            ])
            .env("PRIME_PM0_PEER_TEST_SOCKET", &path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut b = binding();
        b.transport_incarnation = receiver.incarnation();
        let mut peer = AdmittedPeer::pin_launcher_child(
            &mut child,
            &mut receiver,
            b.clone(),
            uid,
            gid,
            Duration::from_secs(15),
        )
        .unwrap();
        let check = |peer: &mut AdmittedPeer, r: KernelRequest| {
            peer.check(
                r,
                &b,
                LoginState::ActiveUnlocked,
                ControlSessionState::Active,
                ControlBundleState::Active,
            )
        };
        let attacker = receiver.receive().unwrap();
        assert_eq!(check(&mut peer, attacker), Err(PeerError::WrongSender));
        let legitimate = receiver.receive().unwrap();
        assert_eq!(
            check(&mut peer, legitimate),
            Ok(ReadOperation::InventorySummary)
        );
        use prime_contracts::DisclosureLimits;
        let descriptor = DisclosureDescriptor {
            descriptor_id: Uuid::now_v7(),
            version: "1".into(),
            bundle_generation: "fixture-cab".into(),
            key: DisclosureKey {
                operation: "READ_HOST".into(),
                object_family: "host".into(),
                field_class: "ordinary_host_summary".into(),
            },
            kind: DisclosureKind::Summary,
            allowed_fields: vec!["generation_id".into(), "host_arch".into(), "host_id".into()],
            permission: PermissionFamily::OrdinaryInventory,
            assurance: AssuranceKind::AuthenticatedSession,
            required_closure: ClosureGrade::Partial,
            classification: ClassificationFloor::Ordinary,
            cost: ObservationCost::Passive,
            presentation: DisclosurePresentation::ScopedView,
            audit: DisclosureAudit::Ordinary,
            filter_fields: vec![],
            sort_fields: vec![],
            search_fields: vec![],
            transform_ref: None,
            externalization_allowed: false,
            existence: ExistencePolicy::RevealWithinAuthorizedScope,
            limits: DisclosureLimits {
                max_objects: 1,
                max_bytes: 4096,
                max_requests_per_window: 4,
                rate_window_ms: 1000,
                max_release_lease_ms: 5000,
                max_observation_age_ms: 1000,
            },
        };
        let registry = vec![descriptor.clone()];
        let decision = InventoryReadDecision {
            binding: b.clone(),
            descriptor_version: "1".into(),
            bundle_generation: "fixture-cab".into(),
            policy_revision: "policy".into(),
            classification_revision: "ordinary".into(),
            decision_id: Uuid::now_v7(),
            descriptor_id: descriptor.descriptor_id,
            descriptor,
            valid_until_boottime_ns: boottime_ns().unwrap() + 5_000_000_000,
        };
        assert!(InventoryReadGate::from_core_decision(
            decision.clone(),
            &[],
            ControlBundleState::Active
        )
        .is_err());
        assert!(InventoryReadGate::from_core_decision(
            decision.clone(),
            &[registry[0].clone(), registry[0].clone()],
            ControlBundleState::Active
        )
        .is_err());
        let mut gate = InventoryReadGate::from_core_decision(
            decision.clone(),
            &registry,
            ControlBundleState::Active,
        )
        .unwrap();
        let source = HostProjection {
            interface: CAPABILITY_INTERFACE.into(),
            interface_version: CAPABILITY_INTERFACE_VERSION.into(),
            host: prime_contracts::HostProjectionBody {
                host_id: b.host_id,
                host_arch: "x86_64".into(),
                generation_id: b.generation_id.clone(),
                hardware_graph_revision: 123,
            },
        };
        let r = gate
            .release(
                &mut peer,
                receiver.receive().unwrap(),
                &decision,
                &registry,
                LoginState::ActiveUnlocked,
                ControlSessionState::Active,
                ControlBundleState::Active,
                &source,
                boottime_ns().unwrap(),
            )
            .unwrap();
        let json = serde_json::to_value(r).unwrap();
        assert_eq!(json.as_object().unwrap().len(), 3);
        assert!(json.get("hardware_graph_revision").is_none());
        let mut changed = decision.clone();
        changed.classification_revision = "revoked".into();
        assert_eq!(
            gate.release(
                &mut peer,
                receiver.receive().unwrap(),
                &changed,
                &registry,
                LoginState::ActiveUnlocked,
                ControlSessionState::Active,
                ControlBundleState::Active,
                &source,
                boottime_ns().unwrap(),
            ),
            Err(PeerError::DisclosureUnavailable)
        );
        assert!(gate.terminal);
        let queued = receiver.receive().unwrap();
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        assert_eq!(check(&mut peer, queued), Err(PeerError::Inactive));
        assert!(peer.terminal);
    }

    #[test]
    fn wire_rejects_claimed_identity_and_oversize() {
        let (a, b) = UnixDatagram::pair().unwrap();
        let receiver = CredentialReceiver::new(b).unwrap();
        receiver.set_read_timeout(Duration::from_secs(2)).unwrap();
        for bytes in [
            br#"{"operation":"inventory_summary","client":"Prime Manager"}"#.as_slice(),
            br#"{"operation":"process_control"}"#.as_slice(),
            &vec![b' '; MAX_REQUEST + 1],
        ] {
            a.send(bytes).unwrap();
            assert!(matches!(receiver.receive(), Err(PeerError::InvalidFrame)));
        }
    }
}
