use std::{
    str::FromStr,
    sync::atomic::{AtomicU64, Ordering},
};

use anyhow::{Context, Result};
use async_trait::async_trait;
use sqlx::{
    PgPool, Row,
    postgres::{PgPoolOptions, PgRow},
};
use uuid::Uuid;

use super::{DatabaseAdapter, schema};
use crate::model::{Counts, Workload, ordered_hex, user_hex};

pub struct PostgresAdapter {
    pool: PgPool,
    records: AtomicU64,
}

impl PostgresAdapter {
    pub async fn connect(dsn: &str, max_connections: u32) -> Result<Self> {
        let pool = PgPoolOptions::new()
            .min_connections(1)
            .max_connections(max_connections)
            .connect(dsn)
            .await
            .context("connect to PostgreSQL")?;
        Ok(Self {
            pool,
            records: AtomicU64::new(0),
        })
    }

    fn media_id(&self, seed: u64) -> Result<Uuid> {
        let records = self.records.load(Ordering::Relaxed);
        anyhow::ensure!(records > 0, "PostgreSQL dataset is not loaded");
        Ok(Uuid::from_str(&ordered_hex(seed % records))?)
    }

    fn user_id(user_index: u32) -> Result<Uuid> {
        Ok(Uuid::from_str(&user_hex(user_index))?)
    }

    async fn fetch(
        &self,
        query: sqlx::query::Query<'_, sqlx::Postgres, sqlx::postgres::PgArguments>,
    ) -> Result<Vec<PgRow>> {
        Ok(query.fetch_all(&self.pool).await?)
    }
}

#[async_trait]
impl DatabaseAdapter for PostgresAdapter {
    fn name(&self) -> &'static str {
        "postgres"
    }

    async fn version(&self) -> Result<String> {
        Ok(sqlx::query_scalar::<_, String>("SELECT version()")
            .fetch_one(&self.pool)
            .await?)
    }

    async fn reset(&self) -> Result<()> {
        sqlx::raw_sql(schema("postgres"))
            .execute(&self.pool)
            .await?;
        self.records.store(0, Ordering::Relaxed);
        Ok(())
    }

    async fn load(&self, records: u64, users: u32, _batch_size: u64) -> Result<()> {
        anyhow::ensure!(records > 0, "records must be positive");
        let sql = format!(
            r#"
INSERT INTO users (id, username, configuration)
SELECT ('01' || lpad(to_hex(i), 30, '0'))::uuid, 'user-' || i, '{{}}'::jsonb
FROM generate_series(0, {users_minus_one}) i;

INSERT INTO media (id,title,kind,parent_id,grandparent_id,released_at,digital_released_at,
 rating_critic,runtime,enabled,promoted,created_at,updated_at,payload)
SELECT lpad(to_hex(i),32,'0')::uuid,
       'Media ' || lpad(i::text,12,'0') || ' alpha-' || lpad((i%1000)::text,3,'0'),
       (ARRAY['movie','series','episode','track','album','tv_channel'])[(i%6)+1],
       CASE WHEN i%100=0 THEN NULL ELSE lpad(to_hex(i-i%100),32,'0')::uuid END,
       CASE WHEN i%10000=0 THEN NULL ELSE lpad(to_hex(i-i%10000),32,'0')::uuid END,
       TIMESTAMPTZ '2000-01-01' + (i%9490) * INTERVAL '1 day',
       CASE WHEN i%3=0 THEN NULL ELSE TIMESTAMPTZ '2000-01-01' + (i%9490) * INTERVAL '1 day' END,
       (i%101)::real/10.0, 600+(i%10000)::int, i%101<>0, i%997=0,
       TIMESTAMPTZ '2000-01-01' + (i%9490) * INTERVAL '1 day',
       TIMESTAMPTZ '2000-01-01' + (i%9490) * INTERVAL '1 day',
       '{{"source":"synthetic","version":1}}'::jsonb
FROM generate_series(0, {records_minus_one}) i;

INSERT INTO media_tags(media_id,tag)
SELECT lpad(to_hex(i),32,'0')::uuid,
       (ARRAY['provider:Netflix','children','drama','comedy','music','documentary'])[(i%6)+1]
FROM generate_series(0, {records_minus_one}, 5) i;

INSERT INTO media_relations(relation_id,left_media_id,right_media_id,weight,role)
SELECT ('10'||lpad(to_hex(i),30,'0'))::uuid, lpad(to_hex(i-i%20),32,'0')::uuid,
       lpad(to_hex(i),32,'0')::uuid, (i%100)::int, 'actor'
FROM generate_series(1, {records_minus_one}) i WHERE i%20<>0;

INSERT INTO popularity_agg(media_id,period,period_key,average,latest)
SELECT lpad(to_hex(i),32,'0')::uuid, 'monthly', 'latest', ((i*2654435761)%100000)::float8/100.0, true
FROM generate_series(0, {records_minus_one}) i;

INSERT INTO user_media_state(user_id,media_id,favorite,play_count,playback_position,last_played_at,played_at)
SELECT ('01'||lpad(to_hex(u),30,'0'))::uuid,
       lpad(to_hex((u*997+m)%{records}),32,'0')::uuid,
       m%17=0, (m%4)::int, CASE WHEN m%3=0 THEN 0 ELSE m::bigint*10000000 END,
       TIMESTAMPTZ '2026-01-01' + (m%180)*INTERVAL '1 day',
       TIMESTAMPTZ '2026-01-01' + (m%180)*INTERVAL '1 day'
FROM generate_series(0, {users_minus_one}) u
CROSS JOIN generate_series(0, {state_minus_one}) m
ON CONFLICT DO NOTHING;

INSERT INTO watch_history(user_id,media_id,event_type,position_ticks,completed,created_at)
SELECT user_id, media_id, 'playback_stop', playback_position, play_count>0, last_played_at
FROM user_media_state;
"#,
            records = records,
            records_minus_one = records - 1,
            users_minus_one = users.saturating_sub(1),
            state_minus_one = records.min(1_000).saturating_sub(1),
        );
        sqlx::raw_sql(&sql).execute(&self.pool).await?;
        self.records.store(records, Ordering::Relaxed);
        Ok(())
    }

    async fn execute(&self, workload: Workload, seed: u64, user_index: u32) -> Result<u64> {
        let id = self.media_id(seed)?;
        let user = Self::user_id(user_index)?;
        match workload {
            Workload::PointLookup => {
                Ok(self
                    .fetch(sqlx::query("SELECT * FROM media WHERE id=$1").bind(id))
                    .await?
                    .len() as u64)
            }
            Workload::LibraryBrowse => {
                Ok(self.fetch(sqlx::query("SELECT id,title,rating_critic FROM media WHERE kind=$1 AND enabled ORDER BY COALESCE(digital_released_at,released_at,TIMESTAMPTZ '1900-01-01') DESC,id DESC LIMIT 50").bind(["movie","series","episode","track","album","tv_channel"][(seed%6) as usize])).await?.len() as u64)
            }
            Workload::PrefixSearch => {
                let prefix = format!(
                    "media {:09}%",
                    (seed % self.records.load(Ordering::Relaxed)) / 1000
                );
                Ok(self.fetch(sqlx::query("SELECT id,title,kind FROM media WHERE lower(title) LIKE $1 ORDER BY lower(title),id LIMIT 50").bind(prefix)).await?.len() as u64)
            }
            Workload::TagFilter => {
                Ok(self.fetch(sqlx::query("SELECT m.id,m.title FROM media m JOIN media_tags t ON t.media_id=m.id WHERE lower(t.tag)=lower($1) ORDER BY m.id LIMIT 50").bind(["provider:Netflix","children","drama","comedy","music","documentary"][(seed%6) as usize])).await?.len() as u64)
            }
            Workload::RelationNeighbors => {
                let root = Uuid::from_str(&ordered_hex(
                    (seed % self.records.load(Ordering::Relaxed)) / 20 * 20,
                ))?;
                Ok(self.fetch(sqlx::query("SELECT m.id,m.title,r.weight FROM media_relations r JOIN media m ON m.id=r.right_media_id WHERE r.left_media_id=$1 AND r.role='actor' ORDER BY r.weight,m.id LIMIT 50").bind(root)).await?.len() as u64)
            }
            Workload::HierarchyChildren => {
                let root = Uuid::from_str(&ordered_hex(
                    (seed % self.records.load(Ordering::Relaxed)) / 100 * 100,
                ))?;
                Ok(self.fetch(sqlx::query("SELECT id,title,kind FROM media WHERE parent_id=$1 ORDER BY kind DESC,COALESCE(digital_released_at,released_at) DESC,id DESC LIMIT 100").bind(root)).await?.len() as u64)
            }
            Workload::ContinueWatching => {
                Ok(self.fetch(sqlx::query("SELECT m.id,m.title,s.playback_position FROM user_media_state s JOIN media m ON m.id=s.media_id WHERE s.user_id=$1 AND s.playback_position>0 ORDER BY s.last_played_at DESC LIMIT 50").bind(user)).await?.len() as u64)
            }
            Workload::WatchHistory => {
                Ok(self.fetch(sqlx::query("SELECT media_id,position_ticks,completed,created_at FROM watch_history WHERE user_id=$1 AND event_type='playback_stop' ORDER BY created_at DESC LIMIT 100").bind(user)).await?.len() as u64)
            }
            Workload::PopularityTop => {
                Ok(self.fetch(sqlx::query("SELECT m.id,m.title,p.average FROM popularity_agg p JOIN media m ON m.id=p.media_id WHERE p.period='monthly' AND p.period_key='latest' AND p.latest ORDER BY p.average DESC,p.media_id DESC LIMIT 100")).await?.len() as u64)
            }
            Workload::StateWrite => {
                let mut tx = self.pool.begin().await?;
                let state = sqlx::query("INSERT INTO user_media_state(user_id,media_id,playback_position,last_played_at) VALUES($1,$2,$3,CURRENT_TIMESTAMP) ON CONFLICT(user_id,media_id) DO UPDATE SET playback_position=EXCLUDED.playback_position,last_played_at=EXCLUDED.last_played_at")
                    .bind(user).bind(id).bind(((seed%10_000)*10_000_000) as i64).execute(&mut *tx).await?.rows_affected();
                let history = sqlx::query("INSERT INTO watch_history(user_id,media_id,event_type,position_ticks,created_at) VALUES($1,$2,'progress',$3,CURRENT_TIMESTAMP)")
                    .bind(user).bind(id).bind(((seed%10_000)*10_000_000) as i64).execute(&mut *tx).await?.rows_affected();
                tx.commit().await?;
                Ok(state + history)
            }
        }
    }

    async fn counts(&self) -> Result<Counts> {
        let row = sqlx::query("SELECT (SELECT count(*) FROM media),(SELECT count(*) FROM media_tags),(SELECT count(*) FROM media_relations),(SELECT count(*) FROM user_media_state),(SELECT count(*) FROM watch_history),(SELECT count(*) FROM popularity_agg)").fetch_one(&self.pool).await?;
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
        Ok(Some(
            sqlx::query_scalar::<_, i64>("SELECT pg_database_size(current_database())")
                .fetch_one(&self.pool)
                .await? as u64,
        ))
    }

    async fn explain(&self, workload: Workload, _records: u64) -> Result<String> {
        let sql = match workload {
            Workload::PointLookup => {
                "EXPLAIN (FORMAT JSON) SELECT * FROM media WHERE id='00000000-0000-0000-0000-000000000001'"
            }
            Workload::LibraryBrowse => {
                "EXPLAIN (FORMAT JSON) SELECT id,title,rating_critic FROM media WHERE kind='movie' AND enabled ORDER BY COALESCE(digital_released_at,released_at,TIMESTAMPTZ '1900-01-01') DESC,id DESC LIMIT 50"
            }
            Workload::PrefixSearch => {
                "EXPLAIN (FORMAT JSON) SELECT id,title FROM media WHERE lower(title) LIKE 'media 000000000%' ORDER BY lower(title),id LIMIT 50"
            }
            Workload::TagFilter => {
                "EXPLAIN (FORMAT JSON) SELECT m.id FROM media m JOIN media_tags t ON t.media_id=m.id WHERE lower(t.tag)='drama' LIMIT 50"
            }
            Workload::RelationNeighbors => {
                "EXPLAIN (FORMAT JSON) SELECT m.id FROM media_relations r JOIN media m ON m.id=r.right_media_id WHERE r.left_media_id='00000000-0000-0000-0000-000000000001' AND r.role='actor' LIMIT 50"
            }
            Workload::HierarchyChildren => {
                "EXPLAIN (FORMAT JSON) SELECT id FROM media WHERE parent_id='00000000-0000-0000-0000-000000000000' ORDER BY kind DESC,COALESCE(digital_released_at,released_at) DESC,id DESC LIMIT 100"
            }
            Workload::ContinueWatching => {
                "EXPLAIN (FORMAT JSON) SELECT media_id FROM user_media_state WHERE user_id='01000000-0000-0000-0000-000000000000' AND playback_position>0 ORDER BY last_played_at DESC LIMIT 50"
            }
            Workload::WatchHistory => {
                "EXPLAIN (FORMAT JSON) SELECT media_id FROM watch_history WHERE user_id='01000000-0000-0000-0000-000000000000' AND event_type='playback_stop' ORDER BY created_at DESC LIMIT 100"
            }
            Workload::PopularityTop => {
                "EXPLAIN (FORMAT JSON) SELECT media_id FROM popularity_agg WHERE period='monthly' AND period_key='latest' AND latest ORDER BY average DESC,media_id DESC LIMIT 100"
            }
            Workload::StateWrite => {
                return Ok(
                    "transactional upsert + append; inspect write indexes in schemas/postgres.sql"
                        .into(),
                );
            }
        };
        let value: serde_json::Value = sqlx::query_scalar(sql).fetch_one(&self.pool).await?;
        Ok(serde_json::to_string_pretty(&value)?)
    }

    async fn optimize(&self) -> Result<()> {
        sqlx::raw_sql("ANALYZE media; ANALYZE media_tags; ANALYZE media_relations; ANALYZE user_media_state; ANALYZE watch_history; ANALYZE popularity_agg;").execute(&self.pool).await?;
        Ok(())
    }
}
