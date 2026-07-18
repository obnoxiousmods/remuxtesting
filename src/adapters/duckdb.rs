use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::Result;
use async_trait::async_trait;
use duckdb::{Connection, params};
use fallible_streaming_iterator::FallibleStreamingIterator;
use parking_lot::Mutex;

use super::{DatabaseAdapter, schema};
use crate::model::{Counts, Workload, ordered_hex, user_hex};

pub struct DuckDbAdapter {
    connection: Arc<Mutex<Connection>>,
    records: AtomicU64,
}

impl DuckDbAdapter {
    pub async fn connect(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let connection = Connection::open(path)?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            records: AtomicU64::new(0),
        })
    }
    async fn blocking<T: Send + 'static>(
        &self,
        task: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let conn = Arc::clone(&self.connection);
        tokio::task::spawn_blocking(move || task(&conn.lock())).await?
    }
    fn id(&self, seed: u64) -> Result<String> {
        let n = self.records.load(Ordering::Relaxed);
        anyhow::ensure!(n > 0, "DuckDB dataset is not loaded");
        Ok(ordered_hex(seed % n))
    }
}

#[async_trait]
impl DatabaseAdapter for DuckDbAdapter {
    fn name(&self) -> &'static str {
        "duckdb"
    }
    async fn version(&self) -> Result<String> {
        self.blocking(|c| {
            Ok(format!(
                "DuckDB {}",
                c.query_row("SELECT version()", [], |r| r.get::<_, String>(0))?
            ))
        })
        .await
    }
    async fn reset(&self) -> Result<()> {
        self.blocking(|c| Ok(c.execute_batch(schema("duckdb"))?))
            .await?;
        self.records.store(0, Ordering::Relaxed);
        Ok(())
    }
    async fn load(&self, records: u64, users: u32, _batch_size: u64) -> Result<()> {
        anyhow::ensure!(
            records > 0 && users > 0,
            "records and users must be positive"
        );
        self.blocking(move|c|{let sql=format!(r#"
INSERT INTO users SELECT printf('01%030x',i)::UUID,'user-'||i::VARCHAR,'{{}}'::JSON FROM range({users}) t(i);
INSERT INTO media SELECT printf('%032x',i)::UUID,printf('Media %012d alpha-%03d',i,i%1000),lower(printf('Media %012d alpha-%03d',i,i%1000)),['movie','series','episode','track','album','tv_channel'][i%6+1],CASE WHEN i%100=0 THEN NULL ELSE printf('%032x',i-i%100)::UUID END,CASE WHEN i%10000=0 THEN NULL ELSE printf('%032x',i-i%10000)::UUID END,DATE '2000-01-01'+(i%9490)::INTEGER,CASE WHEN i%3=0 THEN NULL ELSE DATE '2000-01-01'+(i%9490)::INTEGER END,(i%101)/10.0,600+i%10000,i%101<>0,i%997=0,DATE '2000-01-01'+(i%9490)::INTEGER,DATE '2000-01-01'+(i%9490)::INTEGER,'{{"source":"synthetic","version":1}}'::JSON FROM range({records}) t(i);
INSERT INTO media_tags SELECT printf('%032x',i)::UUID,['provider:Netflix','children','drama','comedy','music','documentary'][i%6+1] FROM range(0,{records},5)t(i);
INSERT INTO media_relations SELECT printf('10%030x',i)::UUID,printf('%032x',i-i%20)::UUID,printf('%032x',i)::UUID,i%100,'similar' FROM range(1,{records})t(i) WHERE i%20<>0;
INSERT INTO popularity_agg SELECT printf('%032x',i)::UUID,'all','all',((i*2654435761)%100000)/100.0,true FROM range({records})t(i);
INSERT OR IGNORE INTO user_media_state SELECT printf('01%030x',u)::UUID,printf('%032x',(u*997+m)%{records})::UUID,m%17=0,m%4,CASE WHEN m%3=0 THEN 0 ELSE m*10000000 END,DATE '2026-01-01'+(m%180)::INTEGER,DATE '2026-01-01'+(m%180)::INTEGER FROM range({users})x(u) CROSS JOIN range({state_count})y(m);
INSERT INTO watch_history(user_id,media_id,event_type,position_ticks,completed,created_at) SELECT user_id,media_id,'playback_stop',playback_position,play_count>0,last_played_at FROM user_media_state;
"#,state_count=records.min(1_000));c.execute_batch(&sql)?;Ok(())}).await?;
        self.records.store(records, Ordering::Relaxed);
        Ok(())
    }
    async fn execute(&self, w: Workload, seed: u64, user_index: u32) -> Result<()> {
        let id = self.id(seed)?;
        let user = user_hex(user_index);
        let records = self.records.load(Ordering::Relaxed);
        self.blocking(move|c|{match w{
        Workload::PointLookup=>{c.prepare("SELECT * FROM media WHERE id=?::UUID")?.query(params![id])?.count()?;}
        Workload::LibraryBrowse=>{c.prepare("SELECT id,title,rating_critic FROM media WHERE kind=? AND enabled ORDER BY COALESCE(digital_released_at,released_at,TIMESTAMP '1900-01-01') DESC,id LIMIT 50")?.query(params![["movie","series","episode","track","album","tv_channel"][(seed%6)as usize]])?.count()?;}
        Workload::PrefixSearch=>{let p=format!("media {:09}",(seed%records)/1000);let upper=format!("{p}\u{ffff}");c.prepare("SELECT id,title,kind FROM media WHERE title_folded>=? AND title_folded<? ORDER BY title_folded,id LIMIT 50")?.query(params![p,upper])?.count()?;}
        Workload::TagFilter=>{c.prepare("SELECT m.id,m.title FROM media m JOIN media_tags t ON t.media_id=m.id WHERE lower(t.tag)=lower(?) ORDER BY m.id LIMIT 50")?.query(params![["provider:Netflix","children","drama","comedy","music","documentary"][(seed%6)as usize]])?.count()?;}
        Workload::RelationNeighbors=>{let root=ordered_hex((seed%records)/20*20);c.prepare("SELECT m.id,m.title,r.weight FROM media_relations r JOIN media m ON m.id=r.right_media_id WHERE r.left_media_id=?::UUID AND r.role='similar' ORDER BY r.weight,m.id LIMIT 50")?.query(params![root])?.count()?;}
        Workload::HierarchyChildren=>{let root=ordered_hex((seed%records)/100*100);c.prepare("SELECT id,title,kind FROM media WHERE parent_id=?::UUID ORDER BY kind,COALESCE(digital_released_at,released_at) DESC,id LIMIT 100")?.query(params![root])?.count()?;}
        Workload::ContinueWatching=>{c.prepare("SELECT m.id,m.title,s.playback_position FROM user_media_state s JOIN media m ON m.id=s.media_id WHERE s.user_id=?::UUID AND s.playback_position>0 ORDER BY s.last_played_at DESC LIMIT 50")?.query(params![user])?.count()?;}
        Workload::WatchHistory=>{c.prepare("SELECT media_id,position_ticks,completed,created_at FROM watch_history WHERE user_id=?::UUID AND event_type='playback_stop' ORDER BY created_at DESC LIMIT 100")?.query(params![user])?.count()?;}
        Workload::PopularityTop=>{c.prepare("SELECT m.id,m.title,p.average FROM popularity_agg p JOIN media m ON m.id=p.media_id WHERE p.period='all' AND p.period_key='all' AND p.latest ORDER BY p.average DESC,p.media_id LIMIT 100")?.query([])?.count()?;}
        Workload::StateWrite=>{let tx=c.unchecked_transaction()?;tx.execute("INSERT INTO user_media_state(user_id,media_id,favorite,play_count,playback_position,last_played_at) VALUES(?::UUID,?::UUID,false,0,?,CURRENT_TIMESTAMP) ON CONFLICT(user_id,media_id) DO UPDATE SET playback_position=EXCLUDED.playback_position,last_played_at=EXCLUDED.last_played_at",params![user,id,(seed%10_000)*10_000_000])?;tx.execute("INSERT INTO watch_history(user_id,media_id,event_type,position_ticks,completed,created_at) VALUES(?::UUID,?::UUID,'progress',?,false,CURRENT_TIMESTAMP)",params![user,id,(seed%10_000)*10_000_000])?;tx.commit()?;}
    }Ok(())}).await
    }
    async fn counts(&self) -> Result<Counts> {
        self.blocking(|c|{let values=c.query_row("SELECT (SELECT count(*) FROM media),(SELECT count(*) FROM media_tags),(SELECT count(*) FROM media_relations),(SELECT count(*) FROM user_media_state),(SELECT count(*) FROM watch_history),(SELECT count(*) FROM popularity_agg)",[],|r|Ok((r.get::<_,u64>(0)?,r.get::<_,u64>(1)?,r.get::<_,u64>(2)?,r.get::<_,u64>(3)?,r.get::<_,u64>(4)?,r.get::<_,u64>(5)?)))?;Ok(Counts{media:values.0,tags:values.1,relations:values.2,states:values.3,history:values.4,popularity:values.5})}).await
    }
    async fn storage_bytes(&self) -> Result<Option<u64>> {
        self.blocking(|c| {
            c.execute_batch("CHECKPOINT;")?;
            let (block_size, used_blocks) = c.query_row("PRAGMA database_size", [], |row| {
                Ok((row.get::<_, i64>(2)?, row.get::<_, i64>(4)?))
            })?;
            Ok(Some((block_size * used_blocks) as u64))
        })
        .await
    }
    async fn explain(&self, w: Workload, _records: u64) -> Result<String> {
        if w == Workload::StateWrite {
            return Ok("serialized embedded transaction; inspect adapters/duckdb.rs".into());
        }
        let query = match w {
            Workload::PointLookup => {
                "SELECT * FROM media WHERE id='00000000000000000000000000000001'::UUID"
            }
            Workload::LibraryBrowse => {
                "SELECT id FROM media WHERE kind='movie' AND enabled ORDER BY COALESCE(digital_released_at,released_at) DESC LIMIT 50"
            }
            Workload::PrefixSearch => {
                "SELECT id FROM media WHERE title_folded>='media 000000000' AND title_folded<'media 000000000￿' ORDER BY title_folded,id LIMIT 50"
            }
            Workload::TagFilter => {
                "SELECT m.id FROM media m JOIN media_tags t ON t.media_id=m.id WHERE t.tag='drama' LIMIT 50"
            }
            Workload::RelationNeighbors => {
                "SELECT right_media_id FROM media_relations WHERE left_media_id='00000000000000000000000000000001'::UUID"
            }
            Workload::HierarchyChildren => {
                "SELECT id FROM media WHERE parent_id='00000000000000000000000000000000'::UUID LIMIT 100"
            }
            Workload::ContinueWatching => {
                "SELECT media_id FROM user_media_state WHERE user_id='01000000000000000000000000000000'::UUID AND playback_position>0 ORDER BY last_played_at DESC LIMIT 50"
            }
            Workload::WatchHistory => {
                "SELECT media_id FROM watch_history WHERE user_id='01000000000000000000000000000000'::UUID ORDER BY created_at DESC LIMIT 100"
            }
            Workload::PopularityTop => {
                "SELECT media_id FROM popularity_agg ORDER BY average DESC LIMIT 100"
            }
            Workload::StateWrite => unreachable!(),
        };
        let q = format!("EXPLAIN {query}");
        self.blocking(move |c| {
            let value = c.query_row(&q, [], |r| r.get::<_, String>(1))?;
            Ok(value)
        })
        .await
    }
    async fn optimize(&self) -> Result<()> {
        self.blocking(|c| {
            c.execute_batch("ANALYZE;")?;
            Ok(())
        })
        .await
    }
}
