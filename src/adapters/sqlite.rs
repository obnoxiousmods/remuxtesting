use std::{
    path::Path,
    str::FromStr,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use anyhow::{Context, Result};
use async_trait::async_trait;
use sqlx::{
    Row, SqlitePool,
    sqlite::{
        SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteRow, SqliteSynchronous,
    },
};

use super::{DatabaseAdapter, schema};
use crate::model::{Counts, Workload, ordered_hex, user_hex};

pub struct SqliteAdapter {
    pool: SqlitePool,
    records: AtomicU64,
}

impl SqliteAdapter {
    pub async fn connect(path: &Path, max_connections: u32) -> Result<Self> {
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let options = SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display()))?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(30))
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(max_connections)
            .after_connect(|connection, _| {
                Box::pin(async move {
                    // SQLite page caches are per connection. 16 MiB × the 128-connection
                    // benchmark ceiling keeps the aggregate ceiling near the 2 GiB server caches.
                    sqlx::query("PRAGMA cache_size=-16384")
                        .execute(&mut *connection)
                        .await?;
                    sqlx::query("PRAGMA temp_store=MEMORY")
                        .execute(&mut *connection)
                        .await?;
                    sqlx::query("PRAGMA mmap_size=2147483648")
                        .execute(&mut *connection)
                        .await?;
                    Ok(())
                })
            })
            .connect_with(options)
            .await
            .context("connect to SQLite")?;
        Ok(Self {
            pool,
            records: AtomicU64::new(0),
        })
    }

    fn id(&self, seed: u64) -> Result<String> {
        let records = self.records.load(Ordering::Relaxed);
        anyhow::ensure!(records > 0, "SQLite dataset is not loaded");
        Ok(ordered_hex(seed % records))
    }

    async fn fetch<'a>(
        &self,
        query: sqlx::query::Query<'a, sqlx::Sqlite, sqlx::sqlite::SqliteArguments<'a>>,
    ) -> Result<Vec<SqliteRow>> {
        Ok(query.fetch_all(&self.pool).await?)
    }
}

#[async_trait]
impl DatabaseAdapter for SqliteAdapter {
    fn name(&self) -> &'static str {
        "sqlite"
    }

    async fn version(&self) -> Result<String> {
        Ok(format!(
            "SQLite {}",
            sqlx::query_scalar::<_, String>("SELECT sqlite_version()")
                .fetch_one(&self.pool)
                .await?
        ))
    }

    async fn reset(&self) -> Result<()> {
        sqlx::raw_sql(schema("sqlite")).execute(&self.pool).await?;
        self.records.store(0, Ordering::Relaxed);
        Ok(())
    }

    async fn load(&self, records: u64, users: u32, _batch_size: u64) -> Result<()> {
        anyhow::ensure!(
            records > 0 && users > 0,
            "records and users must be positive"
        );
        let sql = format!(
            r#"
BEGIN IMMEDIATE;
WITH RECURSIVE seq(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM seq WHERE i+1<{users})
INSERT INTO users SELECT printf('01%030x',i), 'user-'||i, '{{}}' FROM seq;

WITH RECURSIVE seq(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM seq WHERE i+1<{records})
INSERT INTO media
SELECT printf('%032x',i), printf('Media %012d alpha-%03d',i,i%1000),
       CASE i%6 WHEN 0 THEN 'movie' WHEN 1 THEN 'series' WHEN 2 THEN 'episode' WHEN 3 THEN 'track' WHEN 4 THEN 'album' ELSE 'tv_channel' END,
       CASE WHEN i%100=0 THEN NULL ELSE printf('%032x',i-i%100) END,
       CASE WHEN i%10000=0 THEN NULL ELSE printf('%032x',i-i%10000) END,
       datetime('2000-01-01',(i%9490)||' days'),
       CASE WHEN i%3=0 THEN NULL ELSE datetime('2000-01-01',(i%9490)||' days') END,
       (i%101)/10.0, 600+i%10000, i%101<>0, i%997=0,
       datetime('2000-01-01',(i%9490)||' days'), datetime('2000-01-01',(i%9490)||' days'),
       '{{"source":"synthetic","version":1}}' FROM seq;

WITH RECURSIVE seq(i) AS (SELECT 0 UNION ALL SELECT i+5 FROM seq WHERE i+5<{records})
INSERT INTO media_tags SELECT printf('%032x',i), CASE i%6 WHEN 0 THEN 'provider:Netflix' WHEN 1 THEN 'children' WHEN 2 THEN 'drama' WHEN 3 THEN 'comedy' WHEN 4 THEN 'music' ELSE 'documentary' END FROM seq;

WITH RECURSIVE seq(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM seq WHERE i+1<{records})
INSERT INTO media_relations SELECT printf('10%030x',i),printf('%032x',i-i%20),printf('%032x',i),i%100,'actor' FROM seq WHERE i<{records} AND i%20<>0;

WITH RECURSIVE seq(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM seq WHERE i+1<{records})
INSERT INTO popularity_agg SELECT printf('%032x',i),'monthly','latest',((i*2654435761)%100000)/100.0,1 FROM seq;

WITH RECURSIVE u(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM u WHERE i+1<{users}),
m(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM m WHERE i+1<{state_count})
INSERT OR IGNORE INTO user_media_state
SELECT printf('01%030x',u.i), printf('%032x',(u.i*997+m.i)%{records}), m.i%17=0,m.i%4,
       CASE WHEN m.i%3=0 THEN 0 ELSE m.i*10000000 END,
       datetime('2026-01-01',(m.i%180)||' days'),datetime('2026-01-01',(m.i%180)||' days') FROM u CROSS JOIN m;

INSERT INTO watch_history(user_id,media_id,event_type,position_ticks,completed,created_at)
SELECT user_id,media_id,'playback_stop',playback_position,play_count>0,last_played_at FROM user_media_state;
COMMIT;
"#,
            state_count = records.min(1_000)
        );
        sqlx::raw_sql(&sql).execute(&self.pool).await?;
        self.records.store(records, Ordering::Relaxed);
        Ok(())
    }

    async fn execute(&self, workload: Workload, seed: u64, user_index: u32) -> Result<u64> {
        let id = self.id(seed)?;
        let user = user_hex(user_index);
        match workload {
            Workload::PointLookup => {
                Ok(self.fetch(sqlx::query("SELECT * FROM media WHERE id=?").bind(id)).await?.len() as u64)
            }
            Workload::LibraryBrowse => {
                Ok(self.fetch(sqlx::query("SELECT id,title,rating_critic FROM media WHERE kind=? AND enabled=1 ORDER BY COALESCE(digital_released_at,released_at,'1900-01-01') DESC,id DESC LIMIT 50").bind(["movie","series","episode","track","album","tv_channel"][(seed%6) as usize])).await?.len() as u64)
            }
            Workload::PrefixSearch => {
                let prefix = format!(
                    "media {:09}",
                    (seed % self.records.load(Ordering::Relaxed)) / 1000
                );
                let upper = format!("{prefix}\u{ffff}");
                Ok(self.fetch(sqlx::query("SELECT id,title,kind FROM media WHERE lower(title)>=? AND lower(title)<? ORDER BY lower(title),id LIMIT 50").bind(prefix).bind(upper)).await?.len() as u64)
            }
            Workload::TagFilter => {
                Ok(self.fetch(sqlx::query("SELECT m.id,m.title FROM media m JOIN media_tags t ON t.media_id=m.id WHERE t.tag=? COLLATE NOCASE ORDER BY m.id LIMIT 50").bind(["provider:Netflix","children","drama","comedy","music","documentary"][(seed%6) as usize])).await?.len() as u64)
            }
            Workload::RelationNeighbors => {
                let root = ordered_hex((seed % self.records.load(Ordering::Relaxed)) / 20 * 20);
                Ok(self.fetch(sqlx::query("SELECT m.id,m.title,r.weight FROM media_relations r JOIN media m ON m.id=r.right_media_id WHERE r.left_media_id=? AND r.role='actor' ORDER BY r.weight,m.id LIMIT 50").bind(root)).await?.len() as u64)
            }
            Workload::HierarchyChildren => {
                let root = ordered_hex((seed % self.records.load(Ordering::Relaxed)) / 100 * 100);
                Ok(self.fetch(sqlx::query("SELECT id,title,kind FROM media WHERE parent_id=? ORDER BY kind DESC,COALESCE(digital_released_at,released_at) DESC,id DESC LIMIT 100").bind(root)).await?.len() as u64)
            }
            Workload::ContinueWatching => {
                Ok(self.fetch(sqlx::query("SELECT m.id,m.title,s.playback_position FROM user_media_state s JOIN media m ON m.id=s.media_id WHERE s.user_id=? AND s.playback_position>0 ORDER BY s.last_played_at DESC LIMIT 50").bind(user)).await?.len() as u64)
            }
            Workload::WatchHistory => {
                Ok(self.fetch(sqlx::query("SELECT media_id,position_ticks,completed,created_at FROM watch_history WHERE user_id=? AND event_type='playback_stop' ORDER BY created_at DESC LIMIT 100").bind(user)).await?.len() as u64)
            }
            Workload::PopularityTop => {
                Ok(self.fetch(sqlx::query("SELECT m.id,m.title,p.average FROM popularity_agg p JOIN media m ON m.id=p.media_id WHERE p.period='monthly' AND p.period_key='latest' AND p.latest=1 ORDER BY p.average DESC,p.media_id DESC LIMIT 100")).await?.len() as u64)
            }
            Workload::StateWrite => {
                let mut tx = self.pool.begin().await?;
                let state = sqlx::query("INSERT INTO user_media_state(user_id,media_id,playback_position,last_played_at) VALUES(?,?,?,CURRENT_TIMESTAMP) ON CONFLICT(user_id,media_id) DO UPDATE SET playback_position=excluded.playback_position,last_played_at=excluded.last_played_at").bind(&user).bind(&id).bind(((seed%10_000)*10_000_000) as i64).execute(&mut *tx).await?.rows_affected();
                let history = sqlx::query("INSERT INTO watch_history(user_id,media_id,event_type,position_ticks,created_at) VALUES(?,?,'progress',?,CURRENT_TIMESTAMP)").bind(user).bind(id).bind(((seed%10_000)*10_000_000) as i64).execute(&mut *tx).await?.rows_affected();
                tx.commit().await?;
                Ok(state + history)
            }
        }
    }

    async fn counts(&self) -> Result<Counts> {
        let row=sqlx::query("SELECT (SELECT count(*) FROM media),(SELECT count(*) FROM media_tags),(SELECT count(*) FROM media_relations),(SELECT count(*) FROM user_media_state),(SELECT count(*) FROM watch_history),(SELECT count(*) FROM popularity_agg)").fetch_one(&self.pool).await?;
        Ok(Counts {
            media: row.get::<i64, _>(0) as u64,
            tags: row.get::<i64, _>(1) as u64,
            relations: row.get::<i64, _>(2) as u64,
            states: row.get::<i64, _>(3) as u64,
            history: row.get::<i64, _>(4) as u64,
            popularity: row.get::<i64, _>(5) as u64,
        })
    }

    async fn storage_bytes(&self) -> Result<Option<u64>> {
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.pool)
            .await?;
        let page_count: i64 = sqlx::query_scalar("PRAGMA page_count")
            .fetch_one(&self.pool)
            .await?;
        let free_pages: i64 = sqlx::query_scalar("PRAGMA freelist_count")
            .fetch_one(&self.pool)
            .await?;
        let page_size: i64 = sqlx::query_scalar("PRAGMA page_size")
            .fetch_one(&self.pool)
            .await?;
        Ok(Some(((page_count - free_pages) * page_size) as u64))
    }

    async fn explain(&self, workload: Workload, _records: u64) -> Result<String> {
        let sql = match workload {
            Workload::PointLookup => {
                "EXPLAIN QUERY PLAN SELECT * FROM media WHERE id='00000000000000000000000000000001'"
            }
            Workload::LibraryBrowse => {
                "EXPLAIN QUERY PLAN SELECT id,title FROM media WHERE kind='movie' AND enabled=1 ORDER BY COALESCE(digital_released_at,released_at,'1900-01-01') DESC,id DESC LIMIT 50"
            }
            Workload::PrefixSearch => {
                "EXPLAIN QUERY PLAN SELECT id FROM media WHERE lower(title)>='media 000000000' AND lower(title)<'media 000000000￿' ORDER BY lower(title),id LIMIT 50"
            }
            Workload::TagFilter => {
                "EXPLAIN QUERY PLAN SELECT m.id FROM media m JOIN media_tags t ON t.media_id=m.id WHERE t.tag='drama' LIMIT 50"
            }
            Workload::RelationNeighbors => {
                "EXPLAIN QUERY PLAN SELECT right_media_id FROM media_relations WHERE left_media_id='00000000000000000000000000000001'"
            }
            Workload::HierarchyChildren => {
                "EXPLAIN QUERY PLAN SELECT id FROM media WHERE parent_id='00000000000000000000000000000000' ORDER BY kind DESC,COALESCE(digital_released_at,released_at) DESC,id DESC LIMIT 100"
            }
            Workload::ContinueWatching => {
                "EXPLAIN QUERY PLAN SELECT media_id FROM user_media_state WHERE user_id='01000000000000000000000000000000' AND playback_position>0 ORDER BY last_played_at DESC LIMIT 50"
            }
            Workload::WatchHistory => {
                "EXPLAIN QUERY PLAN SELECT media_id FROM watch_history WHERE user_id='01000000000000000000000000000000' AND event_type='playback_stop' ORDER BY created_at DESC LIMIT 100"
            }
            Workload::PopularityTop => {
                "EXPLAIN QUERY PLAN SELECT media_id FROM popularity_agg WHERE period='monthly' AND period_key='latest' AND latest=1 ORDER BY average DESC,media_id DESC LIMIT 100"
            }
            Workload::StateWrite => {
                return Ok("transactional upsert + append; inspect schemas/sqlite.sql".into());
            }
        };
        let rows = sqlx::query(sql).fetch_all(&self.pool).await?;
        Ok(rows
            .iter()
            .map(|r| r.get::<String, _>(3))
            .collect::<Vec<_>>()
            .join("\n"))
    }

    async fn optimize(&self) -> Result<()> {
        sqlx::raw_sql("ANALYZE; PRAGMA optimize; PRAGMA wal_checkpoint(PASSIVE);")
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
