PRAGMA foreign_keys = OFF;
DROP TABLE IF EXISTS watch_history;
DROP TABLE IF EXISTS user_media_state;
DROP TABLE IF EXISTS popularity_agg;
DROP TABLE IF EXISTS media_relations;
DROP TABLE IF EXISTS media_tags;
DROP TABLE IF EXISTS media;
DROP TABLE IF EXISTS users;
PRAGMA foreign_keys = ON;

CREATE TABLE users (id TEXT PRIMARY KEY, username TEXT NOT NULL UNIQUE, configuration TEXT NOT NULL DEFAULT '{}') WITHOUT ROWID;
CREATE TABLE media (
  id TEXT PRIMARY KEY, title TEXT NOT NULL, kind TEXT NOT NULL, parent_id TEXT,
  grandparent_id TEXT, released_at TEXT, digital_released_at TEXT,
  rating_critic REAL, runtime INTEGER, enabled INTEGER NOT NULL DEFAULT 1,
  promoted INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
  payload TEXT NOT NULL DEFAULT '{}'
) WITHOUT ROWID;
CREATE TABLE media_tags (media_id TEXT NOT NULL, tag TEXT NOT NULL COLLATE NOCASE, PRIMARY KEY (media_id, tag)) WITHOUT ROWID;
CREATE TABLE media_relations (
  relation_id TEXT PRIMARY KEY, left_media_id TEXT NOT NULL, right_media_id TEXT NOT NULL,
  weight INTEGER, role TEXT NOT NULL DEFAULT ''
) WITHOUT ROWID;
CREATE TABLE user_media_state (
  user_id TEXT NOT NULL, media_id TEXT NOT NULL, favorite INTEGER NOT NULL DEFAULT 0,
  play_count INTEGER NOT NULL DEFAULT 0, playback_position INTEGER NOT NULL DEFAULT 0,
  last_played_at TEXT, played_at TEXT, PRIMARY KEY (user_id, media_id)
) WITHOUT ROWID;
CREATE TABLE watch_history (
  id INTEGER PRIMARY KEY AUTOINCREMENT, user_id TEXT NOT NULL, media_id TEXT NOT NULL,
  event_type TEXT NOT NULL, position_ticks INTEGER NOT NULL DEFAULT 0,
  completed INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE popularity_agg (
  media_id TEXT NOT NULL, period TEXT NOT NULL, period_key TEXT NOT NULL,
  average REAL NOT NULL, latest INTEGER NOT NULL DEFAULT 1,
  PRIMARY KEY (media_id, period, period_key)
) WITHOUT ROWID;

CREATE INDEX idx_media_kind_available ON media(kind, COALESCE(digital_released_at, released_at, '1900-01-01'), id) WHERE enabled = 1;
CREATE INDEX idx_media_parent_kind_release ON media(parent_id, kind, COALESCE(digital_released_at, released_at, '1900-01-01'), id);
CREATE INDEX idx_media_grandparent_kind ON media(grandparent_id, kind, id);
CREATE INDEX idx_media_lower_title ON media(lower(title), id);
CREATE INDEX idx_tags_tag_media ON media_tags(tag COLLATE NOCASE, media_id);
CREATE UNIQUE INDEX uniq_media_relation ON media_relations(left_media_id, right_media_id, role);
CREATE INDEX idx_relation_right ON media_relations(right_media_id, role, left_media_id);
CREATE INDEX idx_ums_continue ON user_media_state(user_id, last_played_at DESC, media_id, play_count, playback_position) WHERE playback_position > 0;
CREATE INDEX idx_ums_user_play_state ON user_media_state(user_id, play_count, playback_position, media_id, last_played_at, played_at);
CREATE INDEX idx_history_user_event_created ON watch_history(user_id, event_type, created_at DESC, media_id, position_ticks, completed);
CREATE INDEX idx_history_media_created ON watch_history(media_id, created_at DESC);
CREATE INDEX idx_popularity_period_rank ON popularity_agg(period, period_key, average DESC, media_id DESC) WHERE latest = 1;
