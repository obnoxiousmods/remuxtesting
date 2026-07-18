DROP TABLE IF EXISTS watch_history;
DROP TABLE IF EXISTS user_media_state;
DROP TABLE IF EXISTS popularity_agg;
DROP TABLE IF EXISTS media_relations;
DROP TABLE IF EXISTS media_tags;
DROP TABLE IF EXISTS media;
DROP TABLE IF EXISTS users;
DROP SEQUENCE IF EXISTS watch_history_seq;
CREATE SEQUENCE watch_history_seq START 1;

CREATE TABLE users (id UUID PRIMARY KEY, username VARCHAR UNIQUE, configuration JSON);
CREATE TABLE media (
  id UUID PRIMARY KEY, title VARCHAR, title_folded VARCHAR, kind VARCHAR, parent_id UUID, grandparent_id UUID,
  released_at TIMESTAMP, digital_released_at TIMESTAMP, rating_critic FLOAT, runtime INTEGER,
  enabled BOOLEAN, promoted BOOLEAN, created_at TIMESTAMP, updated_at TIMESTAMP, payload JSON
);
CREATE TABLE media_tags (media_id UUID, tag VARCHAR, PRIMARY KEY (media_id, tag));
CREATE TABLE media_relations (relation_id UUID PRIMARY KEY, left_media_id UUID, right_media_id UUID, weight INTEGER, role VARCHAR);
CREATE TABLE user_media_state (
  user_id UUID, media_id UUID, favorite BOOLEAN, play_count INTEGER,
  playback_position BIGINT, last_played_at TIMESTAMP, played_at TIMESTAMP,
  PRIMARY KEY (user_id, media_id)
);
CREATE TABLE watch_history (
  id BIGINT DEFAULT nextval('watch_history_seq'), user_id UUID, media_id UUID, event_type VARCHAR,
  position_ticks BIGINT, completed BOOLEAN, created_at TIMESTAMP DEFAULT current_timestamp
);
CREATE TABLE popularity_agg (media_id UUID, period VARCHAR, period_key VARCHAR, average DOUBLE, latest BOOLEAN, PRIMARY KEY (media_id, period, period_key));

CREATE INDEX idx_media_kind_available ON media(kind, COALESCE(digital_released_at, released_at), id);
CREATE INDEX idx_media_parent_kind ON media(parent_id, kind);
CREATE INDEX idx_media_title ON media(title_folded);
CREATE INDEX idx_tags_tag_media ON media_tags(tag, media_id);
CREATE INDEX idx_relation_left ON media_relations(left_media_id, role);
CREATE INDEX idx_ums_user ON user_media_state(user_id, last_played_at);
CREATE INDEX idx_history_user ON watch_history(user_id, event_type, created_at);
CREATE INDEX idx_popularity_rank ON popularity_agg(period, period_key, average);
