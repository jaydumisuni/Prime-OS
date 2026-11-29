//! Deterministic, nonprivileged PM0 fake Core/broker conformance fixture.
//! No production IPC, sandbox, credentials, authorizations or effects.
use prime_contracts::*;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
struct SafePresentation {
    available: bool,
    object_ids: Vec<String>,
    // Deliberately no scope tokens, context IDs, grants or native handles.
}
struct FakeCore {
    disclosure: DisclosureBinding,
    login: LoginState,
    session: ControlSessionState,
    bundle: ControlBundleState,
    producer: FixtureProjection,
    attached: bool,
    context_active: bool,
}
struct FakeBroker {
    disclosure: DisclosureFence,
    receiver: ProjectionReceiver,
    cursor: FixtureSnapshot,
    presentation: BTreeSet<String>,
    terminal: bool,
}

fn same_context(d: &DisclosureBinding, p: &ProjectionBinding) -> bool {
    let a = &d.session;
    let b = &p.envelope;
    d.context_id == p.disclosure_context
        && d.projection_id == p.instance_id
        && a.host_id == b.host_id
        && a.lineage_id == b.lineage_id
        && a.generation_id == b.generation_id
        && a.boot_epoch == b.boot_epoch
        && a.core_epoch == b.core_epoch
        && a.security_epoch == b.security_epoch
        && d.source_epoch == b.source.source_epoch
        && d.scope == b.authorized_scope
}

impl FakeBroker {
    fn attach(core: &mut FakeCore, now: u64, expiry: u64) -> Option<Self> {
        if core.attached || !core.context_active {
            return None;
        }
        let cursor = core.producer.snapshot().ok()?;
        if !same_context(&core.disclosure, &cursor.binding) {
            return None;
        }
        let mut disclosure =
            DisclosureFence::from_trusted_snapshot(core.disclosure.clone(), now, expiry).ok()?;
        disclosure
            .check(&core.disclosure, core.login, core.session, core.bundle, now)
            .ok()?;
        let receiver = ProjectionReceiver::from_snapshot(
            cursor.binding.clone(),
            &cursor.sequence,
            now,
            expiry,
        )?;
        core.attached = true;
        Some(Self {
            disclosure,
            receiver,
            presentation: cursor.object_ids.iter().cloned().collect(),
            cursor,
            terminal: false,
        })
    }
    fn invalidate(&mut self) {
        self.terminal = true;
        self.disclosure.invalidate();
        self.receiver.invalidate();
        self.presentation.clear();
        // Drop continuation and presentation data on terminal invalidation.
        self.cursor.object_ids.clear();
    }
    fn view(&self) -> SafePresentation {
        SafePresentation {
            available: !self.terminal,
            object_ids: self.presentation.iter().cloned().collect(),
        }
    }
    fn refresh(&mut self, core: &FakeCore, now: u64) -> SafePresentation {
        if self.terminal {
            return self.view();
        }
        if !core.context_active
            || self
                .disclosure
                .check(&core.disclosure, core.login, core.session, core.bundle, now)
                .is_err()
            || self.receiver.check_lease(now) != ProjectionOutcome::Apply
            || !same_context(&core.disclosure, &self.cursor.binding)
        {
            self.invalidate();
            return self.view();
        }
        let frames = match core.producer.replay_after(&self.cursor) {
            Ok(f) => f,
            Err(_) => {
                self.invalidate();
                return self.view();
            }
        };
        for f in frames {
            if self.receiver.accept(&f, now) != ProjectionOutcome::Apply {
                self.invalidate();
                return self.view();
            }
            match f.operation {
                ProjectionOperation::Upsert { object_id } => {
                    self.presentation.insert(object_id);
                }
                ProjectionOperation::Retract { object_id } => {
                    self.presentation.remove(&object_id);
                }
                ProjectionOperation::Heartbeat => {}
                ProjectionOperation::Reset => {
                    self.invalidate();
                    return self.view();
                }
            }
            self.cursor.sequence = f.sequence;
        }
        self.cursor.object_ids = self.presentation.iter().cloned().collect();
        self.view()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;
    fn core() -> FakeCore {
        let bytes = include_bytes!("../../../fixtures/pm0/projection-frame-v1.json");
        let f = decode_projection_frame(bytes).unwrap();
        let b = &f.binding;
        let e = &b.envelope;
        let id = Uuid::from_u128;
        let disclosure = DisclosureBinding {
            session: ControlSessionBinding {
                host_id: e.host_id,
                lineage_id: e.lineage_id,
                generation_id: e.generation_id.clone(),
                boot_epoch: e.boot_epoch.clone(),
                core_epoch: e.core_epoch.clone(),
                security_epoch: e.security_epoch.clone(),
                auth_epoch: "auth".into(),
                principal_id: id(10),
                login_session_id: id(11),
                client_instance_id: id(12),
                workload_instance_id: id(13),
                control_session_id: id(14),
                control_incarnation: id(15),
                transport_incarnation: id(16),
                clock_domain: id(17),
            },
            context_id: b.disclosure_context,
            bundle_generation: "fixture-cab".into(),
            operation_descriptor: "fixture.inventory".into(),
            descriptor_version: "1".into(),
            obligation_digest: "a".repeat(64),
            policy_revision: "policy".into(),
            classification_revision: "class".into(),
            projection_id: b.instance_id,
            source_epoch: e.source.source_epoch.clone(),
            scope: e.authorized_scope.clone(),
            permission: PermissionFamily::OrdinaryInventory,
        };
        FakeCore {
            disclosure,
            login: LoginState::ActiveUnlocked,
            session: ControlSessionState::Active,
            bundle: ControlBundleState::Active,
            producer: FixtureProjection::new(f.binding, 4, 2).unwrap(),
            attached: false,
            context_active: true,
        }
    }
    fn upsert(c: &mut FakeCore, id: &str) {
        c.producer
            .emit(ProjectionOperation::Upsert {
                object_id: id.into(),
            })
            .unwrap();
    }
    #[test]
    fn integrated_snapshot_and_replay_only_expose_presentation() {
        let mut c = core();
        upsert(&mut c, "a");
        let mut b = FakeBroker::attach(&mut c, 1, 20).unwrap();
        assert_eq!(b.view().object_ids, vec!["a"]);
        upsert(&mut c, "b");
        c.producer
            .emit(ProjectionOperation::Retract {
                object_id: "a".into(),
            })
            .unwrap();
        assert_eq!(
            b.refresh(&c, 2),
            SafePresentation {
                available: true,
                object_ids: vec!["b".into()]
            }
        );
    }
    #[test]
    fn lock_revocation_and_reconnect_purge_and_never_resurrect() {
        let mut c = core();
        upsert(&mut c, "a");
        let mut b = FakeBroker::attach(&mut c, 1, 20).unwrap();
        c.login = LoginState::Locked;
        c.context_active = false;
        assert_eq!(
            b.refresh(&c, 2),
            SafePresentation {
                available: false,
                object_ids: vec![]
            }
        );
        c.login = LoginState::ActiveUnlocked;
        assert!(!b.refresh(&c, 3).available);
        assert!(FakeBroker::attach(&mut c, 3, 20).is_none());
        // A new isolated fixture stands for separately admitted context, not unlock.
        let mut c = core();
        let mut b = FakeBroker::attach(&mut c, 3, 20).unwrap();
        c.disclosure.session.transport_incarnation = Uuid::from_u128(99);
        assert!(!b.refresh(&c, 4).available);
    }
    #[test]
    fn replay_gap_expiry_and_mixed_host_purge() {
        let mut c = core();
        upsert(&mut c, "a");
        let mut b = FakeBroker::attach(&mut c, 1, 20).unwrap();
        for _ in 0..3 {
            c.producer.emit(ProjectionOperation::Heartbeat).unwrap();
        }
        assert_eq!(
            b.refresh(&c, 2),
            SafePresentation {
                available: false,
                object_ids: vec![]
            }
        );
        assert!(FakeBroker::attach(&mut c, 2, 20).is_none());
        let mut c = core();
        let mut b = FakeBroker::attach(&mut c, 2, 3).unwrap();
        assert!(!b.refresh(&c, 3).available);
        let mut c = core();
        c.disclosure.session.host_id = Uuid::from_u128(99);
        assert!(FakeBroker::attach(&mut c, 4, 20).is_none());
    }
    #[test]
    fn bounded_wire_mutation_corpus_never_panics_or_accepts_invalid_shape() {
        let raw = include_bytes!("../../../fixtures/pm0/projection-frame-v1.json");
        for n in (0..raw.len()).step_by(7) {
            let mut b = raw.to_vec();
            b[n] = 0xff;
            assert!(decode_projection_frame(&b).is_err());
            let mut b = raw.to_vec();
            b.truncate(n);
            if let Ok(f) = decode_projection_frame(&b) {
                assert_eq!(f, decode_projection_frame(raw).unwrap());
            }
        }
    }
}
