//! Candidate PM0 receive-side projection sequencing. No IPC, authorization,
//! source attestation or producer-side snapshot atomicity is implied.
use crate::ObservationEnvelope;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const PROJECTION_SCHEMA: &str = "prime.projection-frame.v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionBinding {
    pub instance_id: Uuid,
    pub disclosure_context: Uuid,
    pub query_revision: String,
    pub envelope: ObservationEnvelope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum ProjectionOperation {
    Upsert { object_id: String },
    Retract { object_id: String },
    Heartbeat,
    Reset,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionFrame {
    pub schema: String,
    pub binding: ProjectionBinding,
    /// Canonical decimal u64, never a JSON number.
    pub sequence: String,
    pub operation: ProjectionOperation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionOutcome {
    Apply,
    IgnoreOtherInstance,
    ResyncRequired,
    Terminal,
}

fn counter(s: &str) -> Option<u64> {
    if s.is_empty()
        || s.len() > 20
        || !s.bytes().all(|b| b.is_ascii_digit())
        || (s.len() > 1 && s.starts_with('0'))
    {
        return None;
    }
    s.parse().ok()
}
fn id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}

impl ProjectionBinding {
    fn shape(&self) -> bool {
        !self.instance_id.is_nil()
            && !self.disclosure_context.is_nil()
            && id(&self.query_revision)
            && self.envelope.validate_shape().is_ok()
    }
    // Source time, observed revision and sample metadata can evolve within
    // one projection; identity, authorization context and domain cannot.
    fn same_domain(&self, b: &Self) -> bool {
        let a = &self.envelope;
        let e = &b.envelope;
        self.instance_id == b.instance_id
            && self.disclosure_context == b.disclosure_context
            && self.query_revision == b.query_revision
            && a.schema == e.schema
            && a.host_id == e.host_id
            && a.lineage_id == e.lineage_id
            && a.generation_id == e.generation_id
            && a.boot_epoch == e.boot_epoch
            && a.core_epoch == e.core_epoch
            && a.security_epoch == e.security_epoch
            && a.source.source_id == e.source.source_id
            && a.source.source_epoch == e.source.source_epoch
            && a.source.provider_id == e.source.provider_id
            && a.source.provider_epoch == e.source.provider_epoch
            && a.revision_domain == e.revision_domain
            && a.authorized_scope == e.authorized_scope
    }
}

/// One receive-side instance. Trusted transport must establish snapshot and
/// continuation atomically, bind the disclosure context and supply expiry.
/// This state machine cannot prove those upstream properties.
pub struct ProjectionReceiver {
    binding: ProjectionBinding,
    last_sequence: u64,
    expiry_tick: u64,
    last_tick: u64,
    terminal: bool,
}

impl ProjectionReceiver {
    pub fn from_snapshot(
        binding: ProjectionBinding,
        sequence: &str,
        now_tick: u64,
        expiry_tick: u64,
    ) -> Option<Self> {
        let last_sequence = counter(sequence)?;
        if !binding.shape() || now_tick >= expiry_tick || last_sequence == u64::MAX {
            return None;
        }
        Some(Self {
            binding,
            last_sequence,
            expiry_tick,
            last_tick: now_tick,
            terminal: false,
        })
    }

    pub fn invalidate(&mut self) {
        self.terminal = true;
    }

    pub fn accept(&mut self, frame: &ProjectionFrame, now_tick: u64) -> ProjectionOutcome {
        if self.terminal {
            return ProjectionOutcome::Terminal;
        }
        if now_tick < self.last_tick || now_tick >= self.expiry_tick {
            self.invalidate();
            return ProjectionOutcome::ResyncRequired;
        }
        self.last_tick = now_tick;
        if frame.binding.instance_id != self.binding.instance_id {
            return ProjectionOutcome::IgnoreOtherInstance;
        }
        let valid_op = match &frame.operation {
            ProjectionOperation::Upsert { object_id }
            | ProjectionOperation::Retract { object_id } => id(object_id),
            ProjectionOperation::Heartbeat => true,
            ProjectionOperation::Reset => false,
        };
        let sequence = counter(&frame.sequence);
        if frame.schema != PROJECTION_SCHEMA
            || !frame.binding.shape()
            || !self.binding.same_domain(&frame.binding)
            || sequence.is_none()
            || sequence != self.last_sequence.checked_add(1)
            || sequence == Some(u64::MAX)
            || !valid_op
        {
            self.invalidate();
            return ProjectionOutcome::ResyncRequired;
        }
        self.last_sequence = sequence.expect("validated sequence");
        ProjectionOutcome::Apply
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ObservationCompleteness, ObservationFreshness, ObservationProvenance, ObservationSource,
        OBSERVATION_SCHEMA,
    };
    fn binding() -> ProjectionBinding {
        ProjectionBinding {
            instance_id: Uuid::from_u128(3),
            disclosure_context: Uuid::from_u128(4),
            query_revision: "query-1".into(),
            envelope: ObservationEnvelope {
                schema: OBSERVATION_SCHEMA.into(),
                host_id: Uuid::from_u128(1),
                lineage_id: Uuid::from_u128(2),
                generation_id: "generation".into(),
                boot_epoch: "boot".into(),
                core_epoch: "core".into(),
                security_epoch: "security".into(),
                source: ObservationSource {
                    source_id: "core".into(),
                    source_epoch: "source".into(),
                    provider_id: None,
                    provider_epoch: None,
                    source_sequence: None,
                    source_monotonic_ns: None,
                    local_receipt_at: None,
                },
                observed_at: "2026-11-29T00:00:00Z".into(),
                revision_domain: "process".into(),
                revision: "snapshot".into(),
                authorized_scope: "fixture".into(),
                completeness: ObservationCompleteness::Unknown,
                provenance: ObservationProvenance::Unknown,
                freshness: ObservationFreshness::Unknown,
                limitations: vec![],
            },
        }
    }
    fn receiver() -> ProjectionReceiver {
        ProjectionReceiver::from_snapshot(binding(), "9007199254740992", 1, 100).unwrap()
    }
    fn frame() -> ProjectionFrame {
        ProjectionFrame {
            schema: PROJECTION_SCHEMA.into(),
            binding: binding(),
            sequence: "9007199254740993".into(),
            operation: ProjectionOperation::Upsert {
                object_id: "p".into(),
            },
        }
    }
    #[test]
    fn exact_continuation_and_retract() {
        let mut r = receiver();
        let mut f = frame();
        f.binding.envelope.revision = "next".into();
        assert_eq!(r.accept(&f, 2), ProjectionOutcome::Apply);
        f.sequence = "9007199254740994".into();
        f.operation = ProjectionOperation::Retract {
            object_id: "p".into(),
        };
        assert_eq!(r.accept(&f, 3), ProjectionOutcome::Apply);
    }
    #[test]
    fn gap_or_replay_requires_new_snapshot() {
        for seq in [
            "9007199254740992",
            "9007199254740994",
            "01",
            "18446744073709551616",
        ] {
            let mut r = receiver();
            let mut f = frame();
            f.sequence = seq.into();
            assert_eq!(r.accept(&f, 2), ProjectionOutcome::ResyncRequired);
            assert_eq!(r.accept(&frame(), 3), ProjectionOutcome::Terminal);
        }
    }
    #[test]
    fn old_instance_does_not_advance_cursor() {
        let mut r = receiver();
        let mut f = frame();
        f.binding.instance_id = Uuid::from_u128(99);
        assert_eq!(r.accept(&f, 2), ProjectionOutcome::IgnoreOtherInstance);
        assert_eq!(r.accept(&frame(), 3), ProjectionOutcome::Apply);
    }
    #[test]
    fn domain_changes_and_reset_fail_closed() {
        let mut frames = vec![frame(), frame(), frame(), frame(), frame()];
        frames[0].binding.envelope.core_epoch = "new".into();
        frames[1].binding.disclosure_context = Uuid::from_u128(77);
        frames[2].binding.envelope.authorized_scope = "other".into();
        frames[3].operation = ProjectionOperation::Reset;
        frames[4].binding.envelope.host_id = Uuid::from_u128(99);
        for f in frames {
            assert_eq!(receiver().accept(&f, 2), ProjectionOutcome::ResyncRequired);
        }
    }
    #[test]
    fn expiry_rollback_and_invalidation_are_terminal() {
        assert_eq!(
            receiver().accept(&frame(), 100),
            ProjectionOutcome::ResyncRequired
        );
        assert_eq!(
            receiver().accept(&frame(), 0),
            ProjectionOutcome::ResyncRequired
        );
        let mut r = receiver();
        r.invalidate();
        assert_eq!(r.accept(&frame(), 2), ProjectionOutcome::Terminal);
        assert!(
            ProjectionReceiver::from_snapshot(binding(), "18446744073709551615", 1, 100).is_none()
        );
    }
    #[test]
    fn bounded_frame_decoder_rejects_duplicates_nested_unknown_and_bad_encoding() {
        let raw = serde_json::to_vec(&frame()).unwrap();
        assert_eq!(decode_projection_frame(&raw).unwrap(), frame());
        assert_eq!(
            decode_projection_frame(&vec![b' '; MAX_PROJECTION_FRAME_BYTES + 1]),
            Err(FrameDecodeError::Size)
        );
        assert_eq!(
            decode_projection_frame(&[0xff]),
            Err(FrameDecodeError::Malformed)
        );
        let mut v = serde_json::to_value(frame()).unwrap();
        v["binding"]["envelope"]["source"]["unexpected"] = true.into();
        assert_eq!(
            decode_projection_frame(&serde_json::to_vec(&v).unwrap()),
            Err(FrameDecodeError::Malformed)
        );
        let raw = String::from_utf8(raw).unwrap();
        let duplicated = raw.replacen("\"schema\":", "\"schema\":\"other\",\"schema\":", 1);
        assert_eq!(
            decode_projection_frame(duplicated.as_bytes()),
            Err(FrameDecodeError::Malformed)
        );
    }

    #[test]
    fn silent_stream_lease_can_expire_without_frame() {
        let mut r = receiver();
        assert_eq!(r.check_lease(99), ProjectionOutcome::Apply);
        assert_eq!(r.check_lease(100), ProjectionOutcome::ResyncRequired);
        assert_eq!(r.accept(&frame(), 101), ProjectionOutcome::Terminal);
    }

    #[test]
    fn fixture_snapshot_continuation_replay_and_eviction() {
        let mut p = FixtureProjection::new(binding(), 2, 2).unwrap();
        p.emit(ProjectionOperation::Upsert {
            object_id: "b".into(),
        })
        .unwrap();
        let s = p.snapshot().unwrap();
        assert_eq!(s.object_ids, vec!["b"]);
        p.emit(ProjectionOperation::Upsert {
            object_id: "a".into(),
        })
        .unwrap();
        p.emit(ProjectionOperation::Retract {
            object_id: "b".into(),
        })
        .unwrap();
        let mut r =
            ProjectionReceiver::from_snapshot(s.binding.clone(), &s.sequence, 1, 20).unwrap();
        for f in p.replay_after(&s).unwrap() {
            assert_eq!(r.accept(&f, 2), ProjectionOutcome::Apply);
        }
        assert_eq!(p.snapshot().unwrap().object_ids, vec!["a"]);
        p.emit(ProjectionOperation::Heartbeat).unwrap();
        assert_eq!(p.replay_after(&s), Err(FixtureError::ResyncRequired));
    }

    #[test]
    fn fixture_capacity_does_not_advance_sequence_and_reset_is_terminal() {
        let mut p = FixtureProjection::new(binding(), 1, 1).unwrap();
        p.emit(ProjectionOperation::Upsert {
            object_id: "a".into(),
        })
        .unwrap();
        let s = p.snapshot().unwrap();
        assert_eq!(
            p.emit(ProjectionOperation::Upsert {
                object_id: "b".into()
            }),
            Err(FixtureError::Capacity)
        );
        assert_eq!(p.snapshot().unwrap(), s);
        let reset = p.emit(ProjectionOperation::Reset).unwrap();
        let mut r =
            ProjectionReceiver::from_snapshot(s.binding.clone(), &s.sequence, 1, 20).unwrap();
        assert_eq!(r.accept(&reset, 2), ProjectionOutcome::ResyncRequired);
        assert_eq!(p.snapshot(), Err(FixtureError::Terminal));
        assert_eq!(p.replay_after(&s), Err(FixtureError::Terminal));
    }

    #[test]
    fn fixture_pages_stay_on_one_snapshot_and_expire() {
        let mut producer = FixtureProjection::new(binding(), 10, 10).unwrap();
        for object_id in ["b", "a", "c"] {
            producer
                .emit(ProjectionOperation::Upsert {
                    object_id: object_id.into(),
                })
                .unwrap();
        }
        let snapshot = producer.snapshot().unwrap();
        let mut pager = FixturePager::new(Uuid::from_u128(80), snapshot.clone(), 1, 10).unwrap();
        let first = pager.page(None, &snapshot.binding, 1, 2).unwrap();
        assert_eq!(first.object_ids, vec!["a"]);
        producer
            .emit(ProjectionOperation::Retract {
                object_id: "b".into(),
            })
            .unwrap();
        let second = pager
            .page(first.next.as_ref(), &snapshot.binding, 2, 3)
            .unwrap();
        assert_eq!(second.object_ids, vec!["b", "c"]);
        assert!(second.next.is_none());
        assert_eq!(
            pager.page(None, &snapshot.binding, 1, 10),
            Err(FixtureError::ResyncRequired)
        );
        assert_eq!(
            pager.page(None, &snapshot.binding, 1, 11),
            Err(FixtureError::Terminal)
        );
    }

    #[test]
    fn fixture_cursor_cannot_cross_snapshot_or_scope() {
        let mut p = FixtureProjection::new(binding(), 10, 10).unwrap();
        for object_id in ["a", "b"] {
            p.emit(ProjectionOperation::Upsert {
                object_id: object_id.into(),
            })
            .unwrap();
        }
        let s = p.snapshot().unwrap();
        let mut a = FixturePager::new(Uuid::from_u128(80), s.clone(), 1, 20).unwrap();
        let mut b = FixturePager::new(Uuid::from_u128(81), s.clone(), 1, 20).unwrap();
        let page = a.page(None, &s.binding, 1, 2).unwrap();
        assert_eq!(
            b.page(page.next.as_ref(), &s.binding, 1, 3),
            Err(FixtureError::ResyncRequired)
        );
        let mut other = s.binding.clone();
        other.envelope.authorized_scope = "other".into();
        assert_eq!(
            a.page(None, &other, 1, 3),
            Err(FixtureError::ResyncRequired)
        );
        assert_eq!(a.page(None, &s.binding, 1, 4), Err(FixtureError::Terminal));
    }

    #[test]
    fn checked_in_cross_language_fixture_matches_rust() {
        let bytes = include_bytes!("../../../fixtures/pm0/projection-frame-v1.json");
        assert_eq!(decode_projection_frame(bytes).unwrap(), frame());
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(bytes).unwrap(),
            serde_json::to_value(frame()).unwrap()
        );
    }

    #[test]
    fn unknown_operation_and_extra_wire_fields_are_rejected() {
        let mut v = serde_json::to_value(frame()).unwrap();
        v["operation"]["kind"] = "UNKNOWN".into();
        assert!(serde_json::from_value::<ProjectionFrame>(v).is_err());
        let mut v = serde_json::to_value(frame()).unwrap();
        v["unrecognized"] = true.into();
        assert!(serde_json::from_value::<ProjectionFrame>(v).is_err());
    }
}

/// Candidate metadata-frame bound. This is not a negotiated transport.
pub const MAX_PROJECTION_FRAME_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameDecodeError {
    Size,
    Malformed,
    InvalidShape,
}

/// Decode one complete metadata frame, after checking the encoded byte bound.
/// Streaming I/O must separately enforce the bound before allocating a buffer.
pub fn decode_projection_frame(bytes: &[u8]) -> Result<ProjectionFrame, FrameDecodeError> {
    if bytes.is_empty() || bytes.len() > MAX_PROJECTION_FRAME_BYTES {
        return Err(FrameDecodeError::Size);
    }
    let frame: ProjectionFrame =
        serde_json::from_slice(bytes).map_err(|_| FrameDecodeError::Malformed)?;
    if frame.schema != PROJECTION_SCHEMA
        || !frame.binding.shape()
        || counter(&frame.sequence).is_none()
    {
        return Err(FrameDecodeError::InvalidShape);
    }
    if let ProjectionOperation::Upsert { object_id } | ProjectionOperation::Retract { object_id } =
        &frame.operation
    {
        if !id(object_id) {
            return Err(FrameDecodeError::InvalidShape);
        }
    }
    Ok(frame)
}

impl ProjectionReceiver {
    /// Call even during an idle stream. A caller must clear protected views
    /// when this reports terminal/resync, independently of incoming frames.
    pub fn check_lease(&mut self, now_tick: u64) -> ProjectionOutcome {
        if self.terminal {
            return ProjectionOutcome::Terminal;
        }
        if now_tick < self.last_tick || now_tick >= self.expiry_tick {
            self.invalidate();
            return ProjectionOutcome::ResyncRequired;
        }
        self.last_tick = now_tick;
        ProjectionOutcome::Apply
    }
}

/// A deterministic in-memory producer for non-sensitive fixtures. Its mutable
/// borrow serializes snapshot/join and transitions. It is not live Core IPC,
/// durable evidence, or a cross-Provider atomic snapshot.
pub struct FixtureProjection {
    binding: ProjectionBinding,
    sequence: u64,
    objects: std::collections::BTreeSet<String>,
    replay: std::collections::VecDeque<ProjectionFrame>,
    max_objects: usize,
    max_replay: usize,
    terminal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixtureSnapshot {
    pub binding: ProjectionBinding,
    pub sequence: String,
    pub object_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureError {
    InvalidShape,
    Capacity,
    ResyncRequired,
    Terminal,
}

impl FixtureProjection {
    pub fn new(
        binding: ProjectionBinding,
        max_objects: usize,
        max_replay: usize,
    ) -> Result<Self, FixtureError> {
        if !binding.shape()
            || max_objects == 0
            || max_objects > 4096
            || max_replay == 0
            || max_replay > 256
        {
            return Err(FixtureError::InvalidShape);
        }
        Ok(Self {
            binding,
            sequence: 0,
            objects: Default::default(),
            replay: Default::default(),
            max_objects,
            max_replay,
            terminal: false,
        })
    }

    pub fn snapshot(&self) -> Result<FixtureSnapshot, FixtureError> {
        if self.terminal {
            return Err(FixtureError::Terminal);
        }
        Ok(FixtureSnapshot {
            binding: self.binding.clone(),
            sequence: self.sequence.to_string(),
            object_ids: self.objects.iter().cloned().collect(),
        })
    }

    pub fn emit(&mut self, op: ProjectionOperation) -> Result<ProjectionFrame, FixtureError> {
        if self.terminal {
            return Err(FixtureError::Terminal);
        }
        let seq = self
            .sequence
            .checked_add(1)
            .filter(|n| *n < u64::MAX)
            .ok_or(FixtureError::ResyncRequired)?;
        match &op {
            ProjectionOperation::Upsert { object_id } => {
                if !id(object_id) {
                    return Err(FixtureError::InvalidShape);
                }
                if !self.objects.contains(object_id) && self.objects.len() >= self.max_objects {
                    return Err(FixtureError::Capacity);
                }
            }
            ProjectionOperation::Retract { object_id } if !id(object_id) => {
                return Err(FixtureError::InvalidShape)
            }
            _ => {}
        }
        let frame = ProjectionFrame {
            schema: PROJECTION_SCHEMA.into(),
            binding: self.binding.clone(),
            sequence: seq.to_string(),
            operation: op,
        };
        if serde_json::to_vec(&frame)
            .map_err(|_| FixtureError::InvalidShape)?
            .len()
            > MAX_PROJECTION_FRAME_BYTES
        {
            return Err(FixtureError::Capacity);
        }
        match &frame.operation {
            ProjectionOperation::Upsert { object_id } => {
                self.objects.insert(object_id.clone());
            }
            ProjectionOperation::Retract { object_id } => {
                self.objects.remove(object_id);
            }
            ProjectionOperation::Reset => {
                self.terminal = true;
                self.objects.clear();
                self.replay.clear();
            }
            ProjectionOperation::Heartbeat => {}
        }
        self.sequence = seq;
        if !self.terminal {
            if self.replay.len() == self.max_replay {
                self.replay.pop_front();
            }
            self.replay.push_back(frame.clone());
        }
        Ok(frame)
    }

    /// Return only the continuation for this exact projection and cursor.
    /// An evicted cursor never returns a partial sequence as complete.
    pub fn replay_after(
        &self,
        snapshot: &FixtureSnapshot,
    ) -> Result<Vec<ProjectionFrame>, FixtureError> {
        if self.terminal {
            return Err(FixtureError::Terminal);
        }
        if !self.binding.same_domain(&snapshot.binding) {
            return Err(FixtureError::ResyncRequired);
        }
        let cursor = counter(&snapshot.sequence).ok_or(FixtureError::ResyncRequired)?;
        if cursor > self.sequence {
            return Err(FixtureError::ResyncRequired);
        }
        if cursor == self.sequence {
            return Ok(vec![]);
        }
        let next = cursor.checked_add(1).ok_or(FixtureError::ResyncRequired)?;
        let first = self
            .replay
            .front()
            .and_then(|f| counter(&f.sequence))
            .ok_or(FixtureError::ResyncRequired)?;
        if next < first {
            return Err(FixtureError::ResyncRequired);
        }
        Ok(self
            .replay
            .iter()
            .filter(|f| counter(&f.sequence).is_some_and(|n| n > cursor))
            .cloned()
            .collect())
    }
}

/// Snapshot-bound fixture pagination. The cursor is not a wire credential;
/// it remains in the fake broker. No hidden object count is returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixturePageCursor {
    snapshot_id: Uuid,
    next_index: usize,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixturePage {
    pub object_ids: Vec<String>,
    pub next: Option<FixturePageCursor>,
}
pub struct FixturePager {
    snapshot_id: Uuid,
    snapshot: FixtureSnapshot,
    expiry_tick: u64,
    last_tick: u64,
    terminal: bool,
}
impl FixturePager {
    pub fn new(
        snapshot_id: Uuid,
        snapshot: FixtureSnapshot,
        now: u64,
        expiry: u64,
    ) -> Result<Self, FixtureError> {
        if snapshot_id.is_nil()
            || !snapshot.binding.shape()
            || counter(&snapshot.sequence).is_none()
            || now >= expiry
            || snapshot.object_ids.len() > 4096
            || snapshot.object_ids.iter().any(|v| !id(v))
            || snapshot.object_ids.windows(2).any(|w| w[0] >= w[1])
        {
            return Err(FixtureError::InvalidShape);
        }
        Ok(Self {
            snapshot_id,
            snapshot,
            expiry_tick: expiry,
            last_tick: now,
            terminal: false,
        })
    }
    pub fn page(
        &mut self,
        cursor: Option<&FixturePageCursor>,
        current: &ProjectionBinding,
        page_size: usize,
        now: u64,
    ) -> Result<FixturePage, FixtureError> {
        if self.terminal {
            return Err(FixtureError::Terminal);
        }
        if now < self.last_tick
            || now >= self.expiry_tick
            || !current.shape()
            || !self.snapshot.binding.same_domain(current)
        {
            self.terminal = true;
            return Err(FixtureError::ResyncRequired);
        }
        self.last_tick = now;
        if page_size == 0 || page_size > 256 {
            return Err(FixtureError::InvalidShape);
        }
        let index = match cursor {
            Some(c)
                if c.snapshot_id == self.snapshot_id
                    && c.next_index < self.snapshot.object_ids.len() =>
            {
                c.next_index
            }
            Some(_) => return Err(FixtureError::ResyncRequired),
            None => 0,
        };
        let end = (index + page_size).min(self.snapshot.object_ids.len());
        Ok(FixturePage {
            object_ids: self.snapshot.object_ids[index..end].to_vec(),
            next: if end < self.snapshot.object_ids.len() {
                Some(FixturePageCursor {
                    snapshot_id: self.snapshot_id,
                    next_index: end,
                })
            } else {
                None
            },
        })
    }
}
