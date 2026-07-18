use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::{Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::DatabaseAdapter;
use crate::model::{Counts, Workload};

const COLLECTIONS: [(&str, u8); 6] = [
    ("media", 2),
    ("users", 2),
    ("media_relations", 3),
    ("user_media_state", 2),
    ("watch_history", 2),
    ("popularity_agg", 2),
];

#[derive(Clone, Debug)]
pub struct ArangoConfig {
    pub url: String,
    pub database: String,
    pub username: String,
    pub password: String,
}

pub struct ArangoAdapter {
    client: Client,
    config: ArangoConfig,
    records: AtomicU64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CursorResponse {
    #[serde(default)]
    error: bool,
    #[serde(default)]
    error_message: String,
    #[serde(default)]
    result: Vec<Value>,
    #[serde(default)]
    has_more: bool,
    id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CursorRequest<'a> {
    query: &'a str,
    bind_vars: Value,
    batch_size: u64,
    count: bool,
}

impl ArangoAdapter {
    pub fn connect(config: ArangoConfig) -> Result<Self> {
        Ok(Self {
            client: Client::builder().pool_max_idle_per_host(100).build()?,
            config,
            records: AtomicU64::new(0),
        })
    }
    fn endpoint(&self, path: &str) -> String {
        format!(
            "{}/_db/{}{}",
            self.config.url.trim_end_matches('/'),
            self.config.database,
            path
        )
    }
    async fn request(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let mut request = self
            .client
            .request(method, self.endpoint(path))
            .basic_auth(&self.config.username, Some(&self.config.password));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request
            .send()
            .await?
            .error_for_status()
            .with_context(|| format!("ArangoDB request {path}"))?;
        Ok(response.json().await?)
    }
    async fn query(&self, query: &str, bind_vars: Value) -> Result<Vec<Value>> {
        let http_response = self
            .client
            .post(self.endpoint("/_api/cursor"))
            .basic_auth(&self.config.username, Some(&self.config.password))
            .json(&CursorRequest {
                query,
                bind_vars,
                batch_size: 10_000,
                count: false,
            })
            .send()
            .await?;
        let status = http_response.status();
        let body = http_response.bytes().await?;
        let response = serde_json::from_slice::<CursorResponse>(&body).with_context(|| {
            format!(
                "decode ArangoDB cursor response status {status}: {}",
                String::from_utf8_lossy(&body)
            )
        })?;
        anyhow::ensure!(
            status.is_success() && !response.error,
            "ArangoDB AQL error ({status}): {}",
            response.error_message
        );
        anyhow::ensure!(
            !response.has_more,
            "benchmark query unexpectedly exceeded cursor batch (cursor {:?})",
            response.id
        );
        Ok(response.result)
    }
    fn media_key(&self, seed: u64) -> Result<String> {
        let n = self.records.load(Ordering::Relaxed);
        anyhow::ensure!(n > 0, "ArangoDB dataset is not loaded");
        Ok(format!("m{}", seed % n))
    }
    fn aql_for(w: Workload) -> &'static str {
        match w {
            Workload::PointLookup => "RETURN DOCUMENT('media',@key)",
            Workload::LibraryBrowse => {
                "FOR m IN media FILTER m.kind==@kind AND m.enabled==true SORT m.available_at DESC,m._key DESC LIMIT 50 RETURN KEEP(m,'_key','title','rating_critic')"
            }
            Workload::PrefixSearch => {
                "FOR m IN media FILTER m.title_folded>=@prefix AND m.title_folded<CONCAT(@prefix,'￿') SORT m.title_folded,m._key LIMIT 50 RETURN KEEP(m,'_key','title','kind')"
            }
            Workload::TagFilter => {
                "FOR m IN media FILTER @tag IN m.tags SORT m._key LIMIT 50 RETURN KEEP(m,'_key','title')"
            }
            Workload::RelationNeighbors => {
                "FOR r IN media_relations FILTER r._from==CONCAT('media/',@key) AND r.role=='actor' SORT r.weight,r._to LIMIT 50 RETURN {media:DOCUMENT(r._to),weight:r.weight}"
            }
            Workload::HierarchyChildren => {
                "FOR m IN media FILTER m.parent_id==@key SORT m.kind DESC,m.available_at DESC,m._key DESC LIMIT 100 RETURN KEEP(m,'_key','title','kind')"
            }
            Workload::ContinueWatching => {
                "FOR s IN user_media_state FILTER s.user_id==@user AND s.playback_position>0 SORT s.last_played_at DESC LIMIT 50 RETURN {media:DOCUMENT('media',s.media_id),position:s.playback_position}"
            }
            Workload::WatchHistory => {
                "FOR h IN watch_history FILTER h.user_id==@user AND h.event_type=='playback_stop' SORT h.created_at DESC LIMIT 100 RETURN KEEP(h,'media_id','position_ticks','completed','created_at')"
            }
            Workload::PopularityTop => {
                "FOR p IN popularity_agg FILTER p.period=='monthly' AND p.period_key=='latest' AND p.latest==true SORT p.average DESC,p.media_id DESC LIMIT 100 RETURN {media:DOCUMENT('media',p.media_id),average:p.average}"
            }
            Workload::StateWrite => {
                "UPSERT {_key:@state_key} INSERT {_key:@state_key,user_id:@user,media_id:@key,playback_position:@position,last_played_at:DATE_ISO8601(DATE_NOW())} UPDATE {playback_position:@position,last_played_at:DATE_ISO8601(DATE_NOW())} IN user_media_state INSERT {user_id:@user,media_id:@key,event_type:'progress',position_ticks:@position,completed:false,created_at:DATE_ISO8601(DATE_NOW())} INTO watch_history"
            }
        }
    }
    fn binds(&self, w: Workload, seed: u64, user_index: u32) -> Result<Value> {
        let key = self.media_key(seed)?;
        let n = self.records.load(Ordering::Relaxed);
        let kind =
            ["movie", "series", "episode", "track", "album", "tv_channel"][(seed % 6) as usize];
        let tag = [
            "provider:Netflix",
            "children",
            "drama",
            "comedy",
            "music",
            "documentary",
        ][(seed % 6) as usize];
        Ok(match w {
            Workload::PointLookup => json!({"key":key}),
            Workload::RelationNeighbors => json!({"key":format!("m{}",(seed%n)/20*20)}),
            Workload::HierarchyChildren => json!({"key":format!("m{}",(seed%n)/100*100)}),
            Workload::LibraryBrowse => json!({"kind":kind}),
            Workload::PrefixSearch => json!({"prefix":format!("media {:09}",(seed%n)/1000)}),
            Workload::TagFilter => json!({"tag":tag}),
            Workload::ContinueWatching | Workload::WatchHistory => {
                json!({"user":format!("u{user_index}")})
            }
            Workload::PopularityTop => json!({}),
            Workload::StateWrite => json!({
                "key":key,
                "user":format!("u{user_index}"),
                "state_key":format!("s{user_index}-{}",seed%n),
                "position":(seed%10_000)*10_000_000
            }),
        })
    }
}

#[async_trait]
impl DatabaseAdapter for ArangoAdapter {
    fn name(&self) -> &'static str {
        "arangodb"
    }
    async fn version(&self) -> Result<String> {
        let v = self.request(Method::GET, "/_api/version", None).await?;
        Ok(format!(
            "ArangoDB {}",
            v["version"].as_str().unwrap_or("unknown")
        ))
    }
    async fn reset(&self) -> Result<()> {
        for (name, _) in COLLECTIONS.iter().rev() {
            let response = self
                .client
                .delete(self.endpoint(&format!("/_api/collection/{name}")))
                .basic_auth(&self.config.username, Some(&self.config.password))
                .send()
                .await?;
            if !response.status().is_success() && response.status().as_u16() != 404 {
                response.error_for_status()?;
            }
        }
        for (name, kind) in COLLECTIONS {
            self.request(
                Method::POST,
                "/_api/collection",
                Some(json!({"name":name,"type":kind,"waitForSync":false})),
            )
            .await?;
        }
        let indexes: Value =
            serde_json::from_str(include_str!("../../schemas/arango-indexes.json"))?;
        for (name, defs) in indexes.as_object().unwrap() {
            for definition in defs.as_array().unwrap() {
                self.request(
                    Method::POST,
                    &format!("/_api/index?collection={name}"),
                    Some(definition.clone()),
                )
                .await?;
            }
        }
        self.records.store(0, Ordering::Relaxed);
        Ok(())
    }
    async fn load(&self, records: u64, users: u32, batch_size: u64) -> Result<()> {
        anyhow::ensure!(
            records > 0 && users > 0,
            "records and users must be positive"
        );
        self.query("FOR u IN 0..@last INSERT {_key:CONCAT('u',u),username:CONCAT('user-',u),configuration:{}} INTO users",json!({"last":users-1})).await?;
        for start in (0..records).step_by(batch_size as usize) {
            let end = (start + batch_size - 1).min(records - 1);
            let vars = json!({"start":start,"end":end});
            self.query("FOR i IN @start..@end LET released=DATE_ADD('2000-01-01',i%9490,'day') LET number=SUBSTRING(CONCAT('000000000000',TO_STRING(i)),-12) LET suffix=SUBSTRING(CONCAT('000',TO_STRING(i%1000)),-3) LET title=CONCAT('Media ',number,' alpha-',suffix) INSERT {_key:CONCAT('m',i),title,title_folded:LOWER(title),kind:['movie','series','episode','track','album','tv_channel'][i%6],parent_id:i%100==0?null:CONCAT('m',i-i%100),grandparent_id:i%10000==0?null:CONCAT('m',i-i%10000),released_at:released,digital_released_at:i%3==0?null:released,available_at:released,rating_critic:(i%101)/10,runtime:600+i%10000,enabled:i%101!=0,promoted:i%997==0,created_at:released,updated_at:released,payload:{source:'synthetic',version:1},tags:i%5==0?[['provider:Netflix','children','drama','comedy','music','documentary'][i%6]]:[]} INTO media",vars.clone()).await?;
            self.query("FOR i IN @start..@end FILTER i>0 AND i%20!=0 INSERT {_key:CONCAT('r',i),_from:CONCAT('media/m',i-i%20),_to:CONCAT('media/m',i),weight:i%100,role:'actor'} INTO media_relations",vars.clone()).await?;
            self.query("FOR i IN @start..@end INSERT {_key:CONCAT('p',i),media_id:CONCAT('m',i),period:'monthly',period_key:'latest',average:((i*2654435761)%100000)/100,latest:true} INTO popularity_agg",vars).await?;
        }
        let states = records.min(1_000);
        for u in 0..users {
            self.query("FOR m IN 0..@last LET media=(@user*997+m)%@records LET key=CONCAT('s',@user,'-',media) INSERT {_key:key,user_id:CONCAT('u',@user),media_id:CONCAT('m',media),favorite:m%17==0,play_count:m%4,playback_position:m%3==0?0:m*10000000,last_played_at:DATE_ADD('2026-01-01',m%180,'day'),played_at:DATE_ADD('2026-01-01',m%180,'day')} INTO user_media_state INSERT {_key:CONCAT('h',@user,'-',media),user_id:CONCAT('u',@user),media_id:CONCAT('m',media),event_type:'playback_stop',position_ticks:m%3==0?0:m*10000000,completed:m%4>0,created_at:DATE_ADD('2026-01-01',m%180,'day')} INTO watch_history",json!({"user":u,"last":states-1,"records":records})).await?;
        }
        self.records.store(records, Ordering::Relaxed);
        Ok(())
    }
    async fn execute(&self, w: Workload, seed: u64, user_index: u32) -> Result<u64> {
        let result = self
            .query(Self::aql_for(w), self.binds(w, seed, user_index)?)
            .await?;
        Ok(if w == Workload::StateWrite {
            2
        } else {
            result.len() as u64
        })
    }
    async fn counts(&self) -> Result<Counts> {
        let result=self.query("RETURN {media:LENGTH(media),tags:SUM(FOR m IN media RETURN LENGTH(m.tags)),relations:LENGTH(media_relations),states:LENGTH(user_media_state),history:LENGTH(watch_history),popularity:LENGTH(popularity_agg)}",json!({})).await?;
        let v = &result[0];
        Ok(Counts {
            media: v["media"].as_u64().unwrap(),
            tags: v["tags"].as_u64().unwrap(),
            relations: v["relations"].as_u64().unwrap(),
            states: v["states"].as_u64().unwrap(),
            history: v["history"].as_u64().unwrap(),
            popularity: v["popularity"].as_u64().unwrap(),
        })
    }
    async fn storage_bytes(&self) -> Result<Option<u64>> {
        let mut total = 0;
        for (name, _) in COLLECTIONS {
            let v = self
                .request(
                    Method::GET,
                    &format!("/_api/collection/{name}/figures"),
                    None,
                )
                .await?;
            total += v
                .pointer("/figures/documentsSize")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                + v.pointer("/figures/indexes/size")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
        }
        Ok(Some(total))
    }
    async fn explain(&self, w: Workload, _records: u64) -> Result<String> {
        if w == Workload::StateWrite {
            return Ok("AQL UPSERT plus append; inspect adapters/arango.rs and schemas/arango-indexes.json".into());
        }
        let body = json!({"query":Self::aql_for(w),"bindVars":self.binds(w,1,0)?});
        let v = self
            .request(Method::POST, "/_api/explain", Some(body))
            .await?;
        Ok(serde_json::to_string_pretty(&v)?)
    }
    async fn optimize(&self) -> Result<()> {
        Ok(())
    }
}
