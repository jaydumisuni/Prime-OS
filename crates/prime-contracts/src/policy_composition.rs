//! PM0 conservative policy algebra. Composition gives an intended
//! restriction, never evidence of backend enforcement or permission to
//! broaden an existing policy. Core must establish the complete applicable
//! constraint universe and verify each authority before invoking it.
use crate::{ConstraintOrigin, EnforcementStrength};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

fn token(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}
fn decimal(s: &str) -> Option<u64> {
    if s.is_empty()
        || s.len() > 20
        || !s.bytes().all(|b| b.is_ascii_digit())
        || (s.len() > 1 && s.starts_with('0'))
    {
        return None;
    }
    s.parse().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConstraintFamily {
    MemoryBytes,
    SwapBytes,
    TaskCount,
    RuntimeNanoseconds,
    StorageBytes,
    IoReadBytesPerSecond,
    IoWriteBytesPerSecond,
    CpuQuota,
    CpuAffinity,
    CpuWeight,
    IoWeight,
    SchedulerPriority,
    /// No generic ordering: use separately qualified domain algebra.
    Gpu,
    Network,
    Device,
    Filesystem,
    Secret,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConstraintScope {
    pub host_id: Uuid,
    pub subject_id: Uuid,
    pub execution_layer_id: Uuid,
    pub placement_revision: String,
    pub topology_revision: Option<String>,
}
impl ConstraintScope {
    fn valid(&self) -> bool {
        !self.host_id.is_nil()
            && !self.subject_id.is_nil()
            && !self.execution_layer_id.is_nil()
            && token(&self.placement_revision)
            && self.topology_revision.as_ref().is_none_or(|s| token(s))
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CpuRange {
    pub first: u32,
    pub last: u32,
}
fn valid_ranges(r: &[CpuRange]) -> bool {
    !r.is_empty()
        && r.len() <= 4096
        && r.iter().all(|x| x.first <= x.last)
        && r.windows(2)
            .all(|w| w[0].last.checked_add(1).is_some_and(|n| n < w[1].first))
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum ConstraintValue {
    Ceiling {
        decimal: String,
    },
    NoCeiling,
    /// Reduced canonical positive rational CPU quota, in logical CPUs.
    CpuRatio {
        numerator: String,
        denominator: String,
    },
    CpuSet {
        ranges: Vec<CpuRange>,
    },
    /// Canonical bounded backend-independent intent; equality only.
    ExactIntent {
        value: String,
    },
    Unknown,
}
fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}
impl ConstraintValue {
    fn valid_for(&self, f: ConstraintFamily) -> bool {
        use ConstraintFamily::*;
        use ConstraintValue::*;
        match (f, self) {
            (_, Unknown) => true,
            (
                MemoryBytes
                | SwapBytes
                | TaskCount
                | RuntimeNanoseconds
                | StorageBytes
                | IoReadBytesPerSecond
                | IoWriteBytesPerSecond,
                Ceiling { decimal: s },
            ) => decimal(s).is_some(),
            (
                MemoryBytes
                | SwapBytes
                | TaskCount
                | RuntimeNanoseconds
                | StorageBytes
                | IoReadBytesPerSecond
                | IoWriteBytesPerSecond
                | CpuQuota,
                NoCeiling,
            ) => true,
            (
                CpuQuota,
                CpuRatio {
                    numerator,
                    denominator,
                },
            ) => {
                matches!((decimal(numerator),decimal(denominator)),(Some(n),Some(d)) if n>0&&d>0&&gcd(n,d)==1)
            }
            (CpuAffinity, CpuSet { ranges }) => valid_ranges(ranges),
            (CpuWeight | IoWeight, ExactIntent { value }) => {
                decimal(value).is_some_and(|n| (1..=10000).contains(&n))
            }
            (SchedulerPriority, ExactIntent { value }) => {
                matches!(value.as_str(), "LOW" | "NORMAL" | "HIGH")
            }
            _ => false,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConstraintInput {
    pub constraint_id: Uuid,
    pub authority_id: Uuid,
    pub authority_incarnation: String,
    pub revision: String,
    pub scope: ConstraintScope,
    pub family: ConstraintFamily,
    pub origin: ConstraintOrigin,
    pub value: ConstraintValue,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompositionError {
    Invalid,
    Incomplete,
    Unsupported,
    Unknown,
    Conflict,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedConstraintIntent {
    pub scope: ConstraintScope,
    pub family: ConstraintFamily,
    pub value: ConstraintValue,
    /// Every applicable source is retained; no presentation deduplication
    /// may erase independent obligations.
    pub contributing_constraints: Vec<Uuid>,
}
fn intersect_ranges(a: &[CpuRange], b: &[CpuRange]) -> Vec<CpuRange> {
    let mut i = 0;
    let mut j = 0;
    let mut out = vec![];
    while i < a.len() && j < b.len() {
        let first = a[i].first.max(b[j].first);
        let last = a[i].last.min(b[j].last);
        if first <= last {
            out.push(CpuRange { first, last });
        }
        if a[i].last < b[j].last {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}
fn meet(a: ConstraintValue, b: &ConstraintValue) -> Result<ConstraintValue, CompositionError> {
    use CompositionError::*;
    use ConstraintValue::*;
    match (&a, b) {
        (ConstraintValue::Unknown, _) | (_, ConstraintValue::Unknown) => {
            Err(CompositionError::Unknown)
        }
        (NoCeiling, _) => Ok(b.clone()),
        (_, NoCeiling) => Ok(a),
        (Ceiling { decimal: x }, Ceiling { decimal: y }) => {
            if decimal(x).ok_or(Invalid)? <= decimal(y).ok_or(Invalid)? {
                Ok(a)
            } else {
                Ok(b.clone())
            }
        }
        (
            CpuRatio {
                numerator: n,
                denominator: d,
            },
            CpuRatio {
                numerator: m,
                denominator: e,
            },
        ) => {
            let left =
                u128::from(decimal(n).ok_or(Invalid)?) * u128::from(decimal(e).ok_or(Invalid)?);
            let right =
                u128::from(decimal(m).ok_or(Invalid)?) * u128::from(decimal(d).ok_or(Invalid)?);
            if left <= right {
                Ok(a)
            } else {
                Ok(b.clone())
            }
        }
        (CpuSet { ranges: a }, CpuSet { ranges: b }) => {
            let ranges = intersect_ranges(a, b);
            if ranges.is_empty() {
                Err(Conflict)
            } else if !valid_ranges(&ranges) {
                Err(Invalid)
            } else {
                Ok(CpuSet { ranges })
            }
        }
        (ExactIntent { value: x }, ExactIntent { value: y }) if x == y => Ok(a),
        (ExactIntent { .. }, ExactIntent { .. }) => Err(Conflict),
        _ => Err(Invalid),
    }
}
/// Applicable inputs must be supplied in exact constraint-ID order from the
/// independently closed policy universe. No empty set means "unlimited".
pub fn compose_constraint_intent(
    scope: &ConstraintScope,
    family: ConstraintFamily,
    inputs: &[ConstraintInput],
) -> Result<ComposedConstraintIntent, CompositionError> {
    use CompositionError::*;
    use ConstraintFamily::*;
    if !scope.valid() || inputs.len() > 256 {
        return Err(Invalid);
    }
    if inputs.is_empty() {
        return Err(Incomplete);
    }
    if matches!(family, Gpu | Network | Device | Filesystem | Secret) {
        return Err(Unsupported);
    }
    if family == CpuAffinity && scope.topology_revision.is_none() {
        return Err(Incomplete);
    }
    let mut ids = BTreeSet::new();
    for i in inputs {
        if i.constraint_id.is_nil()
            || i.authority_id.is_nil()
            || !token(&i.authority_incarnation)
            || !token(&i.revision)
            || &i.scope != scope
            || i.family != family
            || !ids.insert(i.constraint_id)
            || matches!(
                i.origin,
                ConstraintOrigin::BackendReadback
                    | ConstraintOrigin::Drift
                    | ConstraintOrigin::Unsupported
            )
            || !i.value.valid_for(family)
        {
            return Err(Invalid);
        }
    }
    if inputs
        .windows(2)
        .any(|w| w[0].constraint_id >= w[1].constraint_id)
    {
        return Err(Invalid);
    }
    if inputs.iter().any(|i| i.value == ConstraintValue::Unknown) {
        return Err(Unknown);
    }
    let mut result = inputs[0].value.clone();
    for i in &inputs[1..] {
        result = meet(result, &i.value)?;
    }
    Ok(ComposedConstraintIntent {
        scope: scope.clone(),
        family,
        value: result,
        contributing_constraints: ids.into_iter().collect(),
    })
}

/// A backend readback is separate from the intended meet. This comparison
/// only classifies whether the observed restriction is at least as strong;
/// actual source identity/strength/readback qualification remains mandatory.
pub fn readback_not_weaker(
    intent: &ComposedConstraintIntent,
    scope: &ConstraintScope,
    family: ConstraintFamily,
    observed: &ConstraintValue,
    strength: EnforcementStrength,
) -> bool {
    &intent.scope == scope
        && intent.family == family
        && observed.valid_for(family)
        && matches!(
            strength,
            EnforcementStrength::Hard | EnforcementStrength::ProviderEnforced
        )
        && meet(intent.value.clone(), observed).is_ok_and(|v| &v == observed)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuspensionCause {
    pub cause_id: Uuid,
    pub authority_id: Uuid,
    pub authority_incarnation: String,
    pub revision: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuspensionIntent {
    pub scope: ConstraintScope,
    pub revision: String,
    pub causes: Vec<SuspensionCause>,
}
impl SuspensionIntent {
    pub fn valid_shape(&self) -> bool {
        self.scope.valid()
            && token(&self.revision)
            && self.causes.len() <= 256
            && self.causes.iter().all(|c| {
                !c.cause_id.is_nil()
                    && !c.authority_id.is_nil()
                    && token(&c.authority_incarnation)
                    && token(&c.revision)
            })
            && self
                .causes
                .windows(2)
                .all(|w| w[0].cause_id < w[1].cause_id)
    }
    pub fn requests_suspended(&self) -> bool {
        !self.causes.is_empty()
    }
    /// Remove only the exact cause controlled by the independently authorized
    /// authority. Compare-and-swap on the full current intent and cause;
    /// a remaining cause continues requesting suspension.
    pub fn remove_cause(
        &self,
        expected_revision: &str,
        cause: &SuspensionCause,
        authorized_authority: Uuid,
        authorized_incarnation: &str,
        new_revision: &str,
    ) -> Result<Self, CompositionError> {
        use CompositionError::*;
        if !self.valid_shape()
            || self.revision != expected_revision
            || !token(new_revision)
            || new_revision == self.revision
        {
            return Err(Invalid);
        }
        if cause.authority_id != authorized_authority
            || cause.authority_incarnation != authorized_incarnation
        {
            return Err(Conflict);
        }
        let pos = self
            .causes
            .binary_search_by_key(&cause.cause_id, |c| c.cause_id)
            .map_err(|_| Conflict)?;
        if &self.causes[pos] != cause {
            return Err(Conflict);
        }
        let mut next = self.clone();
        next.causes.remove(pos);
        next.revision = new_revision.into();
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }
    fn scope() -> ConstraintScope {
        ConstraintScope {
            host_id: id(1),
            subject_id: id(2),
            execution_layer_id: id(3),
            placement_revision: "p".into(),
            topology_revision: Some("t".into()),
        }
    }
    fn input(n: u128, family: ConstraintFamily, value: ConstraintValue) -> ConstraintInput {
        ConstraintInput {
            constraint_id: id(n),
            authority_id: id(n + 10),
            authority_incarnation: "a".into(),
            revision: "r".into(),
            scope: scope(),
            family,
            origin: ConstraintOrigin::Inherited,
            value,
        }
    }
    #[test]
    fn ceilings_cannot_be_weakened_and_readback_is_separate() {
        let f = ConstraintFamily::MemoryBytes;
        let a = ConstraintValue::Ceiling {
            decimal: "100".into(),
        };
        let i = compose_constraint_intent(
            &scope(),
            f,
            &[
                input(4, f, a.clone()),
                input(5, f, ConstraintValue::NoCeiling),
            ],
        )
        .unwrap();
        assert_eq!(i.value, a);
        assert!(!readback_not_weaker(
            &i,
            &scope(),
            f,
            &ConstraintValue::NoCeiling,
            EnforcementStrength::Hard
        ));
        assert!(!readback_not_weaker(
            &i,
            &scope(),
            f,
            &a,
            EnforcementStrength::Advisory
        ));
        assert!(readback_not_weaker(
            &i,
            &scope(),
            f,
            &ConstraintValue::Ceiling {
                decimal: "80".into()
            },
            EnforcementStrength::Hard
        ));
    }
    #[test]
    fn topology_scoped_sets_intersect_without_fixed_masks() {
        let f = ConstraintFamily::CpuAffinity;
        let a = ConstraintValue::CpuSet {
            ranges: vec![CpuRange {
                first: 64,
                last: 130,
            }],
        };
        let b = ConstraintValue::CpuSet {
            ranges: vec![CpuRange {
                first: 100,
                last: 200,
            }],
        };
        let r = compose_constraint_intent(&scope(), f, &[input(4, f, a), input(5, f, b)]).unwrap();
        assert_eq!(
            r.value,
            ConstraintValue::CpuSet {
                ranges: vec![CpuRange {
                    first: 100,
                    last: 130
                }]
            }
        );
        let bad = ConstraintValue::CpuSet {
            ranges: vec![CpuRange { first: 1, last: 2 }],
        };
        assert_eq!(
            compose_constraint_intent(&scope(), f, &[input(4, f, r.value), input(5, f, bad)]),
            Err(CompositionError::Conflict)
        );
    }
    #[test]
    fn unordered_weight_conflict_unknown_and_quota() {
        let f = ConstraintFamily::CpuWeight;
        assert_eq!(
            compose_constraint_intent(
                &scope(),
                f,
                &[
                    input(
                        4,
                        f,
                        ConstraintValue::ExactIntent {
                            value: "100".into()
                        }
                    ),
                    input(
                        5,
                        f,
                        ConstraintValue::ExactIntent {
                            value: "200".into()
                        }
                    )
                ]
            ),
            Err(CompositionError::Conflict)
        );
        let f = ConstraintFamily::CpuQuota;
        let a = ConstraintValue::CpuRatio {
            numerator: "3".into(),
            denominator: "2".into(),
        };
        let b = ConstraintValue::CpuRatio {
            numerator: "4".into(),
            denominator: "3".into(),
        };
        assert_eq!(
            compose_constraint_intent(&scope(), f, &[input(4, f, a), input(5, f, b.clone())])
                .unwrap()
                .value,
            b
        );
        assert_eq!(
            compose_constraint_intent(&scope(), f, &[input(4, f, ConstraintValue::Unknown)]),
            Err(CompositionError::Unknown)
        );
    }
    #[test]
    fn resume_removes_only_exact_owned_cause() {
        let a = SuspensionCause {
            cause_id: id(4),
            authority_id: id(10),
            authority_incarnation: "a".into(),
            revision: "r".into(),
        };
        let b = SuspensionCause {
            cause_id: id(5),
            authority_id: id(11),
            authority_incarnation: "b".into(),
            revision: "r".into(),
        };
        let i = SuspensionIntent {
            scope: scope(),
            revision: "1".into(),
            causes: vec![a.clone(), b.clone()],
        };
        assert_eq!(
            i.remove_cause("1", &b, a.authority_id, "a", "2"),
            Err(CompositionError::Conflict)
        );
        let next = i.remove_cause("1", &a, a.authority_id, "a", "2").unwrap();
        assert!(next.requests_suspended());
        assert_eq!(next.causes, vec![b]);
        assert!(next
            .remove_cause("1", &a, a.authority_id, "a", "3")
            .is_err());
    }
}
