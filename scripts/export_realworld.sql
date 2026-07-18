.bail on
.headers off
.mode csv
.nullvalue \N

.once .runtime/realworld/users.csv
SELECT lower(hex(id)), username, '{}' FROM users;

.once .runtime/realworld/media.csv
SELECT lower(hex(id)), title, kind,
       CASE WHEN parent_id IS NULL THEN NULL ELSE lower(hex(parent_id)) END,
       CASE WHEN grandparent_id IS NULL THEN NULL ELSE lower(hex(grandparent_id)) END,
       CASE WHEN released_at IS NULL THEN NULL WHEN CAST(substr(released_at,1,4) AS INTEGER)<1000 THEN '1900-01-01 00:00:00' ELSE released_at END,
       CASE WHEN digital_released_at IS NULL THEN NULL WHEN CAST(substr(digital_released_at,1,4) AS INTEGER)<1000 THEN '1900-01-01 00:00:00' ELSE digital_released_at END,
       rating_critic, runtime, enabled, promoted,
       CASE WHEN CAST(substr(created_at,1,4) AS INTEGER)<1000 THEN '1900-01-01 00:00:00' ELSE created_at END,
       CASE WHEN CAST(substr(updated_at,1,4) AS INTEGER)<1000 THEN '1900-01-01 00:00:00' ELSE updated_at END
FROM media;

.once .runtime/realworld/media_tags.csv
SELECT lower(hex(media_id)), tag FROM media_tags;

.once .runtime/realworld/media_relations.csv
SELECT lower(hex(relation_id)), lower(hex(left_media_id)), lower(hex(right_media_id)), weight, COALESCE(role,'')
FROM media_relations;

.once .runtime/realworld/user_media_state.csv
SELECT lower(hex(user_id)), lower(hex(media_id)), favorite, play_count, playback_position,
       CASE WHEN last_played_at IS NULL THEN NULL WHEN CAST(substr(last_played_at,1,4) AS INTEGER)<1000 THEN '1900-01-01 00:00:00' ELSE last_played_at END,
       CASE WHEN played_at IS NULL THEN NULL WHEN CAST(substr(played_at,1,4) AS INTEGER)<1000 THEN '1900-01-01 00:00:00' ELSE played_at END
FROM user_media_state;

.once .runtime/realworld/watch_history.csv
SELECT lower(hex(user_id)), lower(hex(media_id)), event_type, position_ticks, completed,
       CASE WHEN CAST(substr(created_at,1,4) AS INTEGER)<1000 THEN '1900-01-01 00:00:00' ELSE created_at END
FROM watch_history;

.once .runtime/realworld/popularity_agg.csv
SELECT lower(hex(media_id)), period, period_key, avg, latest FROM popularity_agg;

.output stdout
SELECT 'export_complete';
