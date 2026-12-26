-- Rivals and scores for the cases about AI and single plays. The players are those of play-hub-seed.sql, and the key is that of ai-hub-seed.sql.
INSERT INTO rbms_rival (account_id, rival_account_id) VALUES
    ('rbms-user-owner', 'rbms-user-p1'), ('rbms-user-p1', 'rbms-user-owner'),
    ('rbms-user-owner', 'rbms-user-p2'),
    ('rbms-user-owner', 'rbms-user-p3'), ('rbms-user-p3', 'rbms-user-owner'),
    ('rbms-user-owner', 'rbms-user-p4'), ('rbms-user-p4', 'rbms-user-owner');
INSERT INTO rbms_play_share_setting (account_id, rival_segments, updated_at) VALUES
    ('rbms-user-p1', 1, 1), ('rbms-user-p2', 1, 1), ('rbms-user-p3', 0, 1), ('rbms-user-p4', 1, 1);
-- Results of the owner without traces. The game played one of them, and what another one says about its offset cannot be read.
INSERT INTO rbms_score (id, account_id, chart_sha256, chart_md5, mode, played_at, clear, gauge, autoplay, scratch_auto, fast, slow, egr, lgr, pgreat, great, ex_score, max_ex_score, notes, minbp, avgjudge, green_number, extra) VALUES
    ('sc_seed-plain', 'rbms-user-owner', REPEAT('1', 64), NULL, 'BEAT_7K', 1000, 3, 3, 0, 1, 40, 12, 20, 10, 100, 50, 250, 0, 200, 9, 12000, 480, '{"mean_offset_us": 2500.5, "rule_version": 4, "more": [1]}'),
    ('sc_seed-other', 'rbms-user-owner', REPEAT('1', 64), REPEAT('1', 32), 'BEAT_7K', 2000, 6, 4, 0, 1, 10, 70, 2, 9, 120, 40, 280, 400, 200, 3, 9000, 350, '{"mean_offset_us": "no", "rule_version": 4}'),
    ('sc_seed-auto', 'rbms-user-owner', REPEAT('1', 64), REPEAT('1', 32), 'BEAT_7K', 3000, 10, 2, 1, 0, 1, 1, 1, 1, 200, 0, 400, 400, 200, 0, 0, NULL, NULL);
INSERT INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, ex_score, minbp, scratch_auto) VALUES
    (REPEAT('1', 64), 'rbms-user-owner', 'sc_seed-other', 6, 280, 3, 1);
