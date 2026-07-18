use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use anyhow::{Context, Result};
use clap::Parser;
use futures::future::join_all;
use hdrhistogram::Histogram;
use parking_lot::Mutex;
use remuxtesting::model::Workload;
use serde::Serialize;
use sqlx::{Row, SqlitePool, sqlite::SqlitePoolOptions};
use tokio::sync::Barrier;

const WORKLOADS: [Workload; 9] = [
    Workload::PointLookup,
    Workload::LibraryBrowse,
    Workload::PrefixSearch,
    Workload::TagFilter,
    Workload::RelationNeighbors,
    Workload::HierarchyChildren,
    Workload::ContinueWatching,
    Workload::WatchHistory,
    Workload::PopularityTop,
];

#[derive(Debug, Parser)]
#[command(about = "Read-only replay against private copies of a production Remux SQLite DB")]
struct Args {
    #[arg(long, value_delimiter = ',', required = true)]
    snapshots: Vec<PathBuf>,
    #[arg(long, value_delimiter = ',', default_value = "1,10,100")]
    users: Vec<u32>,
    #[arg(long, default_value_t = 3)]
    repetitions: u32,
    #[arg(long, default_value_t = 1_000)]
    total_operations: u32,
    #[arg(
        long,
        default_value = ".runtime/realworld/sqlite-snapshot-results.json"
    )]
    output: PathBuf,
}

#[derive(Clone, Debug)]
enum Parameter {
    Blob(Vec<u8>),
    Text(String),
}

#[derive(Debug, Serialize)]
struct Output {
    captured_at: String,
    source: String,
    production_copy_only: bool,
    measurements: Vec<SnapshotMeasurement>,
}

#[derive(Debug, Serialize)]
struct SnapshotMeasurement {
    snapshot: String,
    bytes: u64,
    media_records: i64,
    workload: Workload,
    users: u32,
    trial: u32,
    operations: u64,
    elapsed_s: f64,
    throughput_ops_s: f64,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    max_ms: f64,
    errors: u64,
}

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<()> {
    let args = Args::parse();
    anyhow::ensure!(
        !args.snapshots.is_empty(),
        "at least one snapshot is required"
    );
    anyhow::ensure!(args.repetitions > 0, "repetitions must be positive");
    anyhow::ensure!(
        args.users.iter().all(|users| *users > 0 && *users <= 100),
        "users must be in 1..=100"
    );
    let mut output = Output {
        captured_at: chrono::Utc::now().to_rfc3339(),
        source: "read-only isolated copy of /opt/remux/data/db.sqlite".into(),
        production_copy_only: true,
        measurements: Vec::new(),
    };
    for path in &args.snapshots {
        let metadata = tokio::fs::metadata(path)
            .await
            .with_context(|| format!("stat {}", path.display()))?;
        let uri = format!("sqlite://{}?mode=ro", path.display());
        let pool = SqlitePoolOptions::new()
            .min_connections(1)
            .max_connections(100)
            .after_connect(|connection, _| {
                Box::pin(async move {
                    sqlx::query("PRAGMA cache_size=-16384")
                        .execute(&mut *connection)
                        .await?;
                    sqlx::query("PRAGMA mmap_size=2147483648")
                        .execute(&mut *connection)
                        .await?;
                    sqlx::query("PRAGMA temp_store=MEMORY")
                        .execute(&mut *connection)
                        .await?;
                    Ok(())
                })
            })
            .connect(&uri)
            .await
            .with_context(|| format!("open {} read-only", path.display()))?;
        let media_records = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM media")
            .fetch_one(&pool)
            .await?;
        let parameters = load_parameters(&pool).await?;
        for trial in 0..args.repetitions {
            let mut workloads = WORKLOADS.to_vec();
            let workload_count = workloads.len();
            workloads.rotate_left(trial as usize % workload_count);
            if trial % 2 == 1 {
                workloads.reverse();
            }
            for workload in workloads {
                let params = parameters
                    .get(&workload)
                    .with_context(|| format!("missing parameters for {workload}"))?;
                for &users in &args.users {
                    eprintln!(
                        "[{}] trial={} users={} workload={}",
                        path.display(),
                        trial,
                        users,
                        workload
                    );
                    output.measurements.push(
                        measure(
                            &pool,
                            path,
                            metadata.len(),
                            media_records,
                            workload,
                            params,
                            users,
                            trial,
                            args.total_operations,
                        )
                        .await,
                    );
                }
            }
        }
    }
    if let Some(parent) = args.output.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(&args.output, serde_json::to_vec_pretty(&output)?).await?;
    println!("wrote {}", args.output.display());
    Ok(())
}

async fn load_parameters(
    pool: &SqlitePool,
) -> Result<std::collections::BTreeMap<Workload, Vec<Parameter>>> {
    let mut map = std::collections::BTreeMap::new();
    map.insert(
        Workload::PointLookup,
        blobs(pool, "SELECT id FROM media WHERE rowid%1327=0 LIMIT 1000").await?,
    );
    map.insert(
        Workload::LibraryBrowse,
        ["movie", "series", "episode", "track", "album", "tv_channel"]
            .into_iter()
            .map(|value| Parameter::Text(value.into()))
            .collect(),
    );
    map.insert(
        Workload::PrefixSearch,
        texts(
            pool,
            "SELECT DISTINCT substr(title,1,4) FROM media WHERE length(title)>=4 LIMIT 1000",
        )
        .await?,
    );
    map.insert(
        Workload::TagFilter,
        texts(pool, "SELECT DISTINCT tag FROM media_tags LIMIT 1000").await?,
    );
    map.insert(
        Workload::RelationNeighbors,
        blobs(
            pool,
            "SELECT DISTINCT left_media_id FROM media_relations WHERE role='actor' LIMIT 1000",
        )
        .await?,
    );
    map.insert(
        Workload::HierarchyChildren,
        blobs(
            pool,
            "SELECT DISTINCT parent_id FROM media WHERE parent_id IS NOT NULL LIMIT 1000",
        )
        .await?,
    );
    map.insert(
        Workload::ContinueWatching,
        blobs(
            pool,
            "SELECT DISTINCT user_id FROM user_media_state LIMIT 1000",
        )
        .await?,
    );
    map.insert(
        Workload::WatchHistory,
        blobs(
            pool,
            "SELECT DISTINCT user_id FROM watch_history LIMIT 1000",
        )
        .await?,
    );
    map.insert(
        Workload::PopularityTop,
        texts(
            pool,
            "SELECT max(period_key) FROM popularity_agg WHERE period='monthly'",
        )
        .await?,
    );
    for (workload, values) in &map {
        anyhow::ensure!(
            !values.is_empty(),
            "no production parameters for {workload}"
        );
    }
    Ok(map)
}

async fn blobs(pool: &SqlitePool, query: &str) -> Result<Vec<Parameter>> {
    Ok(sqlx::query(query)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| row.get::<Vec<u8>, _>(0))
        .map(Parameter::Blob)
        .collect())
}

async fn texts(pool: &SqlitePool, query: &str) -> Result<Vec<Parameter>> {
    Ok(sqlx::query(query)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| row.get::<String, _>(0))
        .map(Parameter::Text)
        .collect())
}

#[allow(clippy::too_many_arguments)]
async fn measure(
    pool: &SqlitePool,
    path: &Path,
    bytes: u64,
    media_records: i64,
    workload: Workload,
    parameters: &[Parameter],
    users: u32,
    trial: u32,
    total_operations: u32,
) -> SnapshotMeasurement {
    let operations_per_user = total_operations.max(users).div_ceil(users);
    let histogram = Arc::new(Mutex::new(
        Histogram::<u64>::new_with_bounds(1, 600_000_000, 3).expect("valid histogram bounds"),
    ));
    let errors = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let barrier = Arc::new(Barrier::new(users as usize + 1));
    let tasks: Vec<_> = (0..users)
        .map(|user| {
            let pool = pool.clone();
            let histogram = Arc::clone(&histogram);
            let errors = Arc::clone(&errors);
            let barrier = Arc::clone(&barrier);
            let parameters = parameters.to_vec();
            tokio::spawn(async move {
                for warmup in 0..3 {
                    let index = parameter_index(user, warmup, trial, parameters.len());
                    let _ = execute(&pool, workload, &parameters[index]).await;
                }
                barrier.wait().await;
                for operation in 0..operations_per_user {
                    let index = parameter_index(user, operation, trial, parameters.len());
                    let started = Instant::now();
                    match execute(&pool, workload, &parameters[index]).await {
                        Ok(_) => {
                            let micros = started.elapsed().as_micros().clamp(1, 600_000_000) as u64;
                            let _ = histogram.lock().record(micros);
                        }
                        Err(error) => {
                            errors.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            eprintln!("snapshot {workload} error: {error:#}");
                        }
                    }
                }
            })
        })
        .collect();
    barrier.wait().await;
    let started = Instant::now();
    for result in join_all(tasks).await {
        if let Err(error) = result {
            eprintln!("snapshot task failed: {error}");
            errors.fetch_add(
                operations_per_user as u64,
                std::sync::atomic::Ordering::Relaxed,
            );
        }
    }
    let elapsed = started.elapsed();
    let histogram = histogram.lock();
    SnapshotMeasurement {
        snapshot: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        bytes,
        media_records,
        workload,
        users,
        trial,
        operations: histogram.len() + errors.load(std::sync::atomic::Ordering::Relaxed),
        elapsed_s: elapsed.as_secs_f64(),
        throughput_ops_s: histogram.len() as f64 / elapsed.as_secs_f64(),
        p50_ms: histogram.value_at_quantile(0.50) as f64 / 1_000.0,
        p95_ms: histogram.value_at_quantile(0.95) as f64 / 1_000.0,
        p99_ms: histogram.value_at_quantile(0.99) as f64 / 1_000.0,
        max_ms: histogram.max() as f64 / 1_000.0,
        errors: errors.load(std::sync::atomic::Ordering::Relaxed),
    }
}

fn parameter_index(user: u32, operation: u32, trial: u32, length: usize) -> usize {
    (user as usize * 97 + operation as usize * 131 + trial as usize * 53) % length
}

async fn execute(pool: &SqlitePool, workload: Workload, parameter: &Parameter) -> Result<usize> {
    let rows = match (workload, parameter) {
        (Workload::PointLookup, Parameter::Blob(id)) => {
            sqlx::query("SELECT * FROM media WHERE id=?")
                .bind(id)
                .fetch_all(pool)
                .await?
        }
        (Workload::LibraryBrowse, Parameter::Text(kind)) => sqlx::query(
            "SELECT id,title,rating_critic FROM media WHERE kind=? AND enabled=1 ORDER BY COALESCE(digital_released_at,released_at,'1900-01-01') DESC,id DESC LIMIT 50",
        )
        .bind(kind)
        .fetch_all(pool)
        .await?,
        (Workload::PrefixSearch, Parameter::Text(prefix)) => {
            let upper = format!("{prefix}\u{ffff}");
            sqlx::query(
                "SELECT id,title,kind FROM media WHERE title>=? COLLATE NOCASE AND title<? COLLATE NOCASE ORDER BY title COLLATE NOCASE,id LIMIT 50",
            )
            .bind(prefix)
            .bind(upper)
            .fetch_all(pool)
            .await?
        }
        (Workload::TagFilter, Parameter::Text(tag)) => sqlx::query(
            "SELECT m.id,m.title FROM media m JOIN media_tags t ON t.media_id=m.id WHERE t.tag=? COLLATE NOCASE ORDER BY m.id LIMIT 50",
        )
        .bind(tag)
        .fetch_all(pool)
        .await?,
        (Workload::RelationNeighbors, Parameter::Blob(id)) => sqlx::query(
            "SELECT m.id,m.title,r.weight FROM media_relations r JOIN media m ON m.id=r.right_media_id WHERE r.left_media_id=? AND r.role='actor' ORDER BY r.weight,m.id LIMIT 50",
        )
        .bind(id)
        .fetch_all(pool)
        .await?,
        (Workload::HierarchyChildren, Parameter::Blob(id)) => sqlx::query(
            "SELECT id,title,kind FROM media WHERE parent_id=? ORDER BY kind DESC,COALESCE(digital_released_at,released_at) DESC,id DESC LIMIT 100",
        )
        .bind(id)
        .fetch_all(pool)
        .await?,
        (Workload::ContinueWatching, Parameter::Blob(id)) => sqlx::query(
            "SELECT m.id,m.title,s.playback_position FROM user_media_state s JOIN media m ON m.id=s.media_id WHERE s.user_id=? AND s.playback_position>0 ORDER BY s.last_played_at DESC LIMIT 50",
        )
        .bind(id)
        .fetch_all(pool)
        .await?,
        (Workload::WatchHistory, Parameter::Blob(id)) => sqlx::query(
            "SELECT media_id,position_ticks,completed,created_at FROM watch_history WHERE user_id=? AND event_type='playback_stop' ORDER BY created_at DESC LIMIT 100",
        )
        .bind(id)
        .fetch_all(pool)
        .await?,
        (Workload::PopularityTop, Parameter::Text(period_key)) => sqlx::query(
            "SELECT m.id,m.title,p.avg FROM popularity_agg p JOIN media m ON m.id=p.media_id WHERE p.period='monthly' AND p.period_key=? AND p.latest=1 ORDER BY p.avg DESC,p.media_id DESC LIMIT 100",
        )
        .bind(period_key)
        .fetch_all(pool)
        .await?,
        _ => anyhow::bail!("invalid parameter for {workload}"),
    };
    Ok(rows.len())
}
