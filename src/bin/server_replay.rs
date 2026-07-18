use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Instant};

use anyhow::Result;
use clap::Parser;
use futures::future::join_all;
use hdrhistogram::Histogram;
use parking_lot::Mutex;
use remuxtesting::model::Workload;
use serde::Serialize;
use sqlx::{
    MySqlPool, PgPool, Row, SqlitePool, mysql::MySqlPoolOptions, postgres::PgPoolOptions,
    sqlite::SqlitePoolOptions,
};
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
#[command(about = "Replay production Remux read shapes against isolated PostgreSQL/MariaDB ports")]
struct Args {
    #[arg(long)]
    source_snapshot: PathBuf,
    #[arg(long, env = "REMUXBENCH_POSTGRES_DSN")]
    postgres_dsn: Option<String>,
    #[arg(long, env = "REMUXBENCH_MARIADB_DSN")]
    mariadb_dsn: Option<String>,
    #[arg(long, value_delimiter = ',', default_value = "1,10,100")]
    users: Vec<u32>,
    #[arg(long, default_value_t = 3)]
    repetitions: u32,
    #[arg(long, default_value_t = 200)]
    total_operations: u32,
    #[arg(long, default_value = ".runtime/realworld/server-replay-results.json")]
    output: PathBuf,
}

#[derive(Clone, Debug)]
enum Parameter {
    HexId(String),
    Text(String),
}

#[derive(Clone)]
enum Engine {
    Postgres(PgPool),
    MariaDb(MySqlPool),
}

impl Engine {
    fn name(&self) -> &'static str {
        match self {
            Self::Postgres(_) => "postgres",
            Self::MariaDb(_) => "mariadb",
        }
    }
    async fn media_count(&self) -> Result<i64> {
        Ok(match self {
            Self::Postgres(pool) => {
                sqlx::query_scalar("SELECT count(*) FROM media")
                    .fetch_one(pool)
                    .await?
            }
            Self::MariaDb(pool) => {
                sqlx::query_scalar("SELECT count(*) FROM media")
                    .fetch_one(pool)
                    .await?
            }
        })
    }
    async fn execute(&self, workload: Workload, parameter: &Parameter) -> Result<usize> {
        match self {
            Self::Postgres(pool) => execute_postgres(pool, workload, parameter).await,
            Self::MariaDb(pool) => execute_mariadb(pool, workload, parameter).await,
        }
    }
}

#[derive(Debug, Serialize)]
struct Output {
    captured_at: String,
    source: String,
    measurements: Vec<Measurement>,
}

#[derive(Debug, Serialize)]
struct Measurement {
    engine: String,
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
        args.postgres_dsn.is_some() || args.mariadb_dsn.is_some(),
        "supply at least one server DSN"
    );
    anyhow::ensure!(args.repetitions > 0, "repetitions must be positive");
    anyhow::ensure!(
        args.users.iter().all(|v| *v > 0 && *v <= 100),
        "users must be 1..=100"
    );
    let source = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&format!(
            "sqlite://{}?mode=ro",
            args.source_snapshot.display()
        ))
        .await?;
    let parameters = load_parameters(&source).await?;
    let mut engines = Vec::new();
    if let Some(dsn) = args.postgres_dsn {
        engines.push(Engine::Postgres(
            PgPoolOptions::new()
                .max_connections(100)
                .connect(&dsn)
                .await?,
        ));
    }
    if let Some(dsn) = args.mariadb_dsn {
        engines.push(Engine::MariaDb(
            MySqlPoolOptions::new()
                .max_connections(100)
                .connect(&dsn)
                .await?,
        ));
    }
    let mut output = Output {
        captured_at: chrono::Utc::now().to_rfc3339(),
        source: args.source_snapshot.display().to_string(),
        measurements: Vec::new(),
    };
    for engine in engines {
        let count = engine.media_count().await?;
        for trial in 0..args.repetitions {
            let mut workloads = WORKLOADS.to_vec();
            let len = workloads.len();
            workloads.rotate_left(trial as usize % len);
            if trial % 2 == 1 {
                workloads.reverse();
            }
            for workload in workloads {
                for &users in &args.users {
                    eprintln!(
                        "[{}] trial={} users={} workload={}",
                        engine.name(),
                        trial,
                        users,
                        workload
                    );
                    output.measurements.push(
                        measure(
                            &engine,
                            count,
                            workload,
                            &parameters[&workload],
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

async fn load_parameters(pool: &SqlitePool) -> Result<BTreeMap<Workload, Vec<Parameter>>> {
    let mut map: BTreeMap<Workload, Vec<Parameter>> = BTreeMap::new();
    for (workload, sql) in [
        (
            Workload::PointLookup,
            "SELECT lower(hex(id)) FROM media WHERE rowid%1327=0 LIMIT 1000",
        ),
        (
            Workload::RelationNeighbors,
            "SELECT DISTINCT lower(hex(left_media_id)) FROM media_relations WHERE role='actor' LIMIT 1000",
        ),
        (
            Workload::HierarchyChildren,
            "SELECT DISTINCT lower(hex(parent_id)) FROM media WHERE parent_id IS NOT NULL LIMIT 1000",
        ),
        (
            Workload::ContinueWatching,
            "SELECT DISTINCT lower(hex(user_id)) FROM user_media_state LIMIT 1000",
        ),
        (
            Workload::WatchHistory,
            "SELECT DISTINCT lower(hex(user_id)) FROM watch_history LIMIT 1000",
        ),
    ] {
        map.insert(
            workload,
            sqlx::query(sql)
                .fetch_all(pool)
                .await?
                .into_iter()
                .map(|r| Parameter::HexId(r.get(0)))
                .collect(),
        );
    }
    map.insert(
        Workload::LibraryBrowse,
        ["movie", "series", "episode", "track", "album", "tv_channel"]
            .into_iter()
            .map(|v| Parameter::Text(v.into()))
            .collect(),
    );
    for (workload, sql) in [
        (
            Workload::PrefixSearch,
            "SELECT DISTINCT substr(title,1,4) FROM media WHERE length(title)>=4 LIMIT 1000",
        ),
        (
            Workload::TagFilter,
            "SELECT DISTINCT tag FROM media_tags LIMIT 1000",
        ),
        (
            Workload::PopularityTop,
            "SELECT max(period_key) FROM popularity_agg WHERE period='monthly'",
        ),
    ] {
        map.insert(
            workload,
            sqlx::query(sql)
                .fetch_all(pool)
                .await?
                .into_iter()
                .map(|r| Parameter::Text(r.get(0)))
                .collect(),
        );
    }
    for (workload, values) in &map {
        anyhow::ensure!(!values.is_empty(), "no parameters for {workload}");
    }
    Ok(map)
}

#[allow(clippy::too_many_arguments)]
async fn measure(
    engine: &Engine,
    media_records: i64,
    workload: Workload,
    parameters: &[Parameter],
    users: u32,
    trial: u32,
    total_operations: u32,
) -> Measurement {
    let per_user = total_operations.max(users).div_ceil(users);
    let histogram = Arc::new(Mutex::new(
        Histogram::<u64>::new_with_bounds(1, 600_000_000, 3).unwrap(),
    ));
    let errors = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let barrier = Arc::new(Barrier::new(users as usize + 1));
    let tasks: Vec<_> = (0..users)
        .map(|user| {
            let engine = engine.clone();
            let histogram = Arc::clone(&histogram);
            let errors = Arc::clone(&errors);
            let barrier = Arc::clone(&barrier);
            let parameters = parameters.to_vec();
            tokio::spawn(async move {
                for warmup in 0..3 {
                    let _ = engine
                        .execute(
                            workload,
                            &parameters[index(user, warmup, trial, parameters.len())],
                        )
                        .await;
                }
                barrier.wait().await;
                for operation in 0..per_user {
                    let started = Instant::now();
                    match engine
                        .execute(
                            workload,
                            &parameters[index(user, operation, trial, parameters.len())],
                        )
                        .await
                    {
                        Ok(_) => {
                            let _ = histogram
                                .lock()
                                .record(started.elapsed().as_micros().clamp(1, 600_000_000) as u64);
                        }
                        Err(error) => {
                            errors.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            eprintln!("{} {workload}: {error:#}", engine.name());
                        }
                    }
                }
            })
        })
        .collect();
    barrier.wait().await;
    let started = Instant::now();
    for result in join_all(tasks).await {
        if result.is_err() {
            errors.fetch_add(per_user as u64, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let elapsed = started.elapsed();
    let histogram = histogram.lock();
    let error_count = errors.load(std::sync::atomic::Ordering::Relaxed);
    Measurement {
        engine: engine.name().into(),
        media_records,
        workload,
        users,
        trial,
        operations: histogram.len() + error_count,
        elapsed_s: elapsed.as_secs_f64(),
        throughput_ops_s: histogram.len() as f64 / elapsed.as_secs_f64(),
        p50_ms: histogram.value_at_quantile(0.5) as f64 / 1000.0,
        p95_ms: histogram.value_at_quantile(0.95) as f64 / 1000.0,
        p99_ms: histogram.value_at_quantile(0.99) as f64 / 1000.0,
        max_ms: histogram.max() as f64 / 1000.0,
        errors: error_count,
    }
}

fn index(user: u32, operation: u32, trial: u32, length: usize) -> usize {
    (user as usize * 97 + operation as usize * 131 + trial as usize * 53) % length
}

async fn execute_postgres(pool: &PgPool, w: Workload, p: &Parameter) -> Result<usize> {
    let rows=match(w,p){
        (Workload::PointLookup,Parameter::HexId(id))=>sqlx::query("SELECT * FROM media WHERE id=$1::uuid").bind(id).fetch_all(pool).await?.len(),
        (Workload::LibraryBrowse,Parameter::Text(v))=>sqlx::query("SELECT id,title,rating_critic FROM media WHERE kind=$1 AND enabled ORDER BY COALESCE(digital_released_at,released_at,TIMESTAMPTZ '1900-01-01') DESC,id DESC LIMIT 50").bind(v).fetch_all(pool).await?.len(),
        (Workload::PrefixSearch,Parameter::Text(v))=>sqlx::query("SELECT id,title,kind FROM media WHERE lower(title) LIKE lower($1)||'%' ORDER BY lower(title),id LIMIT 50").bind(v).fetch_all(pool).await?.len(),
        (Workload::TagFilter,Parameter::Text(v))=>sqlx::query("SELECT m.id,m.title FROM media m JOIN media_tags t ON t.media_id=m.id WHERE lower(t.tag)=lower($1) ORDER BY m.id LIMIT 50").bind(v).fetch_all(pool).await?.len(),
        (Workload::RelationNeighbors,Parameter::HexId(id))=>sqlx::query("SELECT m.id,m.title,r.weight FROM media_relations r JOIN media m ON m.id=r.right_media_id WHERE r.left_media_id=$1::uuid AND r.role='actor' ORDER BY r.weight,m.id LIMIT 50").bind(id).fetch_all(pool).await?.len(),
        (Workload::HierarchyChildren,Parameter::HexId(id))=>sqlx::query("SELECT id,title,kind FROM media WHERE parent_id=$1::uuid ORDER BY kind DESC,COALESCE(digital_released_at,released_at) DESC,id DESC LIMIT 100").bind(id).fetch_all(pool).await?.len(),
        (Workload::ContinueWatching,Parameter::HexId(id))=>sqlx::query("SELECT m.id,m.title,s.playback_position FROM user_media_state s JOIN media m ON m.id=s.media_id WHERE s.user_id=$1::uuid AND s.playback_position>0 ORDER BY s.last_played_at DESC LIMIT 50").bind(id).fetch_all(pool).await?.len(),
        (Workload::WatchHistory,Parameter::HexId(id))=>sqlx::query("SELECT media_id,position_ticks,completed,created_at FROM watch_history WHERE user_id=$1::uuid AND event_type='playback_stop' ORDER BY created_at DESC LIMIT 100").bind(id).fetch_all(pool).await?.len(),
        (Workload::PopularityTop,Parameter::Text(key))=>sqlx::query("SELECT m.id,m.title,p.average FROM popularity_agg p JOIN media m ON m.id=p.media_id WHERE p.period='monthly' AND p.period_key=$1 AND p.latest ORDER BY p.average DESC,p.media_id DESC LIMIT 100").bind(key).fetch_all(pool).await?.len(),
        _=>anyhow::bail!("invalid {w} parameter"),};
    Ok(rows)
}

async fn execute_mariadb(pool: &MySqlPool, w: Workload, p: &Parameter) -> Result<usize> {
    let rows=match(w,p){
        (Workload::PointLookup,Parameter::HexId(id))=>sqlx::query("SELECT * FROM media WHERE id=UNHEX(?)").bind(id).fetch_all(pool).await?.len(),
        (Workload::LibraryBrowse,Parameter::Text(v))=>sqlx::query("SELECT id,title,rating_critic FROM media WHERE kind=? AND enabled=1 ORDER BY available_at DESC,id DESC LIMIT 50").bind(v).fetch_all(pool).await?.len(),
        (Workload::PrefixSearch,Parameter::Text(v))=>sqlx::query("SELECT id,title,kind FROM media WHERE title_folded LIKE concat(lower(?),'%') ORDER BY title_folded,id LIMIT 50").bind(v).fetch_all(pool).await?.len(),
        (Workload::TagFilter,Parameter::Text(v))=>sqlx::query("SELECT m.id,m.title FROM media m JOIN media_tags t ON t.media_id=m.id WHERE t.tag=? ORDER BY m.id LIMIT 50").bind(v).fetch_all(pool).await?.len(),
        (Workload::RelationNeighbors,Parameter::HexId(id))=>sqlx::query("SELECT m.id,m.title,r.weight FROM media_relations r JOIN media m ON m.id=r.right_media_id WHERE r.left_media_id=UNHEX(?) AND r.role='actor' ORDER BY r.weight,m.id LIMIT 50").bind(id).fetch_all(pool).await?.len(),
        (Workload::HierarchyChildren,Parameter::HexId(id))=>sqlx::query("SELECT id,title,kind FROM media WHERE parent_id=UNHEX(?) ORDER BY kind DESC,available_at DESC,id DESC LIMIT 100").bind(id).fetch_all(pool).await?.len(),
        (Workload::ContinueWatching,Parameter::HexId(id))=>sqlx::query("SELECT m.id,m.title,s.playback_position FROM user_media_state s JOIN media m ON m.id=s.media_id WHERE s.user_id=UNHEX(?) AND s.playback_position>0 ORDER BY s.last_played_at DESC LIMIT 50").bind(id).fetch_all(pool).await?.len(),
        (Workload::WatchHistory,Parameter::HexId(id))=>sqlx::query("SELECT media_id,position_ticks,completed,created_at FROM watch_history WHERE user_id=UNHEX(?) AND event_type='playback_stop' ORDER BY created_at DESC LIMIT 100").bind(id).fetch_all(pool).await?.len(),
        (Workload::PopularityTop,Parameter::Text(key))=>sqlx::query("SELECT m.id,m.title,p.average FROM popularity_agg p JOIN media m ON m.id=p.media_id WHERE p.period='monthly' AND p.period_key=? AND p.latest=1 ORDER BY p.average DESC,p.media_id DESC LIMIT 100").bind(key).fetch_all(pool).await?.len(),
        _=>anyhow::bail!("invalid {w} parameter"),};
    Ok(rows)
}
