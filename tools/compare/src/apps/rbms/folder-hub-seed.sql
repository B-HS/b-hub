-- What the cases about folders need in the tables of the new hub: folders of two players, charts that were played, and charts that were made for the players.
INSERT INTO rbms_user_folder (id, account_id, name, description, position, item_count, created_at, updated_at) VALUES
    ('uf_a0000000000000000000000000000a', 'rbms-user-owner', '있던 폴더', '설명', 0, 2, '2026-01-01', 1767225600000),
    ('uf_b0000000000000000000000000000b', 'rbms-user-admin', '남의 폴더', '', 0, 1, '2026-01-01', 1767225600000),
    ('uf_c0000000000000000000000000000c', 'rbms-user-p1', '먼 미래의 폴더', '', 0, 0, '2026-01-01', 4000000000000);
INSERT INTO rbms_user_folder_item (folder_id, md5, sha256, title, artist, note, position, created_at) VALUES
    ('uf_a0000000000000000000000000000a', REPEAT('1a', 16), REPEAT('1a', 32), '훈련곡', 'R-BMS', 'trill', 0, '2026-01-01'),
    ('uf_a0000000000000000000000000000a', REPEAT('2b', 16), NULL, '다른 사람의 훈련곡', '', '', 5, '2026-01-01'),
    ('uf_b0000000000000000000000000000b', REPEAT('1a', 16), NULL, '', '', '', 0, '2026-01-01');
INSERT INTO rbms_chart (sha256, md5, title, artist, level, mode, notes) VALUES
    (REPEAT('3c', 32), REPEAT('3c', 16), '친 곡', '', 12, 'BEAT_7K', 1000);
INSERT INTO rbms_training_chart (id, account_id, md5, sha256, title, play_level, bpm, note_count, length_ms, generator_version, spec, request, profile_snapshot, bms, provider, model, created_at) VALUES
    ('tc_0123456789abcdef0123456789abcdef', 'rbms-user-owner', REPEAT('1a', 16), REPEAT('1a', 32), 'a', 1, 120, 1, 1, 1, '{}', '{}', '{}', '', '', '', 1767225600000),
    ('tc_fedcba9876543210fedcba9876543210', 'rbms-user-admin', REPEAT('2b', 16), REPEAT('2b', 32), 'b', 1, 120, 1, 1, 1, '{}', '{}', '{}', '', '', '', 1767225600000);
-- A player with results on a chart of the table that comes with both servers, who has the two folders of the rating.
INSERT INTO rbms_chart (sha256, md5, title, artist, level, mode, notes) VALUES
    (REPEAT('4d', 32), '0077fe17f69a9db8922c16ac00df960f', '', '', 12, 'BEAT_7K', 1000);
INSERT INTO rbms_score (id, account_id, chart_sha256, chart_md5, mode, clear, pgreat, great, ex_score, max_ex_score, notes, played_at, created_at) VALUES
    ('sc_4d', 'rbms-user-p2', REPEAT('4d', 32), '0077fe17f69a9db8922c16ac00df960f', 'BEAT_7K', 6, 850, 100, 1800, 2000, 1000, 1767225700000, '2026-01-02');
INSERT INTO rbms_chart_best (account_id, chart_sha256, scratch_auto, clear, assist_grade, ex_score, minbp, score_id, updated_at) VALUES
    ('rbms-user-p2', REPEAT('4d', 32), 0, 6, 0, 1800, 3, 'sc_4d', '2026-01-02');
