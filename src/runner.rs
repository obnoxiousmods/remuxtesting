use std::{collections::BTreeMap, path::Path, process::Command, sync::Arc, time::Instant};

use anyhow::{Context, Result};
use futures::future::join_all;
use hdrhistogram::Histogram;
use parking_lot::Mutex;
use sysinfo::System;
use tokio::sync::Barrier;

use crate::{
    adapters::DatabaseAdapter,
    model::{
        BenchmarkRun, HostInfo, LoadMeasurement, Measurement, QueryPlan, RunConfiguration,
        ValidationMeasurement, Workload,
    },
};

#[derive(Clone, Debug)]
pub struct MatrixOptions {
    pub record_scales: Vec<u64>,
    pub user_concurrency: Vec<u32>,
    pub operations_per_user: u32,
    pub warmup_operations: u32,
    pub repetitions: u32,
    pub seed_users: u32,
    pub batch_size: u64,
}

pub async fn run_matrix(
    adapters: Vec<Arc<dyn DatabaseAdapter>>,
    options: MatrixOptions,
) -> Result<BenchmarkRun> {
    let mut run = BenchmarkRun {
        schema_version: 2,
        git_revision: git_revision(),
        host: host_info(),
        configuration: RunConfiguration {
            engines: adapters.iter().map(|a| a.name().to_owned()).collect(),
            record_scales: options.record_scales.clone(),
            user_concurrency: options.user_concurrency.clone(),
            operations_per_user: options.operations_per_user,
            warmup_operations: options.warmup_operations,
            repetitions: options.repetitions,
            seed_users: options.seed_users,
        },
        loads: Vec::new(),
        measurements: Vec::new(),
        validations: Vec::new(),
        plans: Vec::new(),
        warnings: vec![
            "Measurements share the host with live services; inspect host and engine configuration before generalizing.".into(),
            "The 1,000,000,000-record case is projected from measured scales and is never labeled measured.".into(),
            "All latency measurements are warm-cache trials; cold-start behavior is reported separately when available.".into(),
        ],
    };

    for adapter in adapters {
        let version = adapter.version().await?;
        for &records in &options.record_scales {
            eprintln!("[{}] reset/load {} records", adapter.name(), records);
            adapter.reset().await?;
            let load_started = Instant::now();
            adapter
                .load(records, options.seed_users, options.batch_size)
                .await?;
            adapter.optimize().await?;
            let load_elapsed = load_started.elapsed();
            let counts = adapter.counts().await?;
            anyhow::ensure!(
                counts.media == records,
                "{} loaded {} media records, expected {records}",
                adapter.name(),
                counts.media
            );
            run.loads.push(LoadMeasurement {
                engine: adapter.name().into(),
                engine_version: version.clone(),
                records,
                users_seeded: options.seed_users,
                elapsed_s: load_elapsed.as_secs_f64(),
                records_s: records as f64 / load_elapsed.as_secs_f64(),
                storage_bytes: adapter.storage_bytes().await?,
                counts,
            });

            for workload in Workload::READS {
                for seed in [0, 1, 17, 997] {
                    let rows = adapter.execute(workload, seed, 0).await.with_context(|| {
                        format!(
                            "validate {} records={records} workload={workload} seed={seed}",
                            adapter.name()
                        )
                    })?;
                    run.validations.push(ValidationMeasurement {
                        engine: adapter.name().into(),
                        records,
                        workload,
                        seed,
                        user_index: 0,
                        rows,
                    });
                }
            }

            for workload in Workload::ALL {
                let plan = adapter
                    .explain(workload, records)
                    .await
                    .unwrap_or_else(|error| format!("EXPLAIN failed: {error:#}"));
                run.plans.push(QueryPlan {
                    engine: adapter.name().into(),
                    records,
                    workload,
                    plan,
                });
            }

            for trial in 0..options.repetitions {
                let mut workloads = Workload::READS.to_vec();
                let workload_rotation =
                    (trial as usize + records.ilog10() as usize) % workloads.len();
                workloads.rotate_left(workload_rotation);
                if trial % 2 == 1 {
                    workloads.reverse();
                }
                let mut user_order = options.user_concurrency.clone();
                let user_rotation = trial as usize % user_order.len();
                user_order.rotate_left(user_rotation);
                for workload in workloads {
                    for &users in &user_order {
                        eprintln!(
                            "[{}] records={} trial={} users={} workload={}",
                            adapter.name(),
                            records,
                            trial,
                            users,
                            workload
                        );
                        let measurement = run_workload(
                            Arc::clone(&adapter),
                            &version,
                            records,
                            users,
                            workload,
                            trial,
                            options.operations_per_user,
                            options.warmup_operations,
                        )
                        .await;
                        run.measurements.push(measurement);
                    }
                }
            }
            for trial in 0..options.repetitions {
                for &users in &options.user_concurrency {
                    eprintln!(
                        "[{}] records={} trial={} users={} workload={}",
                        adapter.name(),
                        records,
                        trial,
                        users,
                        Workload::StateWrite
                    );
                    run.measurements.push(
                        run_workload(
                            Arc::clone(&adapter),
                            &version,
                            records,
                            users,
                            Workload::StateWrite,
                            trial,
                            options.operations_per_user,
                            options.warmup_operations,
                        )
                        .await,
                    );
                }
            }
        }
    }
    Ok(run)
}

#[allow(clippy::too_many_arguments)]
async fn run_workload(
    adapter: Arc<dyn DatabaseAdapter>,
    version: &str,
    records: u64,
    users: u32,
    workload: Workload,
    trial: u32,
    operations_per_user: u32,
    warmup_operations: u32,
) -> Measurement {
    let operations_per_user = operations_per_user.max(200_u32.div_ceil(users));
    let warmups = (0..users)
        .map(|user| {
            let adapter = Arc::clone(&adapter);
            tokio::spawn(async move {
                for operation in 0..warmup_operations {
                    let _ = adapter
                        .execute(workload, mix_seed(records, trial, user, operation), user)
                        .await;
                }
            })
        })
        .collect::<Vec<_>>();
    for result in join_all(warmups).await {
        if let Err(error) = result {
            eprintln!("[{}] warmup task failed: {error}", adapter.name());
        }
    }
    let barrier = Arc::new(Barrier::new(users as usize + 1));
    let histogram = Arc::new(Mutex::new(
        Histogram::<u64>::new_with_bounds(1, 600_000_000, 3).unwrap(),
    ));
    let errors = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let tasks = (0..users)
        .map(|user| {
            let adapter = Arc::clone(&adapter);
            let barrier = Arc::clone(&barrier);
            let histogram = Arc::clone(&histogram);
            let errors = Arc::clone(&errors);
            tokio::spawn(async move {
                barrier.wait().await;
                for operation in 0..operations_per_user {
                    let started = Instant::now();
                    match adapter
                        .execute(workload, mix_seed(records, trial, user, operation), user)
                        .await
                    {
                        Ok(_) => {
                            let micros = started.elapsed().as_micros().clamp(1, 600_000_000) as u64;
                            let _ = histogram.lock().record(micros);
                        }
                        Err(error) => {
                            errors.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            eprintln!("[{}] {} error: {error:#}", adapter.name(), workload);
                        }
                    }
                }
            })
        })
        .collect::<Vec<_>>();
    let started = Instant::now();
    barrier.wait().await;
    for result in join_all(tasks).await {
        if let Err(error) = result {
            eprintln!("[{}] measured task failed: {error}", adapter.name());
            errors.fetch_add(
                operations_per_user as u64,
                std::sync::atomic::Ordering::Relaxed,
            );
        }
    }
    let elapsed = started.elapsed();
    let histogram = histogram.lock();
    Measurement::measured(
        adapter.name().into(),
        version.into(),
        records,
        users,
        workload,
        trial,
        &histogram,
        elapsed,
        errors.load(std::sync::atomic::Ordering::Relaxed),
    )
}

fn mix_seed(records: u64, trial: u32, user: u32, operation: u32) -> u64 {
    if records == 0 {
        return 0;
    }
    (user as u64)
        .wrapping_mul(0x9e3779b97f4a7c15)
        .wrapping_add((trial as u64).wrapping_mul(0x94d049bb133111eb))
        .wrapping_add((operation as u64).wrapping_mul(0xbf58476d1ce4e5b9))
        % records
}

pub async fn write_run(path: &Path, run: &BenchmarkRun) -> Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let data = serde_json::to_vec_pretty(run)?;
    tokio::fs::write(path, data)
        .await
        .with_context(|| format!("write {}", path.display()))
}

pub async fn read_run(path: &Path) -> Result<BenchmarkRun> {
    Ok(serde_json::from_slice(&tokio::fs::read(path).await?)?)
}

fn git_revision() -> Option<String> {
    Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
}

fn host_info() -> HostInfo {
    let mut system = System::new_all();
    system.refresh_all();
    HostInfo {
        captured_at: chrono::Utc::now().to_rfc3339(),
        os: System::long_os_version().unwrap_or_default(),
        kernel: System::kernel_version().unwrap_or_default(),
        logical_cpus: system.cpus().len(),
        memory_bytes: system.total_memory(),
        rustc: Command::new("rustc")
            .arg("--version")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .unwrap_or_default()
            .trim()
            .to_owned(),
    }
}

pub fn summarize_errors(run: &BenchmarkRun) -> BTreeMap<String, u64> {
    let mut map = BTreeMap::new();
    for m in &run.measurements {
        *map.entry(m.engine.clone()).or_default() += m.errors;
    }
    map
}
