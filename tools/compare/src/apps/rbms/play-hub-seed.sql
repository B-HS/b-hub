-- The same players in the tables of the new hub, two of whom are linked to users of the hub who are signed in to the pages.
INSERT INTO rbms_account (id, user_id, login_id, name, email, linked_at, created_at, updated_at) VALUES
    ('rbms-user-owner', 'compare-user-normal', 'owner', '주인', 'owner@example.test', '2026-01-01', '2026-01-01', '2026-01-01'),
    ('rbms-user-admin', 'compare-user-admin', 'admin', '관리자', 'admin@example.test', '2026-01-01', '2026-01-02', '2026-01-02'),
    ('rbms-user-p1', NULL, 'p1', '플레이어 p1', 'p1@example.test', NULL, '2026-01-03', '2026-01-03'),
    ('rbms-user-p2', NULL, 'p2', '플레이어 p2', 'p2@example.test', NULL, '2026-01-04', '2026-01-04'),
    ('rbms-user-p3', NULL, 'p3', '플레이어 p3', 'p3@example.test', NULL, '2026-01-05', '2026-01-05'),
    ('rbms-user-p4', NULL, 'p4', '플레이어 p4', 'p4@example.test', NULL, '2026-01-06', '2026-01-06'),
    ('rbms-user-p5', NULL, 'p5', '플레이어 p5', 'p5@example.test', NULL, '2026-01-07', '2026-01-07'),
    ('rbms-user-p6', NULL, 'p6', '플레이어 p6', 'p6@example.test', NULL, '2026-01-08', '2026-01-08'),
    ('rbms-user-p7', NULL, 'p7', '플레이어 p7', 'p7@example.test', NULL, '2026-01-09', '2026-01-09');

INSERT INTO rbms_api_token (id, account_id, token_hash, label, created_at)
    SELECT CONCAT('rbms-token-', login_id), id, SHA2(CONCAT('rbms_compare-token-of-the-', login_id), 256), '게임', '2026-01-01' FROM rbms_account;

INSERT INTO session (id, token, user_id, expires_at, created_at, updated_at) VALUES
    ('hub-owner', 'hub-session-owner', 'compare-user-normal', '2036-01-01', NOW(), NOW()),
    ('hub-admin', 'hub-session-admin', 'compare-user-admin', '2036-01-01', NOW(), NOW());
INSERT INTO site_session (token_hash, site, user_id, hub_session_id, expires_at)
    SELECT SHA2(id, 256), 'rbms', user_id, id, expires_at FROM session WHERE id IN ('hub-owner', 'hub-admin');
INSERT INTO api_token (user_id, token) SELECT user_id, SHA2(id, 256) FROM session WHERE id IN ('hub-owner', 'hub-admin');
