-- Charts, runs and replays for the cases about what the pages show, in the tables of the new hub. The players are those of `play-hub-seed.sql` and the courses
-- those of `course-hub-seed.sql`. Times count from today, because the pages only show the last days.
INSERT INTO rbms_chart (sha256, md5, title, artist, genre, level, total, mode, notes, has_ln, url, extra, created_at) VALUES
    ('0108ff92119d48e0ca0e2eae1f3dffbf0108ff92119d48e0ca0e2eae1f3dffbf', '0108ff92119d48e0ca0e2eae1f3dffbf', '', '', '', NULL, NULL, 'BEAT_7K', 900, 0, NULL, NULL, '2026-02-01'),
    ('0647b0a1bd06d1a075254fa637bf57200647b0a1bd06d1a075254fa637bf5720', '0647b0a1bd06d1a075254fa637bf5720', '표의 곡 1', '', '', NULL, NULL, 'BEAT_7K', 901, 0, NULL, NULL, '2026-02-02'),
    ('0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b', '0ff509c4af2533d1e7e458c8d5985c0b', '표의 곡 2', '', '', NULL, NULL, 'BEAT_7K', 902, 0, NULL, NULL, '2026-02-03'),
    ('09e33fbf26546d9ab4219ae828b03d6709e33fbf26546d9ab4219ae828b03d67', '09e33fbf26546d9ab4219ae828b03d67', '표의 곡 3', '', '', NULL, NULL, 'BEAT_7K', 903, 0, NULL, NULL, '2026-02-04'),
    ('3a503fb4e6605b82ed3ceafe760b5c853a503fb4e6605b82ed3ceafe760b5c85', '3a503fb4e6605b82ed3ceafe760b5c85', '', '있는 작곡가', '', NULL, NULL, 'BEAT_7K', 904, 0, NULL, NULL, '2026-02-05'),
    ('1111111111111111111111111111111111111111111111111111111111111111', '11111111111111111111111111111111', 'Alpha 100%', '작곡가 하나', 'TRANCE', 12, 300, 'BEAT_7K', 1000, 1, 'https://a.example.test/1', '{"b": 1.0, "a": [1.5, null, "글자"], "2": 1, "1": 2}', '2026-03-01'),
    ('2222222222222222222222222222222222222222222222222222222222222222', '22222222222222222222222222222222', 'beta_x', 'born', 'Hard Core', 12, 260.5, 'BEAT_14K', 2000, 0, NULL, '{}', '2026-03-02'),
    ('3333333333333333333333333333333333333333333333333333333333333333', NULL, 'Gamma', '', '', 0, NULL, 'BEAT_7K', 0, 0, NULL, 'null', '2026-03-03'),
    ('4444444444444444444444444444444444444444444444444444444444444444', '44444444444444444444444444444444', '델타 \\\\ 곡', '작곡가 둘', '', 7, 1, 'POPN_9K', 500, 0, NULL, NULL, '2026-03-04');

INSERT INTO rbms_score (id, account_id, chart_sha256, clear, gauge, ex_score, notes, minbp, max_combo, scratch_auto, ranked, played_at, created_at, mode) VALUES
    ('sc_browse-s01', 'rbms-user-owner', '0108ff92119d48e0ca0e2eae1f3dffbf0108ff92119d48e0ca0e2eae1f3dffbf', 6, 3, 1500, 900, 10, 500, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 1 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s02', 'rbms-user-owner', '0108ff92119d48e0ca0e2eae1f3dffbf0108ff92119d48e0ca0e2eae1f3dffbf', 4, 1, 1700, 900, 40, 501, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 1 * 86400000 + 4 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s03', 'rbms-user-owner', '0108ff92119d48e0ca0e2eae1f3dffbf0108ff92119d48e0ca0e2eae1f3dffbf', 7, 4, 1600, 900, 3, 502, 1, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 1 * 86400000 + 20 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s04', 'rbms-user-owner', '0647b0a1bd06d1a075254fa637bf57200647b0a1bd06d1a075254fa637bf5720', 3, 3, 1333, 901, 8, 503, 1, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 2 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s05', 'rbms-user-owner', '0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b', 5, 2, 1200, 902, 20, 504, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 3 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s06', 'rbms-user-owner', '0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b', 5, 2, 1200, 902, 20, 504, 1, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 3 * 86400000 + 1 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s07', 'rbms-user-owner', '1111111111111111111111111111111111111111111111111111111111111111', 1, 2, 300, 1000, 400, 10, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 8 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s08', 'rbms-user-owner', '2222222222222222222222222222222222222222222222222222222222222222', 10, 3, 4000, 2000, 0, 2000, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 9 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s09', 'rbms-user-owner', '3333333333333333333333333333333333333333333333333333333333333333', 8, 3, 10, 0, 0, 5, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 9 * 86400000 + 15 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s10', 'rbms-user-owner', '9999999999999999999999999999999999999999999999999999999999999999', 0, 0, 1, 10, 0, 0, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 40 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s11', 'rbms-user-owner', '4444444444444444444444444444444444444444444444444444444444444444', 9, 3, 999, 500, 0, 500, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 100 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s12', 'rbms-user-owner', '4444444444444444444444444444444444444444444444444444444444444444', 10, 3, 1000, 500, 0, 500, 0, 0, UNIX_TIMESTAMP(CURDATE()) * 1000 - 0 * 86400000 + -600 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s13', 'rbms-user-owner', '09e33fbf26546d9ab4219ae828b03d6709e33fbf26546d9ab4219ae828b03d67', 3, 1, 1600, 903, 9, 12, 1, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 30 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s14', 'rbms-user-owner', '09e33fbf26546d9ab4219ae828b03d6709e33fbf26546d9ab4219ae828b03d67', 3, 1, 1500, 903, 9, 12, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 30 * 86400000 + 30 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s15', 'rbms-user-owner', '3a503fb4e6605b82ed3ceafe760b5c853a503fb4e6605b82ed3ceafe760b5c85', 3, 4, 1800, 904, 2, 900, 1, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 29 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s20', 'rbms-user-p1', '0108ff92119d48e0ca0e2eae1f3dffbf0108ff92119d48e0ca0e2eae1f3dffbf', 6, 3, 1650, 900, 12, 500, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 0 * 86400000 + -700 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s21', 'rbms-user-p1', '0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b', 7, 4, 1100, 902, 5, 600, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 4 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s22', 'rbms-user-p1', '3a503fb4e6605b82ed3ceafe760b5c853a503fb4e6605b82ed3ceafe760b5c85', 4, 1, 900, 904, 99, 60, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 5 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s23', 'rbms-user-p1', '2222222222222222222222222222222222222222222222222222222222222222', 6, 3, 3000, 2000, 20, 60, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 5 * 86400000 + 1 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s24', 'rbms-user-p1', '9999999999999999999999999999999999999999999999999999999999999999', 6, 3, 3, 10, 20, 60, 0, 0, UNIX_TIMESTAMP(CURDATE()) * 1000 - 5 * 86400000 + 2 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s30', 'rbms-user-p2', '0108ff92119d48e0ca0e2eae1f3dffbf0108ff92119d48e0ca0e2eae1f3dffbf', 6, 3, 1500, 900, 10, 500, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 6 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s31', 'rbms-user-p2', '09e33fbf26546d9ab4219ae828b03d6709e33fbf26546d9ab4219ae828b03d67', 8, 3, 1700, 903, 0, 903, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 7 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s32', 'rbms-user-p2', '09e33fbf26546d9ab4219ae828b03d6709e33fbf26546d9ab4219ae828b03d67', 7, 3, 1750, 903, 4, 800, 1, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 7 * 86400000 + 1 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s33', 'rbms-user-p2', '1111111111111111111111111111111111111111111111111111111111111111', 5, 2, 1300, 1000, 14, 800, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 6 * 86400000 + 3 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s40', 'rbms-user-p3', '0647b0a1bd06d1a075254fa637bf57200647b0a1bd06d1a075254fa637bf5720', 1, 2, 100, 901, 300, 3, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 12 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s50', 'rbms-user-p4', '0647b0a1bd06d1a075254fa637bf57200647b0a1bd06d1a075254fa637bf5720', 5, 2, 1000, 901, 30, 33, 1, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 13 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K'),
    ('sc_browse-s60', 'rbms-user-admin', '1111111111111111111111111111111111111111111111111111111111111111', 6, 3, 1900, 1000, 2, 800, 0, 1, UNIX_TIMESTAMP(CURDATE()) * 1000 - 14 * 86400000 + 0 * 60000, '2026-01-01', 'BEAT_7K');
INSERT INTO rbms_score (id, account_id, guest_name, chart_sha256, clear, played_at) VALUES ('sc_browse-guest', NULL, 'guest', '1111111111111111111111111111111111111111111111111111111111111111', 6, UNIX_TIMESTAMP(CURDATE()) * 1000 - 0 * 86400000 + -500 * 60000);

INSERT INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, assist_grade, ex_score, minbp, max_combo, scratch_auto, updated_at)
    SELECT chart_sha256, account_id, id, clear, CASE id WHEN 'sc_browse-s04' THEN 3 WHEN 'sc_browse-s13' THEN 1 WHEN 'sc_browse-s14' THEN 1 WHEN 'sc_browse-s15' THEN 4 ELSE 0 END,
        ex_score, minbp, max_combo, scratch_auto, '2026-01-01' FROM rbms_score
    WHERE id IN ('sc_browse-s01', 'sc_browse-s03', 'sc_browse-s04', 'sc_browse-s05', 'sc_browse-s06', 'sc_browse-s07', 'sc_browse-s08', 'sc_browse-s09', 'sc_browse-s10', 'sc_browse-s11', 'sc_browse-s13', 'sc_browse-s14', 'sc_browse-s15', 'sc_browse-s20', 'sc_browse-s21', 'sc_browse-s22', 'sc_browse-s23', 'sc_browse-s30', 'sc_browse-s31', 'sc_browse-s32', 'sc_browse-s33', 'sc_browse-s40', 'sc_browse-s50', 'sc_browse-s60');

INSERT INTO rbms_rival (account_id, rival_account_id) VALUES
    ('rbms-user-owner', 'rbms-user-p2'), ('rbms-user-owner', 'rbms-user-p1'), ('rbms-user-owner', 'rbms-user-p6'), ('rbms-user-p2', 'rbms-user-owner');

INSERT INTO rbms_course_score (id, account_id, course_hash, clear, ex_score, minbp, scratch_auto, played_at) VALUES
    ('cs_browse-1', 'rbms-user-owner', 'compare-stella-0', 6, 3000, 10, 0, 1767225600000),
    ('cs_browse-2', 'rbms-user-owner', 'compare-stella-0', 7, 2900, 9, 1, 1767225700000),
    ('cs_browse-3', 'rbms-user-owner', 'compare-training', 1, 100, 900, 0, 1767225800000),
    ('cs_browse-4', 'rbms-user-owner', 'compare-stella-old', 6, 100, 90, 0, 1767225900000),
    ('cs_browse-5', 'rbms-user-owner', 'a-course-that-is-gone', 5, 100, 90, 0, 1767226000000),
    ('cs_browse-6', 'rbms-user-owner', 'compare-loose', 5, 100, 90, 0, 1767226000000),
    ('cs_browse-7', 'rbms-user-p1', 'compare-stella-hcn', 5, 100, 90, 0, 1767226200000);
INSERT INTO rbms_course_best (course_hash, account_id, course_score_id, clear, ex_score, minbp, scratch_auto, updated_at)
    SELECT course_hash, account_id, id, clear, ex_score, minbp, scratch_auto, '2026-01-01' FROM rbms_course_score WHERE id LIKE 'cs_browse-%';

INSERT INTO rbms_replay (id, account_id, chart_sha256, score_id, data, created_at) VALUES
    ('rp_browse-1', 'rbms-user-owner', '0108ff92119d48e0ca0e2eae1f3dffbf0108ff92119d48e0ca0e2eae1f3dffbf', 'sc_browse-s01', '[]', '2026-01-01'),
    ('rp_browse-2', 'rbms-user-owner', '1111111111111111111111111111111111111111111111111111111111111111', NULL, '[]', '2026-01-02 03:04:05.678'),
    ('rp_browse-3', 'rbms-user-owner', '9999999999999999999999999999999999999999999999999999999999999999', 'sc_gone', '[]', '2026-01-03'),
    ('rp_browse-4', 'rbms-user-owner', '3333333333333333333333333333333333333333333333333333333333333333', 'sc_browse-s09', '[]', '2026-01-03'),
    ('rp_browse-5', 'rbms-user-p1', '3333333333333333333333333333333333333333333333333333333333333333', NULL, '[]', '2026-01-04');

INSERT INTO rbms_chart_blocklist (sha256, md5, source_id, source_label, path, created_at) VALUES
    ('0647b0a1bd06d1a075254fa637bf57200647b0a1bd06d1a075254fa637bf5720', '0647b0a1bd06d1a075254fa637bf5720', 'iidx-9-style', '아홉째', 'IIDX9/a [SPA].bme', '2026-01-01'),
    ('8888888888888888888888888888888888888888888888888888888888888888', '88888888888888888888888888888888', 'iidx-9-style', '아홉째', 'IIDX9/b [SPA].bme', '2026-01-01');
