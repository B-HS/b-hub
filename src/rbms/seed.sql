INSERT INTO rbms_account (id, user_id, login_id, password, name, email, linked_at, created_at, updated_at) VALUES
    ('rbms-user-owner', 'compare-user-normal', 'owner', 'a2eaafe6ade17f05dfecaaf04c5fc32b:53df03b50b8d63578f641c1ab2eb7f0ed23f5729ada3fa47cb81207b60bc6319a6f1339b33d479f94c3354eeedc2a925fade9dedb609211385996094aa8c86b1', '주인', 'owner@example.test', '2026-01-02', '2026-01-01', '2026-01-01'),
    ('rbms-user-admin', 'compare-user-admin', 'admin', 'a2eaafe6ade17f05dfecaaf04c5fc32b:53df03b50b8d63578f641c1ab2eb7f0ed23f5729ada3fa47cb81207b60bc6319a6f1339b33d479f94c3354eeedc2a925fade9dedb609211385996094aa8c86b1', '관리자', 'admin@example.test', '2026-01-02', '2026-01-02', '2026-01-02'),
    ('rbms-user-free', NULL, 'Kuro_neko', 'eb913a4bcab5e96cec633a0273cc2605:9bf03f49ad94f934c3547fc652dbfddad6f37bc40359b268abb708e4729308f3a2051abb3e2188d901f949e28a1c8539a8f9ebd284da88d96218e6e8dc60b584', '黒猫', 'kuro@example.test', NULL, '2026-01-03', '2026-01-03');

INSERT INTO rbms_api_token (id, account_id, token_hash, label, last_used_at, created_at, revoked) VALUES
    ('rbms-token-owner', 'rbms-user-owner', SHA2('rbms_compare-token-of-the-owner', 256), '게임', 1767312000000, '2026-01-01', 0),
    ('rbms-token-old', 'rbms-user-owner', SHA2('rbms_revoked-token-of-the-owner', 256), 'login', NULL, '2025-12-01', 1),
    ('rbms-token-admin', 'rbms-user-admin', SHA2('rbms_token-of-the-admin', 256), 'login', NULL, '2026-01-02', 0),
    ('rbms-token-free', 'rbms-user-free', SHA2('rbms_token-of-the-free', 256), 'register', NULL, '2026-01-03', 0);

INSERT INTO rbms_chart (sha256, md5, title, artist, level, mode, notes) VALUES
    (REPEAT('ab', 32), REPEAT('ab', 16), '첫 곡', '작곡가', 12, 'BEAT_7K', 1000);

INSERT INTO rbms_score (id, account_id, chart_sha256, chart_md5, mode, clear, pgreat, great, ex_score, max_ex_score, notes, played_at) VALUES
    ('sc_seed-owner-1', 'rbms-user-owner', REPEAT('ab', 32), REPEAT('ab', 16), 'BEAT_7K', 5, 800, 100, 1700, 2000, 1000, 1767225600000),
    ('sc_seed-owner-2', 'rbms-user-owner', REPEAT('ab', 32), REPEAT('ab', 16), 'BEAT_7K', 6, 850, 100, 1800, 2000, 1000, 1767225700000);

-- Users of the hub who are signed in to the pages. The id of the session is the value of the cookie, and also a token of the hub for scripts.
INSERT INTO session (id, token, user_id, expires_at, created_at, updated_at) VALUES
    ('hub-owner', 'hub-session-owner', 'compare-user-normal', NOW() + INTERVAL 7 DAY, NOW(), NOW()),
    ('hub-owner-stale', 'hub-session-owner-stale', 'compare-user-normal', NOW() + INTERVAL 7 DAY, NOW() - INTERVAL 2 DAY, NOW()),
    ('hub-admin', 'hub-session-admin', 'compare-user-admin', NOW() + INTERVAL 7 DAY, NOW(), NOW()),
    ('hub-other', 'hub-session-other', 'compare-user-other', NOW() + INTERVAL 7 DAY, NOW(), NOW());
INSERT INTO site_session (token_hash, site, user_id, hub_session_id, expires_at)
    SELECT SHA2(id, 256), 'rbms', user_id, id, expires_at FROM session WHERE id LIKE 'hub-%';
INSERT INTO api_token (user_id, token) SELECT user_id, SHA2(id, 256) FROM session WHERE id LIKE 'hub-%';
