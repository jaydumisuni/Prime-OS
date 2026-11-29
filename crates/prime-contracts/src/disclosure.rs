//! PM0 typed disclosure descriptors. No renderer-supplied descriptor or
//! scope claim is authorization. Core owns the registry and qualifications.
use crate::{AssuranceKind, ClosureGrade, ControlBundleState, PermissionFamily};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn token(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DisclosureKind {
    Summary,
    Detail,
    History,
    Subscription,
    ArtifactGenerate,
    ArtifactRelease,
    Clipboard,
    Locator,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ClassificationFloor {
    Ordinary,
    Sensitive,
    Restricted,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ObservationCost {
    Passive,
    BoundedActive,
    ExplicitActivation,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DisclosurePresentation {
    ScopedView,
    RedactedView,
    AuthorizedArtifact,
    TrustedClipboard,
    AuthorizedLocator,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DisclosureAudit {
    Ordinary,
    MandatoryProtected,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExistencePolicy {
    RevealWithinAuthorizedScope,
    ConcealDenialAndAbsence,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisclosureKey {
    pub operation: String,
    pub object_family: String,
    pub field_class: String,
}
impl DisclosureKey {
    pub fn valid_shape(&self) -> bool {
        [&self.operation, &self.object_family, &self.field_class]
            .iter()
            .all(|v| token(v))
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisclosureLimits {
    pub max_objects: u32,
    pub max_bytes: u32,
    pub max_requests_per_window: u32,
    pub rate_window_ms: u32,
    pub max_release_lease_ms: u32,
    pub max_observation_age_ms: u32,
}
impl DisclosureLimits {
    fn valid(&self) -> bool {
        (1..=4096).contains(&self.max_objects)
            && (1..=1024 * 1024).contains(&self.max_bytes)
            && (1..=1024).contains(&self.max_requests_per_window)
            && (1..=60_000).contains(&self.rate_window_ms)
            && (1..=30_000).contains(&self.max_release_lease_ms)
            && (1..=60_000).contains(&self.max_observation_age_ms)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisclosureDescriptor {
    pub descriptor_id: Uuid,
    pub version: String,
    pub bundle_generation: String,
    pub key: DisclosureKey,
    pub kind: DisclosureKind,
    /// Exact field allowlist; all other field requests are unsupported.
    pub allowed_fields: Vec<String>,
    pub permission: PermissionFamily,
    pub assurance: AssuranceKind,
    pub required_closure: ClosureGrade,
    pub classification: ClassificationFloor,
    pub cost: ObservationCost,
    pub presentation: DisclosurePresentation,
    pub audit: DisclosureAudit,
    pub filter_fields: Vec<String>,
    pub sort_fields: Vec<String>,
    pub search_fields: Vec<String>,
    pub transform_ref: Option<String>,
    pub externalization_allowed: bool,
    pub existence: ExistencePolicy,
    pub limits: DisclosureLimits,
}
fn canonical_fields(v: &[String], max: usize) -> bool {
    v.len() <= max && v.iter().all(|s| token(s)) && v.windows(2).all(|w| w[0] < w[1])
}
impl DisclosureDescriptor {
    pub fn valid_shape(&self) -> bool {
        if self.descriptor_id.is_nil()
            || !token(&self.version)
            || !token(&self.bundle_generation)
            || !self.key.valid_shape()
            || self.allowed_fields.is_empty()
            || !canonical_fields(&self.allowed_fields, 128)
            || !self.limits.valid()
            || self.transform_ref.as_ref().is_some_and(|v| !token(v))
        {
            return false;
        }
        if ![&self.filter_fields, &self.sort_fields, &self.search_fields]
            .iter()
            .all(|v| {
                canonical_fields(v, 128)
                    && v.iter()
                        .all(|f| self.allowed_fields.binary_search(f).is_ok())
            })
        {
            return false;
        }
        if self.classification != ClassificationFloor::Ordinary
            && (self.permission == PermissionFamily::OrdinaryInventory
                || self.audit != DisclosureAudit::MandatoryProtected
                || self.existence != ExistencePolicy::ConcealDenialAndAbsence)
        {
            return false;
        }
        if self.kind == DisclosureKind::ArtifactRelease
            && (self.permission != PermissionFamily::Export
                || !self.externalization_allowed
                || self.presentation != DisclosurePresentation::AuthorizedArtifact
                || self.audit != DisclosureAudit::MandatoryProtected
                || self.transform_ref.is_none())
        {
            return false;
        }
        if self.kind == DisclosureKind::ArtifactGenerate
            && (self.permission != PermissionFamily::Export
                || self.externalization_allowed
                || self.audit != DisclosureAudit::MandatoryProtected)
        {
            return false;
        }
        if self.externalization_allowed
            && !matches!(
                self.kind,
                DisclosureKind::ArtifactRelease
                    | DisclosureKind::Clipboard
                    | DisclosureKind::Locator
            )
        {
            return false;
        }
        if self.kind == DisclosureKind::Clipboard
            && (self.presentation != DisclosurePresentation::TrustedClipboard
                || self.audit != DisclosureAudit::MandatoryProtected
                || self.transform_ref.is_none())
        {
            return false;
        }
        if self.kind == DisclosureKind::Locator
            && (self.presentation != DisclosurePresentation::AuthorizedLocator
                || self.audit != DisclosureAudit::MandatoryProtected)
        {
            return false;
        }
        matches!(
            self.permission,
            PermissionFamily::OrdinaryInventory
                | PermissionFamily::SensitiveInventory
                | PermissionFamily::ProtectedRead
                | PermissionFamily::Diagnostics
                | PermissionFamily::Export
        )
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DescriptorError {
    Unsupported,
    Ambiguous,
    Invalid,
    Inactive,
}
/// Selection is exact. No first-match or weaker permission fallback.
/// Authority must supply the complete admitted CAB descriptor registry.
pub fn select_disclosure<'a>(
    registry: &'a [DisclosureDescriptor],
    bundle: &str,
    state: ControlBundleState,
    key: &DisclosureKey,
    version: &str,
) -> Result<&'a DisclosureDescriptor, DescriptorError> {
    use DescriptorError::*;
    if state != ControlBundleState::Active {
        return Err(Inactive);
    }
    if registry.len() > 1024 || !key.valid_shape() || !token(bundle) || !token(version) {
        return Err(Invalid);
    }
    let mut matches = registry
        .iter()
        .filter(|d| d.bundle_generation == bundle && d.key == *key);
    let selected = matches.next().ok_or(Unsupported)?;
    if matches.next().is_some() {
        return Err(Ambiguous);
    }
    if !selected.valid_shape() {
        return Err(Invalid);
    }
    if selected.version != version {
        return Err(Unsupported);
    }
    Ok(selected)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn descriptor() -> DisclosureDescriptor {
        DisclosureDescriptor {
            descriptor_id: Uuid::from_u128(1),
            version: "1".into(),
            bundle_generation: "cab".into(),
            key: DisclosureKey {
                operation: "READ_PROCESS".into(),
                object_family: "process".into(),
                field_class: "sensitive_detail".into(),
            },
            kind: DisclosureKind::Detail,
            allowed_fields: vec!["argv".into(), "path".into()],
            permission: PermissionFamily::SensitiveInventory,
            assurance: AssuranceKind::RecentReauth,
            required_closure: ClosureGrade::Partial,
            classification: ClassificationFloor::Sensitive,
            cost: ObservationCost::Passive,
            presentation: DisclosurePresentation::ScopedView,
            audit: DisclosureAudit::MandatoryProtected,
            filter_fields: vec![],
            sort_fields: vec![],
            search_fields: vec![],
            transform_ref: None,
            externalization_allowed: false,
            existence: ExistencePolicy::ConcealDenialAndAbsence,
            limits: DisclosureLimits {
                max_objects: 1,
                max_bytes: 4096,
                max_requests_per_window: 4,
                rate_window_ms: 1000,
                max_release_lease_ms: 1000,
                max_observation_age_ms: 1000,
            },
        }
    }
    #[test]
    fn no_permission_fallback_or_ambiguous_selection() {
        let d = descriptor();
        let key = d.key.clone();
        assert!(
            select_disclosure(&[d.clone()], "cab", ControlBundleState::Active, &key, "1").is_ok()
        );
        assert_eq!(
            select_disclosure(
                &[d.clone(), d.clone()],
                "cab",
                ControlBundleState::Active,
                &key,
                "1"
            ),
            Err(DescriptorError::Ambiguous)
        );
        let mut ordinary = key.clone();
        ordinary.field_class = "ordinary_summary".into();
        assert_eq!(
            select_disclosure(
                &[d.clone()],
                "cab",
                ControlBundleState::Active,
                &ordinary,
                "1"
            ),
            Err(DescriptorError::Unsupported)
        );
        assert_eq!(
            select_disclosure(
                &[d.clone()],
                "cab",
                ControlBundleState::Superseded,
                &key,
                "1"
            ),
            Err(DescriptorError::Inactive)
        );
        assert_eq!(
            select_disclosure(&[d], "cab", ControlBundleState::Active, &key, "2"),
            Err(DescriptorError::Unsupported)
        );
    }
    #[test]
    fn protected_descriptor_cannot_weaken_or_smuggle_hidden_filter() {
        let mut d = descriptor();
        d.permission = PermissionFamily::OrdinaryInventory;
        assert!(!d.valid_shape());
        let mut d = descriptor();
        d.filter_fields = vec!["environment".into()];
        assert!(!d.valid_shape());
        let mut d = descriptor();
        d.externalization_allowed = true;
        assert!(!d.valid_shape());
        let mut d = descriptor();
        d.kind = DisclosureKind::ArtifactRelease;
        assert!(!d.valid_shape());
    }
}
