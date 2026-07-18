mod arango;
#[cfg(feature = "duckdb-engine")]
mod duckdb;
mod mariadb;
mod mongodb;
mod postgres;
mod sqlite;

use std::{path::PathBuf, sync::Arc};

use anyhow::Result;
use async_trait::async_trait;

use crate::model::{Counts, Workload};

pub use arango::{ArangoAdapter, ArangoConfig};
#[cfg(feature = "duckdb-engine")]
pub use duckdb::DuckDbAdapter;
pub use mariadb::MariaDbAdapter;
pub use mongodb::MongoDbAdapter;
pub use postgres::PostgresAdapter;
pub use sqlite::SqliteAdapter;

#[async_trait]
pub trait DatabaseAdapter: Send + Sync {
    fn name(&self) -> &'static str;
    async fn version(&self) -> Result<String>;
    async fn reset(&self) -> Result<()>;
    async fn load(&self, records: u64, users: u32, batch_size: u64) -> Result<()>;
    async fn execute(&self, workload: Workload, seed: u64, user_index: u32) -> Result<u64>;
    async fn counts(&self) -> Result<Counts>;
    async fn storage_bytes(&self) -> Result<Option<u64>>;
    async fn explain(&self, workload: Workload, records: u64) -> Result<String>;
    async fn optimize(&self) -> Result<()>;
}

#[derive(Clone, Debug)]
pub struct AdapterConfig {
    pub postgres_dsn: Option<String>,
    pub mariadb_dsn: Option<String>,
    pub mongodb_uri: Option<String>,
    pub mongodb_database: String,
    pub arango: Option<ArangoConfig>,
    pub sqlite_path: PathBuf,
    pub duckdb_path: PathBuf,
    pub max_connections: u32,
}

pub async fn connect_adapter(
    name: &str,
    config: &AdapterConfig,
) -> Result<Arc<dyn DatabaseAdapter>> {
    match name {
        "sqlite" => Ok(Arc::new(
            SqliteAdapter::connect(&config.sqlite_path, config.max_connections).await?,
        )),
        "postgres" => Ok(Arc::new(
            PostgresAdapter::connect(
                config
                    .postgres_dsn
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("REMUXBENCH_POSTGRES_DSN is required"))?,
                config.max_connections,
            )
            .await?,
        )),
        "mariadb" => Ok(Arc::new(
            MariaDbAdapter::connect(
                config
                    .mariadb_dsn
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("REMUXBENCH_MARIADB_DSN is required"))?,
                config.max_connections,
            )
            .await?,
        )),
        "mongodb" => Ok(Arc::new(
            MongoDbAdapter::connect(
                config
                    .mongodb_uri
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("REMUXBENCH_MONGODB_URI is required"))?,
                &config.mongodb_database,
                config.max_connections,
            )
            .await?,
        )),
        "arangodb" => Ok(Arc::new(ArangoAdapter::connect(
            config
                .arango
                .clone()
                .ok_or_else(|| anyhow::anyhow!("ArangoDB connection variables are required"))?,
        )?)),
        #[cfg(feature = "duckdb-engine")]
        "duckdb" => Ok(Arc::new(DuckDbAdapter::connect(&config.duckdb_path).await?)),
        _ => anyhow::bail!("unknown engine {name}"),
    }
}

pub fn schema(name: &str) -> &'static str {
    match name {
        "sqlite" => include_str!("../../schemas/sqlite.sql"),
        "postgres" => include_str!("../../schemas/postgres.sql"),
        "mariadb" => include_str!("../../schemas/mariadb.sql"),
        "duckdb" => include_str!("../../schemas/duckdb.sql"),
        _ => panic!("unknown schema {name}"),
    }
}
