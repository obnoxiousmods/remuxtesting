use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use async_trait::async_trait;
use sqlx::{
    MySqlPool, Row,
    mysql::{MySqlPoolOptions, MySqlRow},
};

use super::{DatabaseAdapter, schema};
use crate::model::{Counts, Workload, ordered_hex, user_hex};

pub struct MariaDbAdapter {
    pool: MySqlPool,
    records: AtomicU64,
}

impl MariaDbAdapter {
    pub async fn connect(dsn: &str, max_connections: u32) -> Result<Self> {
        let pool = MySqlPoolOptions::new()
            .min_connections(1)
            .max_connections(max_connections)
            .connect(dsn)
            .await
            .context("connect to MariaDB")?;
        Ok(Self {
            pool,
            records: AtomicU64::new(0),
        })
    }
    fn bytes(hex: &str) -> Result<Vec<u8>> {
        Ok(uuid::Uuid::parse_str(hex)?.as_bytes().to_vec())
    }
    fn id(&self, seed: u64) -> Result<Vec<u8>> {
        let n = self.records.load(Ordering::Relaxed);
        anyhow::ensure!(n > 0, "MariaDB dataset is not loaded");
        Self::bytes(&ordered_hex(seed % n))
    }
    async fn fetch(
        &self,
        q: sqlx::query::Query<'_, sqlx::MySql, sqlx::mysql::MySqlArguments>,
    ) -> Result<Vec<MySqlRow>> {
        Ok(q.fetch_all(&self.pool).await?)
    }
}

#[async_trait]
impl DatabaseAdapter for MariaDbAdapter {
    fn name(&self) -> &'static str {
        "mariadb"
    }
    async fn version(&self) -> Result<String> {
        Ok(format!(
            "MariaDB {}",
            sqlx::query_scalar::<_, String>("SELECT version()")
                .fetch_one(&self.pool)
                .await?
        ))
    }
    async fn reset(&self) -> Result<()> {
        sqlx::raw_sql(schema("mariadb")).execute(&self.pool).await?;
        self.records.store(0, Ordering::Relaxed);
        Ok(())
    }

    async fn load(&self, records: u64, users: u32, _batch_size: u64) -> Result<()> {
        anyhow::ensure!(
            records > 0 && records <= 1_000_000,
            "MariaDB loader supports 1..=1,000,000 measured records"
        );
        anyhow::ensure!(
            users > 0 && users <= 100,
            "MariaDB loader supports 1..=100 seeded users"
        );
        let sql = format!(
            r#"
INSERT INTO users(id,username,configuration)
SELECT UNHEX(CONCAT('01',LPAD(HEX(seq),30,'0'))),CONCAT('user-',seq),'{{}}' FROM seq_0_to_99 WHERE seq<{users};
INSERT INTO media(id,title,kind,parent_id,grandparent_id,released_at,digital_released_at,rating_critic,runtime,enabled,promoted,created_at,updated_at,payload)
SELECT UNHEX(LPAD(HEX(seq),32,'0')),CONCAT('Media ',LPAD(seq,12,'0'),' alpha-',LPAD(seq%1000,3,'0')),
ELT(seq%6+1,'movie','series','episode','track','album','tv_channel'),
IF(seq%100=0,NULL,UNHEX(LPAD(HEX(seq-seq%100),32,'0'))),IF(seq%10000=0,NULL,UNHEX(LPAD(HEX(seq-seq%10000),32,'0'))),
CAST('2000-01-01 00:00:00' AS DATETIME)+INTERVAL (seq%9490) DAY,IF(seq%3=0,NULL,CAST('2000-01-01 00:00:00' AS DATETIME)+INTERVAL (seq%9490) DAY),
(seq%101)/10.0,600+seq%10000,seq%101<>0,seq%997=0,CAST('2000-01-01 00:00:00' AS DATETIME)+INTERVAL (seq%9490) DAY,CAST('2000-01-01 00:00:00' AS DATETIME)+INTERVAL (seq%9490) DAY,'{{"source":"synthetic","version":1}}'
FROM seq_0_to_999999 WHERE seq<{records};
INSERT INTO media_tags SELECT UNHEX(LPAD(HEX(seq),32,'0')),ELT(seq%6+1,'provider:Netflix','children','drama','comedy','music','documentary') FROM seq_0_to_999999 WHERE seq<{records} AND seq%5=0;
INSERT INTO media_relations SELECT UNHEX(CONCAT('10',LPAD(HEX(seq),30,'0'))),UNHEX(LPAD(HEX(seq-seq%20),32,'0')),UNHEX(LPAD(HEX(seq),32,'0')),seq%100,'actor' FROM seq_0_to_999999 WHERE seq>0 AND seq<{records} AND seq%20<>0;
INSERT INTO popularity_agg SELECT UNHEX(LPAD(HEX(seq),32,'0')),'monthly','latest',MOD(seq*2654435761,100000)/100.0,TRUE FROM seq_0_to_999999 WHERE seq<{records};
INSERT IGNORE INTO user_media_state
SELECT UNHEX(CONCAT('01',LPAD(HEX(u.seq),30,'0'))),UNHEX(LPAD(HEX(MOD(u.seq*997+m.seq,{records})),32,'0')),m.seq%17=0,m.seq%4,IF(m.seq%3=0,0,m.seq*10000000),CAST('2026-01-01 00:00:00' AS DATETIME)+INTERVAL (m.seq%180) DAY,CAST('2026-01-01 00:00:00' AS DATETIME)+INTERVAL (m.seq%180) DAY
FROM seq_0_to_99 u CROSS JOIN seq_0_to_999 m WHERE u.seq<{users} AND m.seq<{state_count};
INSERT INTO watch_history(user_id,media_id,event_type,position_ticks,completed,created_at) SELECT user_id,media_id,'playback_stop',playback_position,play_count>0,last_played_at FROM user_media_state;
"#,
            state_count = records.min(1_000)
        );
        sqlx::raw_sql(&sql).execute(&self.pool).await?;
        self.records.store(records, Ordering::Relaxed);
        Ok(())
    }

    async fn execute(&self, w: Workload, seed: u64, user_index: u32) -> Result<u64> {
        let id = self.id(seed)?;
        let user = Self::bytes(&user_hex(user_index))?;
        match w {
            Workload::PointLookup => {
                Ok(self.fetch(sqlx::query("SELECT * FROM media WHERE id=?").bind(id)).await?.len() as u64)
            }
            Workload::LibraryBrowse => {
                Ok(self.fetch(sqlx::query("SELECT id,title,rating_critic FROM media WHERE kind=? AND enabled=1 ORDER BY available_at DESC,id DESC LIMIT 50").bind(["movie","series","episode","track","album","tv_channel"][(seed%6)as usize])).await?.len() as u64)
            }
            Workload::PrefixSearch => {
                let prefix = format!(
                    "media {:09}%",
                    (seed % self.records.load(Ordering::Relaxed)) / 1000
                );
                Ok(self.fetch(sqlx::query("SELECT id,title,kind FROM media WHERE title_folded LIKE ? ORDER BY title_folded,id LIMIT 50").bind(prefix)).await?.len() as u64)
            }
            Workload::TagFilter => {
                Ok(self.fetch(sqlx::query("SELECT m.id,m.title FROM media m JOIN media_tags t ON t.media_id=m.id WHERE t.tag=? ORDER BY m.id LIMIT 50").bind(["provider:Netflix","children","drama","comedy","music","documentary"][(seed%6)as usize])).await?.len() as u64)
            }
            Workload::RelationNeighbors => {
                let root = Self::bytes(&ordered_hex(
                    (seed % self.records.load(Ordering::Relaxed)) / 20 * 20,
                ))?;
                Ok(self.fetch(sqlx::query("SELECT m.id,m.title,r.weight FROM media_relations r JOIN media m ON m.id=r.right_media_id WHERE r.left_media_id=? AND r.role='actor' ORDER BY r.weight,m.id LIMIT 50").bind(root)).await?.len() as u64)
            }
            Workload::HierarchyChildren => {
                let root = Self::bytes(&ordered_hex(
                    (seed % self.records.load(Ordering::Relaxed)) / 100 * 100,
                ))?;
                Ok(self.fetch(sqlx::query("SELECT id,title,kind FROM media WHERE parent_id=? ORDER BY kind DESC,available_at DESC,id DESC LIMIT 100").bind(root)).await?.len() as u64)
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
                let state = sqlx::query("INSERT INTO user_media_state(user_id,media_id,playback_position,last_played_at) VALUES(?,?,?,CURRENT_TIMESTAMP(6)) ON DUPLICATE KEY UPDATE playback_position=VALUES(playback_position),last_played_at=VALUES(last_played_at)").bind(&user).bind(&id).bind((seed%10_000)*10_000_000).execute(&mut *tx).await?.rows_affected();
                let history = sqlx::query("INSERT INTO watch_history(user_id,media_id,event_type,position_ticks,created_at) VALUES(?,?,'progress',?,CURRENT_TIMESTAMP(6))").bind(user).bind(id).bind((seed%10_000)*10_000_000).execute(&mut *tx).await?.rows_affected();
                tx.commit().await?;
                Ok(state.min(1) + history)
            }
        }
    }

    async fn counts(&self) -> Result<Counts> {
        let r=sqlx::query("SELECT (SELECT count(*) FROM media),(SELECT count(*) FROM media_tags),(SELECT count(*) FROM media_relations),(SELECT count(*) FROM user_media_state),(SELECT count(*) FROM watch_history),(SELECT count(*) FROM popularity_agg)").fetch_one(&self.pool).await?;
        Ok(Counts {
            media: r.get::<i64, _>(0) as u64,
            tags: r.get::<i64, _>(1) as u64,
            relations: r.get::<i64, _>(2) as u64,
            states: r.get::<i64, _>(3) as u64,
            history: r.get::<i64, _>(4) as u64,
            popularity: r.get::<i64, _>(5) as u64,
        })
    }
    async fn storage_bytes(&self) -> Result<Option<u64>> {
        let bytes:Option<u64>=sqlx::query_scalar("SELECT CAST(SUM(data_length+index_length) AS UNSIGNED) FROM information_schema.tables WHERE table_schema=DATABASE()").fetch_one(&self.pool).await?;
        Ok(bytes)
    }
    async fn explain(&self, w: Workload, _records: u64) -> Result<String> {
        let sql = match w {
            Workload::PointLookup => {
                "EXPLAIN FORMAT=JSON SELECT * FROM media WHERE id=UNHEX('00000000000000000000000000000001')"
            }
            Workload::LibraryBrowse => {
                "EXPLAIN FORMAT=JSON SELECT id,title FROM media WHERE kind='movie' AND enabled=1 ORDER BY available_at DESC,id DESC LIMIT 50"
            }
            Workload::PrefixSearch => {
                "EXPLAIN FORMAT=JSON SELECT id FROM media WHERE title_folded LIKE 'media 000000000%' ORDER BY title_folded,id LIMIT 50"
            }
            Workload::TagFilter => {
                "EXPLAIN FORMAT=JSON SELECT m.id FROM media m JOIN media_tags t ON t.media_id=m.id WHERE t.tag='drama' LIMIT 50"
            }
            Workload::RelationNeighbors => {
                "EXPLAIN FORMAT=JSON SELECT right_media_id FROM media_relations WHERE left_media_id=UNHEX('00000000000000000000000000000001')"
            }
            Workload::HierarchyChildren => {
                "EXPLAIN FORMAT=JSON SELECT id FROM media WHERE parent_id=UNHEX('00000000000000000000000000000000') ORDER BY kind DESC,available_at DESC,id DESC LIMIT 100"
            }
            Workload::ContinueWatching => {
                "EXPLAIN FORMAT=JSON SELECT media_id FROM user_media_state WHERE user_id=UNHEX('01000000000000000000000000000000') AND playback_position>0 ORDER BY last_played_at DESC LIMIT 50"
            }
            Workload::WatchHistory => {
                "EXPLAIN FORMAT=JSON SELECT media_id FROM watch_history WHERE user_id=UNHEX('01000000000000000000000000000000') AND event_type='playback_stop' ORDER BY created_at DESC LIMIT 100"
            }
            Workload::PopularityTop => {
                "EXPLAIN FORMAT=JSON SELECT media_id FROM popularity_agg WHERE period='monthly' AND period_key='latest' AND latest=1 ORDER BY average DESC,media_id DESC LIMIT 100"
            }
            Workload::StateWrite => {
                return Ok("transactional upsert + append; inspect schemas/mariadb.sql".into());
            }
        };
        Ok(sqlx::query_scalar::<_, String>(sql)
            .fetch_one(&self.pool)
            .await?)
    }
    async fn optimize(&self) -> Result<()> {
        sqlx::raw_sql("ANALYZE TABLE media,media_tags,media_relations,user_media_state,watch_history,popularity_agg;").execute(&self.pool).await?;
        Ok(())
    }
}
