use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use async_trait::async_trait;
use futures::TryStreamExt;
use mongodb::{
    Client, Collection, Database, IndexModel,
    bson::{Binary, Bson, DateTime, Document, doc, spec::BinarySubtype},
    options::{ClientOptions, IndexOptions},
};

use super::DatabaseAdapter;
use crate::model::{Counts, Workload, ordered_hex, relation_hex, user_hex};

const COLLECTIONS: [&str; 6] = [
    "users",
    "media",
    "media_relations",
    "user_media_state",
    "watch_history",
    "popularity_agg",
];

pub struct MongoDbAdapter {
    client: Client,
    database: Database,
    records: AtomicU64,
}

impl MongoDbAdapter {
    pub async fn connect(uri: &str, database: &str, max_connections: u32) -> Result<Self> {
        let mut options = ClientOptions::parse(uri)
            .await
            .context("parse MongoDB connection URI")?;
        options.max_pool_size = Some(max_connections);
        options.min_pool_size = Some(1);
        options.app_name = Some("remuxtesting".into());
        let client = Client::with_options(options)?;
        client
            .database("admin")
            .run_command(doc! { "ping": 1 })
            .await
            .context("connect to MongoDB")?;
        Ok(Self {
            database: client.database(database),
            client,
            records: AtomicU64::new(0),
        })
    }

    fn collection(&self, name: &str) -> Collection<Document> {
        self.database.collection(name)
    }

    fn uuid(value: &str) -> Result<Bson> {
        Ok(Bson::Binary(Binary {
            subtype: BinarySubtype::Uuid,
            bytes: uuid::Uuid::parse_str(value)?.as_bytes().to_vec(),
        }))
    }

    fn media_id(index: u64) -> Result<Bson> {
        Self::uuid(&ordered_hex(index))
    }

    fn user_id(index: u32) -> Result<Bson> {
        Self::uuid(&user_hex(index))
    }

    fn relation_id(index: u64) -> Result<Bson> {
        Self::uuid(&relation_hex(index))
    }

    fn id(&self, seed: u64) -> Result<Bson> {
        let records = self.records.load(Ordering::Relaxed);
        anyhow::ensure!(records > 0, "MongoDB dataset is not loaded");
        Self::media_id(seed % records)
    }

    async fn insert_batches(
        collection: &Collection<Document>,
        mut documents: Vec<Document>,
        batch_size: usize,
    ) -> Result<()> {
        while !documents.is_empty() {
            let tail = if documents.len() > batch_size {
                documents.split_off(batch_size)
            } else {
                Vec::new()
            };
            collection.insert_many(documents).ordered(false).await?;
            documents = tail;
        }
        Ok(())
    }

    async fn create_index(
        &self,
        collection: &str,
        name: &str,
        keys: Document,
        unique: bool,
    ) -> Result<()> {
        self.collection(collection)
            .create_index(
                IndexModel::builder()
                    .keys(keys)
                    .options(
                        IndexOptions::builder()
                            .name(name.to_owned())
                            .unique(unique)
                            .build(),
                    )
                    .build(),
            )
            .await?;
        Ok(())
    }

    async fn count_cursor(mut cursor: mongodb::Cursor<Document>) -> Result<u64> {
        let mut count = 0;
        while cursor.try_next().await?.is_some() {
            count += 1;
        }
        Ok(count)
    }

    fn numeric(document: &Document, key: &str) -> u64 {
        match document.get(key) {
            Some(Bson::Int32(value)) => (*value).max(0) as u64,
            Some(Bson::Int64(value)) => (*value).max(0) as u64,
            Some(Bson::Double(value)) => value.max(0.0) as u64,
            _ => 0,
        }
    }

    fn find_explain(collection: &str, filter: Document, sort: Document, limit: i64) -> Document {
        doc! {
            "explain": {
                "find": collection,
                "filter": filter,
                "sort": sort,
                "limit": limit
            },
            "verbosity": "queryPlanner"
        }
    }

    fn aggregate_explain(collection: &str, pipeline: Vec<Document>) -> Document {
        doc! {
            "explain": {
                "aggregate": collection,
                "pipeline": pipeline,
                "cursor": {}
            },
            "verbosity": "queryPlanner"
        }
    }
}

#[async_trait]
impl DatabaseAdapter for MongoDbAdapter {
    fn name(&self) -> &'static str {
        "mongodb"
    }

    async fn version(&self) -> Result<String> {
        let result = self.database.run_command(doc! { "buildInfo": 1 }).await?;
        Ok(format!(
            "MongoDB {}",
            result.get_str("version").unwrap_or("unknown")
        ))
    }

    async fn reset(&self) -> Result<()> {
        self.database.drop().await?;
        for collection in COLLECTIONS {
            self.database.create_collection(collection).await?;
        }
        self.create_index(
            "users",
            "users_username_unique",
            doc! { "username": 1 },
            true,
        )
        .await?;
        self.create_index(
            "media",
            "media_kind_available",
            doc! { "kind": 1, "enabled": 1, "available_at": -1, "_id": -1 },
            false,
        )
        .await?;
        self.create_index(
            "media",
            "media_title_folded",
            doc! { "title_folded": 1, "_id": 1 },
            false,
        )
        .await?;
        self.create_index("media", "media_tags", doc! { "tags": 1, "_id": 1 }, false)
            .await?;
        self.create_index(
            "media",
            "media_parent_kind_available",
            doc! { "parent_id": 1, "kind": -1, "available_at": -1, "_id": -1 },
            false,
        )
        .await?;
        self.create_index(
            "media_relations",
            "relation_left_role_weight",
            doc! { "left_media_id": 1, "role": 1, "weight": 1, "right_media_id": 1 },
            false,
        )
        .await?;
        self.create_index(
            "media_relations",
            "relation_right_role",
            doc! { "right_media_id": 1, "role": 1, "left_media_id": 1 },
            false,
        )
        .await?;
        self.create_index(
            "user_media_state",
            "state_user_media_unique",
            doc! { "user_id": 1, "media_id": 1 },
            true,
        )
        .await?;
        self.create_index(
            "user_media_state",
            "state_continue",
            doc! { "user_id": 1, "last_played_at": -1, "media_id": 1, "playback_position": 1 },
            false,
        )
        .await?;
        self.create_index(
            "watch_history",
            "history_user_event_created",
            doc! { "user_id": 1, "event_type": 1, "created_at": -1, "media_id": 1 },
            false,
        )
        .await?;
        self.create_index(
            "watch_history",
            "history_media_created",
            doc! { "media_id": 1, "created_at": -1 },
            false,
        )
        .await?;
        self.create_index(
            "popularity_agg",
            "popularity_period_rank",
            doc! { "period": 1, "period_key": 1, "latest": 1, "average": -1, "media_id": -1 },
            false,
        )
        .await?;
        self.records.store(0, Ordering::Relaxed);
        Ok(())
    }

    async fn load(&self, records: u64, users: u32, batch_size: u64) -> Result<()> {
        anyhow::ensure!(
            records > 0 && users > 0,
            "records and users must be positive"
        );
        let batch_size = batch_size.max(1) as usize;
        let users_collection = self.collection("users");
        let mut user_documents = Vec::with_capacity(users as usize);
        for user in 0..users {
            user_documents.push(doc! {
                "_id": Self::user_id(user)?,
                "username": format!("user-{user}"),
                "configuration": {}
            });
        }
        Self::insert_batches(&users_collection, user_documents, batch_size).await?;

        let media = self.collection("media");
        for start in (0..records).step_by(batch_size) {
            let end = (start + batch_size as u64).min(records);
            let mut documents = Vec::with_capacity((end - start) as usize);
            for i in start..end {
                let released =
                    DateTime::from_millis(946_684_800_000 + (i % 9_490) as i64 * 86_400_000);
                let title = format!("Media {i:012} alpha-{:03}", i % 1_000);
                let tag = [
                    "provider:Netflix",
                    "children",
                    "drama",
                    "comedy",
                    "music",
                    "documentary",
                ][(i % 6) as usize];
                documents.push(doc! {
                    "_id": Self::media_id(i)?,
                    "title": &title,
                    "title_folded": title.to_lowercase(),
                    "kind": (["movie","series","episode","track","album","tv_channel"][(i%6) as usize]),
                    "parent_id": if i%100 == 0 { Bson::Null } else { Self::media_id(i-i%100)? },
                    "grandparent_id": if i%10_000 == 0 { Bson::Null } else { Self::media_id(i-i%10_000)? },
                    "released_at": released,
                    "digital_released_at": if i%3 == 0 { Bson::Null } else { Bson::DateTime(released) },
                    "available_at": released,
                    "rating_critic": (i%101) as f64/10.0,
                    "runtime": 600_i64+(i%10_000) as i64,
                    "enabled": i%101 != 0,
                    "promoted": i%997 == 0,
                    "created_at": released,
                    "updated_at": released,
                    "payload": {"source":"synthetic","version":1},
                    "tags": if i%5 == 0 { vec![tag] } else { Vec::<&str>::new() }
                });
            }
            media.insert_many(documents).ordered(false).await?;
        }

        let relations = self.collection("media_relations");
        for start in (1..records).step_by(batch_size) {
            let end = (start + batch_size as u64).min(records);
            let mut documents = Vec::with_capacity((end - start) as usize);
            for i in start..end {
                if i % 20 == 0 {
                    continue;
                }
                documents.push(doc! {
                    "_id": Self::relation_id(i)?,
                    "left_media_id": Self::media_id(i-i%20)?,
                    "right_media_id": Self::media_id(i)?,
                    "weight": (i%100) as i64,
                    "role": "actor"
                });
            }
            if !documents.is_empty() {
                relations.insert_many(documents).ordered(false).await?;
            }
        }

        let popularity = self.collection("popularity_agg");
        for start in (0..records).step_by(batch_size) {
            let end = (start + batch_size as u64).min(records);
            let mut documents = Vec::with_capacity((end - start) as usize);
            for i in start..end {
                documents.push(doc! {
                    "_id": Self::media_id(i)?,
                    "media_id": Self::media_id(i)?,
                    "period": "monthly",
                    "period_key": "latest",
                    "average": ((i*2_654_435_761)%100_000) as f64/100.0,
                    "latest": true
                });
            }
            popularity.insert_many(documents).ordered(false).await?;
        }

        let states = self.collection("user_media_state");
        let history = self.collection("watch_history");
        let state_count = records.min(1_000);
        let mut state_documents = Vec::with_capacity((state_count * users as u64) as usize);
        let mut history_documents = Vec::with_capacity(state_documents.capacity());
        for user in 0..users {
            for m in 0..state_count {
                let media_index = (user as u64 * 997 + m) % records;
                let played =
                    DateTime::from_millis(1_767_225_600_000 + (m % 180) as i64 * 86_400_000);
                state_documents.push(doc! {
                    "user_id": Self::user_id(user)?,
                    "media_id": Self::media_id(media_index)?,
                    "favorite": m%17 == 0,
                    "play_count": (m%4) as i64,
                    "playback_position": if m%3 == 0 {0_i64} else {(m*10_000_000) as i64},
                    "last_played_at": played,
                    "played_at": played
                });
                history_documents.push(doc! {
                    "user_id": Self::user_id(user)?,
                    "media_id": Self::media_id(media_index)?,
                    "event_type": "playback_stop",
                    "position_ticks": if m%3 == 0 {0_i64} else {(m*10_000_000) as i64},
                    "completed": m%4 > 0,
                    "created_at": played
                });
            }
        }
        Self::insert_batches(&states, state_documents, batch_size).await?;
        Self::insert_batches(&history, history_documents, batch_size).await?;
        self.records.store(records, Ordering::Relaxed);
        Ok(())
    }

    async fn execute(&self, workload: Workload, seed: u64, user_index: u32) -> Result<u64> {
        let id = self.id(seed)?;
        let user = Self::user_id(user_index)?;
        let records = self.records.load(Ordering::Relaxed);
        let media = self.collection("media");
        match workload {
            Workload::PointLookup => Ok(media.find_one(doc! { "_id": id }).await?.is_some() as u64),
            Workload::LibraryBrowse => {
                let cursor = media
                    .find(doc! {"kind":(["movie","series","episode","track","album","tv_channel"][(seed%6) as usize]),"enabled":true})
                    .sort(doc! {"available_at":-1,"_id":-1})
                    .projection(doc! {"title":1,"rating_critic":1})
                    .limit(50)
                    .await?;
                Self::count_cursor(cursor).await
            }
            Workload::PrefixSearch => {
                let prefix = format!("media {:09}", (seed % records) / 1_000);
                let upper = format!("{prefix}\u{ffff}");
                let cursor = media
                    .find(doc! {"title_folded":{"$gte":prefix,"$lt":upper}})
                    .sort(doc! {"title_folded":1,"_id":1})
                    .projection(doc! {"title":1,"kind":1})
                    .limit(50)
                    .await?;
                Self::count_cursor(cursor).await
            }
            Workload::TagFilter => {
                let cursor = media
                    .find(doc! {"tags":(["provider:Netflix","children","drama","comedy","music","documentary"][(seed%6) as usize])})
                    .sort(doc! {"_id":1})
                    .projection(doc! {"title":1})
                    .limit(50)
                    .await?;
                Self::count_cursor(cursor).await
            }
            Workload::RelationNeighbors => {
                let root = Self::media_id((seed % records) / 20 * 20)?;
                let cursor = self.collection("media_relations").aggregate(vec![
                    doc! {"$match":{"left_media_id":root,"role":"actor"}},
                    doc! {"$sort":{"weight":1,"right_media_id":1}},
                    doc! {"$limit":50},
                    doc! {"$lookup":{"from":"media","localField":"right_media_id","foreignField":"_id","as":"media"}},
                    doc! {"$project":{"media":1,"weight":1}},
                ]).await?;
                Self::count_cursor(cursor).await
            }
            Workload::HierarchyChildren => {
                let root = Self::media_id((seed % records) / 100 * 100)?;
                let cursor = media
                    .find(doc! {"parent_id":root})
                    .sort(doc! {"kind":-1,"available_at":-1,"_id":-1})
                    .projection(doc! {"title":1,"kind":1})
                    .limit(100)
                    .await?;
                Self::count_cursor(cursor).await
            }
            Workload::ContinueWatching => {
                let cursor = self.collection("user_media_state").aggregate(vec![
                    doc! {"$match":{"user_id":user,"playback_position":{"$gt":0}}},
                    doc! {"$sort":{"last_played_at":-1}},
                    doc! {"$limit":50},
                    doc! {"$lookup":{"from":"media","localField":"media_id","foreignField":"_id","as":"media"}},
                    doc! {"$project":{"media":1,"playback_position":1}},
                ]).await?;
                Self::count_cursor(cursor).await
            }
            Workload::WatchHistory => {
                let cursor = self
                    .collection("watch_history")
                    .find(doc! {"user_id":user,"event_type":"playback_stop"})
                    .sort(doc! {"created_at":-1})
                    .projection(doc! {"media_id":1,"position_ticks":1,"completed":1,"created_at":1})
                    .limit(100)
                    .await?;
                Self::count_cursor(cursor).await
            }
            Workload::PopularityTop => {
                let cursor = self.collection("popularity_agg").aggregate(vec![
                    doc! {"$match":{"period":"monthly","period_key":"latest","latest":true}},
                        doc! {"$sort":{"average":-1,"media_id":-1}},
                    doc! {"$limit":100},
                    doc! {"$lookup":{"from":"media","localField":"media_id","foreignField":"_id","as":"media"}},
                    doc! {"$project":{"media":1,"average":1}},
                ]).await?;
                Self::count_cursor(cursor).await
            }
            Workload::StateWrite => {
                let position = ((seed % 10_000) * 10_000_000) as i64;
                let mut session = self.client.start_session().await?;
                session.start_transaction().await?;
                let state = self.collection("user_media_state")
                    .update_one(
                        doc! {"user_id":&user,"media_id":&id},
                        doc! {"$set":{"playback_position":position,"last_played_at":DateTime::now()}},
                    )
                    .upsert(true)
                    .session(&mut session)
                    .await?;
                self.collection("watch_history")
                    .insert_one(doc! {"user_id":user,"media_id":id,"event_type":"progress","position_ticks":position,"completed":false,"created_at":DateTime::now()})
                    .session(&mut session)
                    .await?;
                session.commit_transaction().await?;
                anyhow::ensure!(
                    state.modified_count + state.upserted_id.is_some() as u64 == 1,
                    "MongoDB state upsert did not affect one document"
                );
                Ok(2)
            }
        }
    }

    async fn counts(&self) -> Result<Counts> {
        let media = self.collection("media");
        Ok(Counts {
            media: media.count_documents(doc! {}).await?,
            tags: media
                .count_documents(doc! {"tags.0":{"$exists":true}})
                .await?,
            relations: self
                .collection("media_relations")
                .count_documents(doc! {})
                .await?,
            states: self
                .collection("user_media_state")
                .count_documents(doc! {})
                .await?,
            history: self
                .collection("watch_history")
                .count_documents(doc! {})
                .await?,
            popularity: self
                .collection("popularity_agg")
                .count_documents(doc! {})
                .await?,
        })
    }

    async fn storage_bytes(&self) -> Result<Option<u64>> {
        let stats = self
            .database
            .run_command(doc! {"dbStats":1,"scale":1})
            .await?;
        Ok(Some(
            Self::numeric(&stats, "storageSize") + Self::numeric(&stats, "indexSize"),
        ))
    }

    async fn explain(&self, workload: Workload, records: u64) -> Result<String> {
        if workload == Workload::StateWrite {
            return Ok(
                "ACID transaction: state upsert plus history append; inspect adapters/mongodb.rs"
                    .into(),
            );
        }
        let id = Self::media_id(1 % records)?;
        let user = Self::user_id(0)?;
        let command = match workload {
            Workload::PointLookup => Self::find_explain("media", doc! {"_id":id}, doc! {}, 1),
            Workload::LibraryBrowse => Self::find_explain(
                "media",
                doc! {"kind":"movie","enabled":true},
                doc! {"available_at":-1,"_id":-1},
                50,
            ),
            Workload::PrefixSearch => Self::find_explain(
                "media",
                doc! {"title_folded":{"$gte":"media 000000000","$lt":"media 000000000￿"}},
                doc! {"title_folded":1,"_id":1},
                50,
            ),
            Workload::TagFilter => {
                Self::find_explain("media", doc! {"tags":"drama"}, doc! {"_id":1}, 50)
            }
            Workload::RelationNeighbors => Self::aggregate_explain(
                "media_relations",
                vec![
                    doc! {"$match":{"left_media_id":Self::media_id(0)?,"role":"actor"}},
                    doc! {"$sort":{"weight":1,"right_media_id":1}},
                    doc! {"$limit":50},
                    doc! {"$lookup":{"from":"media","localField":"right_media_id","foreignField":"_id","as":"media"}},
                ],
            ),
            Workload::HierarchyChildren => Self::find_explain(
                "media",
                doc! {"parent_id":Self::media_id(0)?},
                doc! {"kind":-1,"available_at":-1,"_id":-1},
                100,
            ),
            Workload::ContinueWatching => Self::aggregate_explain(
                "user_media_state",
                vec![
                    doc! {"$match":{"user_id":&user,"playback_position":{"$gt":0}}},
                    doc! {"$sort":{"last_played_at":-1}},
                    doc! {"$limit":50},
                    doc! {"$lookup":{"from":"media","localField":"media_id","foreignField":"_id","as":"media"}},
                ],
            ),
            Workload::WatchHistory => Self::find_explain(
                "watch_history",
                doc! {"user_id":user,"event_type":"playback_stop"},
                doc! {"created_at":-1},
                100,
            ),
            Workload::PopularityTop => Self::aggregate_explain(
                "popularity_agg",
                vec![
                    doc! {"$match":{"period":"monthly","period_key":"latest","latest":true}},
                    doc! {"$sort":{"average":-1,"media_id":-1}},
                    doc! {"$limit":100},
                    doc! {"$lookup":{"from":"media","localField":"media_id","foreignField":"_id","as":"media"}},
                ],
            ),
            Workload::StateWrite => unreachable!(),
        };
        let result = self.database.run_command(command).await?;
        Ok(serde_json::to_string_pretty(
            &Bson::Document(result).into_relaxed_extjson(),
        )?)
    }

    async fn optimize(&self) -> Result<()> {
        Ok(())
    }
}
