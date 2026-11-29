//! PM0 closed obligation-universe semantics. These typed inputs do not
//! authenticate a source; Core must obtain them from qualified authorities.
use crate::{ClosureCertificate, ClosureQualification, SafetyInputFence};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObligationSourceBinding {
    pub authority_id: Uuid,
    pub incarnation: String,
    pub revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObligationRule {
    pub rule_id: String,
    pub source: ObligationSourceBinding,
    /// Only dependencies in strictly earlier strata are allowed.
    pub stratum: u8,
    pub dependencies: Vec<String>,
    pub fence: SafetyInputFence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObligationSource {
    pub binding: ObligationSourceBinding,
    pub closure: ClosureCertificate,
    pub qualification: ClosureQualification,
    pub rules: Vec<ObligationRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObligationUniverse {
    pub candidate_id: Uuid,
    pub operation: String,
    pub scope: String,
    pub bundle_generation: String,
    pub registry_revision: String,
    /// Exact source registry from Core, not inferred from received sources.
    pub expected_sources: Vec<ObligationSourceBinding>,
    pub source_registry_closure: ClosureCertificate,
    pub source_registry_qualification: ClosureQualification,
    pub sources: Vec<ObligationSource>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RuleVerdict {
    Satisfied,
    NotApplicable,
    Denied,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObligationEvaluation {
    /// Digest of the entire exact universe, including candidate and fences.
    pub universe_digest: String,
    pub rule_id: String,
    pub source: ObligationSourceBinding,
    pub verdict: RuleVerdict,
    pub evidence_ref: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObligationResolutionReceipt {
    pub candidate_id: Uuid,
    pub operation: String,
    pub scope: String,
    pub bundle_generation: String,
    pub registry_revision: String,
    pub universe_digest: String,
    pub resolution_digest: String,
    pub evaluations: Vec<ObligationEvaluation>,
}
