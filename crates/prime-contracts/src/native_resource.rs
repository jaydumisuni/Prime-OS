//! Native cgroup-v2 accounting. Local ceilings are not effective limits.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "SCREAMING_SNAKE_CASE",
    deny_unknown_fields
)]
pub enum NativeValue<T> {
    Observed(T),
    Unavailable,
    Invalid,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "decimal",
    rename_all = "SCREAMING_SNAKE_CASE",
    deny_unknown_fields
)]
pub enum NativeLocalCeiling {
    Finite(String),
    NoLocalCeiling,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeCpuQuota {
    pub quota_usec: NativeLocalCeiling,
    pub period_usec: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeDeviceIo {
    pub major: u32,
    pub minor: u32,
    pub read_bytes: String,
    pub write_bytes: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeResourceSample {
    pub invocation_id: Uuid,
    /// Changes on recapture; no continuity inferred across Core restart.
    pub readback_incarnation: Uuid,
    /// CLOCK_MONOTONIC nanoseconds, excludes system suspend.
    pub window_start_ns: String,
    pub window_end_ns: String,
    /// Cumulative hierarchical CPU usage in microseconds.
    pub cpu_usage_usec: NativeValue<String>,
    pub memory_bytes: NativeValue<String>,
    pub swap_bytes: NativeValue<String>,
    /// pids.current counts tasks/threads rather than processes.
    pub task_count: NativeValue<String>,
    pub cpu_local_quota: NativeValue<NativeCpuQuota>,
    pub memory_local_ceiling: NativeValue<NativeLocalCeiling>,
    pub swap_local_ceiling: NativeValue<NativeLocalCeiling>,
    pub task_local_ceiling: NativeValue<NativeLocalCeiling>,
    /// Per-device counters only, no disjoint aggregate claim.
    pub device_io: NativeValue<Vec<NativeDeviceIo>>,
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
impl NativeResourceSample {
    /// Exact counter difference, not utilization. Reset or discontinuity
    /// cannot fabricate zero usage.
    pub fn cpu_delta_usec(&self, previous: &Self) -> Option<String> {
        if self.invocation_id.is_nil()
            || self.readback_incarnation.is_nil()
            || self.invocation_id != previous.invocation_id
            || self.readback_incarnation != previous.readback_incarnation
        {
            return None;
        }
        let a = decimal(&previous.window_start_ns)?;
        let b = decimal(&previous.window_end_ns)?;
        let c = decimal(&self.window_start_ns)?;
        let d = decimal(&self.window_end_ns)?;
        if a > b || b >= c || c > d {
            return None;
        }
        match (&previous.cpu_usage_usec, &self.cpu_usage_usec) {
            (NativeValue::Observed(x), NativeValue::Observed(y)) => {
                decimal(y)?.checked_sub(decimal(x)?).map(|v| v.to_string())
            }
            _ => None,
        }
    }
}
