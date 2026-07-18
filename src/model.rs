use std::{fmt, time::Duration};

use clap::ValueEnum;
use hdrhistogram::Histogram;
use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum Workload {
    PointLookup,
    LibraryBrowse,
    PrefixSearch,
    TagFilter,
    RelationNeighbors,
    HierarchyChildren,
    ContinueWatching,
    WatchHistory,
    PopularityTop,
    StateWrite,
}

impl Workload {
    pub const ALL: [Self; 10] = [
        Self::PointLookup,
        Self::LibraryBrowse,
        Self::PrefixSearch,
        Self::TagFilter,
        Self::RelationNeighbors,
        Self::HierarchyChildren,
        Self::ContinueWatching,
        Self::WatchHistory,
        Self::PopularityTop,
        Self::StateWrite,
    ];

    pub const READS: [Self; 9] = [
        Self::PointLookup,
        Self::LibraryBrowse,
        Self::PrefixSearch,
        Self::TagFilter,
        Self::RelationNeighbors,
        Self::HierarchyChildren,
        Self::ContinueWatching,
        Self::WatchHistory,
        Self::PopularityTop,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PointLookup => "point_lookup",
            Self::LibraryBrowse => "library_browse",
            Self::PrefixSearch => "prefix_search",
            Self::TagFilter => "tag_filter",
            Self::RelationNeighbors => "relation_neighbors",
            Self::HierarchyChildren => "hierarchy_children",
            Self::ContinueWatching => "continue_watching",
            Self::WatchHistory => "watch_history",
            Self::PopularityTop => "popularity_top",
            Self::StateWrite => "state_write",
        }
    }
}

impl fmt::Display for Workload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Counts {
    pub media: u64,
    pub tags: u64,
    pub relations: u64,
    pub states: u64,
    pub history: u64,
    pub popularity: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LoadMeasurement {
    pub engine: String,
    pub engine_version: String,
    pub records: u64,
    pub users_seeded: u32,
    pub elapsed_s: f64,
    pub records_s: f64,
    pub storage_bytes: Option<u64>,
    pub counts: Counts,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Measurement {
    pub engine: String,
    pub engine_version: String,
    pub records: u64,
    pub users: u32,
    pub workload: Workload,
    #[serde(default)]
    pub trial: u32,
    pub operations: u64,
    pub successful_operations: u64,
    pub elapsed_s: f64,
    pub throughput_ops_s: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub errors: u64,
    pub run_kind: String,
}

impl Measurement {
    #[allow(clippy::too_many_arguments)]
    pub fn measured(
        engine: String,
        engine_version: String,
        records: u64,
        users: u32,
        workload: Workload,
        trial: u32,
        histogram: &Histogram<u64>,
        elapsed: Duration,
        errors: u64,
    ) -> Self {
        let successes = histogram.len();
        Self {
            engine,
            engine_version,
            records,
            users,
            workload,
            trial,
            operations: successes + errors,
            successful_operations: successes,
            elapsed_s: elapsed.as_secs_f64(),
            throughput_ops_s: successes as f64 / elapsed.as_secs_f64(),
            p50_ms: histogram.value_at_quantile(0.50) as f64 / 1_000.0,
            p95_ms: histogram.value_at_quantile(0.95) as f64 / 1_000.0,
            p99_ms: histogram.value_at_quantile(0.99) as f64 / 1_000.0,
            max_ms: histogram.max() as f64 / 1_000.0,
            errors,
            run_kind: "measured".into(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct HostInfo {
    pub captured_at: String,
    pub os: String,
    pub kernel: String,
    pub logical_cpus: usize,
    pub memory_bytes: u64,
    pub rustc: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BenchmarkRun {
    pub schema_version: u32,
    pub git_revision: Option<String>,
    pub host: HostInfo,
    pub configuration: RunConfiguration,
    pub loads: Vec<LoadMeasurement>,
    pub measurements: Vec<Measurement>,
    #[serde(default)]
    pub validations: Vec<ValidationMeasurement>,
    pub plans: Vec<QueryPlan>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RunConfiguration {
    pub engines: Vec<String>,
    pub record_scales: Vec<u64>,
    pub user_concurrency: Vec<u32>,
    pub operations_per_user: u32,
    pub warmup_operations: u32,
    #[serde(default = "default_repetitions")]
    pub repetitions: u32,
    pub seed_users: u32,
}

const fn default_repetitions() -> u32 {
    1
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ValidationMeasurement {
    pub engine: String,
    pub records: u64,
    pub workload: Workload,
    pub seed: u64,
    pub user_index: u32,
    pub rows: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct QueryPlan {
    pub engine: String,
    pub records: u64,
    pub workload: Workload,
    pub plan: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Projection {
    pub engine: String,
    pub workload: Workload,
    pub users: u32,
    pub target_records: u64,
    pub projected_p95_ms: f64,
    pub r_squared: f64,
    pub run_kind: String,
}

pub fn ordered_hex(index: u64) -> String {
    format!("{index:032x}")
}

pub fn relation_hex(index: u64) -> String {
    format!("10{index:030x}")
}

pub fn user_hex(index: u32) -> String {
    format!("01{index:030x}")
}

pub fn linear_log_projection(samples: &[(u64, f64)], target: u64) -> anyhow::Result<(f64, f64)> {
    anyhow::ensure!(samples.len() >= 2, "projection needs at least two samples");
    let points: Vec<(f64, f64)> = samples
        .iter()
        .filter(|(n, value)| *n > 0 && *value > 0.0)
        .map(|(n, value)| ((*n as f64).log10(), value.log10()))
        .collect();
    anyhow::ensure!(points.len() >= 2, "projection needs two positive samples");
    let x_mean = points.iter().map(|(x, _)| x).sum::<f64>() / points.len() as f64;
    let y_mean = points.iter().map(|(_, y)| y).sum::<f64>() / points.len() as f64;
    let denominator = points
        .iter()
        .map(|(x, _)| (x - x_mean).powi(2))
        .sum::<f64>();
    anyhow::ensure!(denominator > 0.0, "projection record scales must differ");
    let slope = points
        .iter()
        .map(|(x, y)| (x - x_mean) * (y - y_mean))
        .sum::<f64>()
        / denominator;
    let intercept = y_mean - slope * x_mean;
    let predicted = 10_f64.powf(intercept + slope * (target as f64).log10());
    let residual = points
        .iter()
        .map(|(x, y)| (y - (intercept + slope * x)).powi(2))
        .sum::<f64>();
    let total = points
        .iter()
        .map(|(_, y)| (y - y_mean).powi(2))
        .sum::<f64>();
    let r_squared = if total == 0.0 {
        1.0
    } else {
        1.0 - residual / total
    };
    Ok((predicted, r_squared))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_ordered_and_unique() {
        assert!(ordered_hex(1) < ordered_hex(2));
        assert_ne!(ordered_hex(5), relation_hex(5));
        assert_eq!(ordered_hex(1).len(), 32);
    }

    #[test]
    fn projection_fits_power_law() {
        let (predicted, r2) = linear_log_projection(&[(10, 2.0), (100, 20.0)], 1_000).unwrap();
        assert!((predicted - 200.0).abs() < 1e-8);
        assert!((r2 - 1.0).abs() < 1e-8);
    }
}
