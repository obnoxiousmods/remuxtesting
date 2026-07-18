use std::{collections::HashSet, path::PathBuf};

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use remuxtesting::{
    adapters::{AdapterConfig, ArangoConfig, connect_adapter},
    report,
    runner::{MatrixOptions, read_run, run_matrix, write_run},
};

#[derive(Debug, Parser)]
#[command(
    version,
    about = "Cross-DBMS benchmark harness for Remux media workloads"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Reset dedicated benchmark databases and execute the complete measured matrix.
    Matrix(Box<MatrixArgs>),
    /// Generate the scored Markdown report and billion-row projections from raw JSON.
    Report(ReportArgs),
    /// Merge independently measured engine runs with identical matrix settings.
    Merge(MergeArgs),
}

#[derive(Debug, Args)]
struct MatrixArgs {
    #[arg(
        long,
        value_delimiter = ',',
        default_value = "sqlite,postgres,mariadb,mongodb,arangodb,duckdb"
    )]
    engines: Vec<String>,
    #[arg(long, value_delimiter = ',', default_value = "10,1000,10000,1000000")]
    scales: Vec<u64>,
    #[arg(long, value_delimiter = ',', default_value = "1,10,100")]
    users: Vec<u32>,
    #[arg(long, default_value_t = 20)]
    operations_per_user: u32,
    #[arg(long, default_value_t = 1)]
    warmup_operations: u32,
    #[arg(long, default_value_t = 3)]
    repetitions: u32,
    #[arg(long, default_value_t = 100)]
    seed_users: u32,
    #[arg(long, default_value_t = 10_000)]
    batch_size: u64,
    #[arg(long, default_value_t = 128)]
    max_connections: u32,
    #[arg(long, default_value = "results/raw/latest.json")]
    output: PathBuf,
    #[arg(long, env = "REMUXBENCH_POSTGRES_DSN")]
    postgres_dsn: Option<String>,
    #[arg(long, env = "REMUXBENCH_MARIADB_DSN")]
    mariadb_dsn: Option<String>,
    #[arg(long, env = "REMUXBENCH_MONGODB_URI")]
    mongodb_uri: Option<String>,
    #[arg(
        long,
        env = "REMUXBENCH_MONGODB_DATABASE",
        default_value = "remuxbench"
    )]
    mongodb_database: String,
    #[arg(long, env = "REMUXBENCH_ARANGO_URL")]
    arango_url: Option<String>,
    #[arg(long, env = "REMUXBENCH_ARANGO_DATABASE")]
    arango_database: Option<String>,
    #[arg(long, env = "REMUXBENCH_ARANGO_USERNAME")]
    arango_username: Option<String>,
    #[arg(long, env = "REMUXBENCH_ARANGO_PASSWORD")]
    arango_password: Option<String>,
    #[arg(
        long,
        env = "REMUXBENCH_SQLITE_PATH",
        default_value = ".runtime/remuxbench.sqlite3"
    )]
    sqlite_path: PathBuf,
    #[arg(
        long,
        env = "REMUXBENCH_DUCKDB_PATH",
        default_value = ".runtime/remuxbench.duckdb"
    )]
    duckdb_path: PathBuf,
}

#[derive(Debug, Args)]
struct ReportArgs {
    #[arg(long, default_value = "results/raw/latest.json")]
    input: PathBuf,
    #[arg(long, default_value = "reports/RESULTS.md")]
    output: PathBuf,
}

#[derive(Debug, Args)]
struct MergeArgs {
    #[arg(long, value_delimiter = ',', required = true, num_args = 2..)]
    inputs: Vec<PathBuf>,
    #[arg(long, default_value = "results/raw/latest.json")]
    output: PathBuf,
}

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Matrix(args) => matrix(*args).await,
        Command::Report(args) => make_report(args).await,
        Command::Merge(args) => merge(args).await,
    }
}

async fn matrix(args: MatrixArgs) -> Result<()> {
    anyhow::ensure!(
        !args.engines.is_empty() && !args.scales.is_empty() && !args.users.is_empty(),
        "engines, scales, and users cannot be empty"
    );
    anyhow::ensure!(
        args.scales.iter().all(|n| *n > 0 && *n <= 1_000_000),
        "measured scales are limited to 1..=1,000,000; use report projections for one billion"
    );
    anyhow::ensure!(
        args.users.iter().all(|n| *n > 0 && *n <= 100),
        "concurrency must be 1..=100"
    );
    anyhow::ensure!(args.repetitions > 0, "repetitions must be at least one");
    let arango = match (
        args.arango_url,
        args.arango_database,
        args.arango_username,
        args.arango_password,
    ) {
        (Some(url), Some(database), Some(username), Some(password)) => Some(ArangoConfig {
            url,
            database,
            username,
            password,
        }),
        (None, None, None, None) => None,
        _ => anyhow::bail!("all four ArangoDB variables must be supplied together"),
    };
    let config = AdapterConfig {
        postgres_dsn: args.postgres_dsn,
        mariadb_dsn: args.mariadb_dsn,
        mongodb_uri: args.mongodb_uri,
        mongodb_database: args.mongodb_database,
        arango,
        sqlite_path: args.sqlite_path,
        duckdb_path: args.duckdb_path,
        max_connections: args.max_connections,
    };
    let mut adapters = Vec::new();
    for engine in &args.engines {
        adapters.push(
            connect_adapter(engine, &config)
                .await
                .with_context(|| format!("connect {engine}"))?,
        );
    }
    let run = run_matrix(
        adapters,
        MatrixOptions {
            record_scales: args.scales,
            user_concurrency: args.users,
            operations_per_user: args.operations_per_user,
            warmup_operations: args.warmup_operations,
            repetitions: args.repetitions,
            seed_users: args.seed_users,
            batch_size: args.batch_size,
        },
    )
    .await?;
    write_run(&args.output, &run).await?;
    println!("wrote {}", args.output.display());
    Ok(())
}

async fn make_report(args: ReportArgs) -> Result<()> {
    let run = read_run(&args.input).await?;
    let markdown = report::generate(&run)?;
    if let Some(parent) = args.output.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(&args.output, markdown).await?;
    println!("wrote {}", args.output.display());
    Ok(())
}

async fn merge(args: MergeArgs) -> Result<()> {
    let mut inputs = args.inputs.into_iter();
    let first = inputs.next().expect("clap requires two inputs");
    let mut merged = read_run(&first).await?;
    for path in inputs {
        let mut run = read_run(&path).await?;
        anyhow::ensure!(
            run.configuration.record_scales == merged.configuration.record_scales
                && run.configuration.user_concurrency == merged.configuration.user_concurrency
                && run.configuration.operations_per_user
                    == merged.configuration.operations_per_user
                && run.configuration.warmup_operations == merged.configuration.warmup_operations
                && run.configuration.repetitions == merged.configuration.repetitions
                && run.configuration.seed_users == merged.configuration.seed_users,
            "matrix configuration differs in {}",
            path.display()
        );
        let replacements: HashSet<&str> = run
            .configuration
            .engines
            .iter()
            .map(String::as_str)
            .collect();
        merged
            .configuration
            .engines
            .retain(|engine| !replacements.contains(engine.as_str()));
        merged
            .loads
            .retain(|item| !replacements.contains(item.engine.as_str()));
        merged
            .measurements
            .retain(|item| !replacements.contains(item.engine.as_str()));
        merged
            .validations
            .retain(|item| !replacements.contains(item.engine.as_str()));
        merged
            .plans
            .retain(|item| !replacements.contains(item.engine.as_str()));
        merged
            .configuration
            .engines
            .append(&mut run.configuration.engines);
        merged.loads.append(&mut run.loads);
        merged.measurements.append(&mut run.measurements);
        merged.validations.append(&mut run.validations);
        merged.plans.append(&mut run.plans);
        merged.warnings.append(&mut run.warnings);
    }
    merged.configuration.engines.sort();
    merged.configuration.engines.dedup();
    merged.warnings.sort();
    merged.warnings.dedup();
    write_run(&args.output, &merged).await?;
    println!("wrote {}", args.output.display());
    Ok(())
}
