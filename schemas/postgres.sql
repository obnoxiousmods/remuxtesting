DROP TABLE IF EXISTS watch_history, user_media_state, popularity_agg, media_relations,
  media_tags, media, users CASCADE;

CREATE TABLE users (
  id uuid PRIMARY KEY,
  username text NOT NULL UNIQUE,
  configuration jsonb NOT NULL DEFAULT '{}'::jsonb
);

CREATE TABLE media (
  id uuid PRIMARY KEY,
  title text NOT NULL,
  kind text NOT NULL,
  parent_id uuid,
  grandparent_id uuid,
  released_at timestamptz,
  digital_released_at timestamptz,
  rating_critic real,
  runtime integer,
  enabled boolean NOT NULL DEFAULT true,
  promoted boolean NOT NULL DEFAULT false,
  created_at timestamptz NOT NULL,
  updated_at timestamptz NOT NULL,
  payload jsonb NOT NULL DEFAULT '{}'::jsonb
);

CREATE TABLE media_tags (
  media_id uuid NOT NULL REFERENCES media(id) ON DELETE CASCADE,
  tag text NOT NULL,
  PRIMARY KEY (media_id, tag)
);

CREATE TABLE media_relations (
  relation_id uuid PRIMARY KEY,
  left_media_id uuid NOT NULL,
  right_media_id uuid NOT NULL REFERENCES media(id) ON DELETE CASCADE,
  weight integer,
  role text NOT NULL DEFAULT ''
);

CREATE TABLE user_media_state (
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  media_id uuid NOT NULL REFERENCES media(id) ON DELETE CASCADE,
  favorite boolean NOT NULL DEFAULT false,
  play_count integer NOT NULL DEFAULT 0,
  playback_position bigint NOT NULL DEFAULT 0,
  last_played_at timestamptz,
  played_at timestamptz,
  PRIMARY KEY (user_id, media_id)
);

CREATE TABLE watch_history (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  media_id uuid NOT NULL REFERENCES media(id) ON DELETE CASCADE,
  event_type text NOT NULL,
  position_ticks bigint NOT NULL DEFAULT 0,
  completed boolean NOT NULL DEFAULT false,
  created_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE popularity_agg (
  media_id uuid NOT NULL REFERENCES media(id) ON DELETE CASCADE,
  period text NOT NULL,
  period_key text NOT NULL,
  average double precision NOT NULL,
  latest boolean NOT NULL DEFAULT true,
  PRIMARY KEY (media_id, period, period_key)
);

-- Remux query shapes: equality keys first, then range/order keys, with projections covered.
CREATE INDEX idx_media_kind_available ON media
  (kind, (COALESCE(digital_released_at, released_at, TIMESTAMPTZ '1900-01-01')), id)
  INCLUDE (title, rating_critic) WHERE enabled;
CREATE INDEX idx_media_parent_kind_release ON media
  (parent_id, kind, (COALESCE(digital_released_at, released_at, TIMESTAMPTZ '1900-01-01')) DESC);
CREATE INDEX idx_media_grandparent_kind ON media (grandparent_id, kind, id);
CREATE INDEX idx_media_lower_title_pattern ON media (lower(title) text_pattern_ops, id);
CREATE INDEX idx_media_created_brin ON media USING brin (created_at) WITH (pages_per_range = 64);
CREATE INDEX idx_tags_tag_media ON media_tags (lower(tag), media_id);
CREATE UNIQUE INDEX uniq_media_relation ON media_relations
  (left_media_id, right_media_id, role);
CREATE INDEX idx_relation_right ON media_relations (right_media_id, role, left_media_id);
CREATE INDEX idx_ums_continue ON user_media_state
  (user_id, last_played_at DESC, media_id)
  INCLUDE (play_count, playback_position, played_at)
  WHERE playback_position > 0;
CREATE INDEX idx_ums_user_play_state ON user_media_state
  (user_id, play_count, playback_position, media_id)
  INCLUDE (last_played_at, played_at);
CREATE INDEX idx_history_user_event_created ON watch_history
  (user_id, event_type, created_at DESC) INCLUDE (media_id, position_ticks, completed);
CREATE INDEX idx_history_media_created ON watch_history (media_id, created_at DESC);
CREATE INDEX idx_popularity_period_rank ON popularity_agg
  (period, period_key, average DESC, media_id) WHERE latest;
