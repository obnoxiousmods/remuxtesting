\set ON_ERROR_STOP on
\copy users(id,username,configuration) FROM '.runtime/realworld/users.csv' WITH (FORMAT csv, NULL '\N')
\copy media(id,title,kind,parent_id,grandparent_id,released_at,digital_released_at,rating_critic,runtime,enabled,promoted,created_at,updated_at) FROM '.runtime/realworld/media.csv' WITH (FORMAT csv, NULL '\N')
\copy media_tags(media_id,tag) FROM '.runtime/realworld/media_tags.csv' WITH (FORMAT csv, NULL '\N')
\copy media_relations(relation_id,left_media_id,right_media_id,weight,role) FROM '.runtime/realworld/media_relations.csv' WITH (FORMAT csv, NULL '\N')
\copy user_media_state(user_id,media_id,favorite,play_count,playback_position,last_played_at,played_at) FROM '.runtime/realworld/user_media_state.csv' WITH (FORMAT csv, NULL '\N')
\copy watch_history(user_id,media_id,event_type,position_ticks,completed,created_at) FROM '.runtime/realworld/watch_history.csv' WITH (FORMAT csv, NULL '\N')
\copy popularity_agg(media_id,period,period_key,average,latest) FROM '.runtime/realworld/popularity_agg.csv' WITH (FORMAT csv, NULL '\N')
VACUUM (ANALYZE);
