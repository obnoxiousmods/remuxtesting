SET FOREIGN_KEY_CHECKS=0;
DROP TABLE IF EXISTS watch_history, user_media_state, popularity_agg, media_relations, media_tags, media, users;
SET FOREIGN_KEY_CHECKS=1;

CREATE TABLE users (
  id BINARY(16) PRIMARY KEY, username VARCHAR(191) NOT NULL UNIQUE,
  configuration JSON NOT NULL
) ENGINE=InnoDB;
CREATE TABLE media (
  id BINARY(16) PRIMARY KEY, title VARCHAR(512) NOT NULL, title_folded VARCHAR(512) AS (LOWER(title)) STORED,
  kind VARCHAR(32) NOT NULL, parent_id BINARY(16), grandparent_id BINARY(16),
  released_at DATETIME(6), digital_released_at DATETIME(6),
  available_at DATETIME(6) AS (IFNULL(digital_released_at, IFNULL(released_at, '1900-01-01 00:00:00'))) STORED,
  rating_critic FLOAT, runtime INT, enabled BOOLEAN NOT NULL DEFAULT TRUE,
  promoted BOOLEAN NOT NULL DEFAULT FALSE, created_at DATETIME(6) NOT NULL,
  updated_at DATETIME(6) NOT NULL, payload JSON NOT NULL,
  INDEX idx_media_kind_available (kind, enabled, available_at DESC, id DESC),
  INDEX idx_media_parent_kind_release (parent_id, kind DESC, available_at DESC, id DESC),
  INDEX idx_media_grandparent_kind (grandparent_id, kind, id),
  INDEX idx_media_lower_title (title_folded, id),
  CONSTRAINT chk_payload_json CHECK (JSON_VALID(payload))
) ENGINE=InnoDB;
CREATE TABLE media_tags (
  media_id BINARY(16) NOT NULL, tag VARCHAR(191) COLLATE utf8mb4_unicode_ci NOT NULL,
  PRIMARY KEY (media_id, tag), INDEX idx_tags_tag_media (tag, media_id)
) ENGINE=InnoDB;
CREATE TABLE media_relations (
  relation_id BINARY(16) PRIMARY KEY, left_media_id BINARY(16) NOT NULL,
  right_media_id BINARY(16) NOT NULL, weight INT, role VARCHAR(32) NOT NULL DEFAULT '',
  UNIQUE KEY uniq_media_relation (left_media_id, right_media_id, role),
  INDEX idx_relation_right (right_media_id, role, left_media_id)
) ENGINE=InnoDB;
CREATE TABLE user_media_state (
  user_id BINARY(16) NOT NULL, media_id BINARY(16) NOT NULL, favorite BOOLEAN NOT NULL DEFAULT FALSE,
  play_count INT NOT NULL DEFAULT 0, playback_position BIGINT NOT NULL DEFAULT 0,
  last_played_at DATETIME(6), played_at DATETIME(6),
  PRIMARY KEY (user_id, media_id),
  INDEX idx_ums_continue (user_id, last_played_at DESC, media_id, play_count, playback_position),
  INDEX idx_ums_user_play_state (user_id, play_count, playback_position, media_id, last_played_at, played_at)
) ENGINE=InnoDB;
CREATE TABLE watch_history (
  id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY, user_id BINARY(16) NOT NULL,
  media_id BINARY(16) NOT NULL, event_type VARCHAR(32) NOT NULL,
  position_ticks BIGINT NOT NULL DEFAULT 0, completed BOOLEAN NOT NULL DEFAULT FALSE,
  created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
  INDEX idx_history_user_event_created (user_id, event_type, created_at DESC, media_id),
  INDEX idx_history_media_created (media_id, created_at DESC)
) ENGINE=InnoDB;
CREATE TABLE popularity_agg (
  media_id BINARY(16) NOT NULL, period VARCHAR(16) NOT NULL, period_key VARCHAR(16) NOT NULL,
  average DOUBLE NOT NULL, latest BOOLEAN NOT NULL DEFAULT TRUE,
  PRIMARY KEY (media_id, period, period_key),
  INDEX idx_popularity_period_rank (period, period_key, latest, average DESC, media_id DESC)
) ENGINE=InnoDB;
