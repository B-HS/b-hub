-- Players of the original for the cases about scores. The token of a player is `rbms_compare-token-of-the-<id>`.
INSERT INTO user (id, name, email, email_verified, created_at, updated_at, login_id, role) VALUES
    ('rbms-user-owner', '주인', 'owner@example.test', 0, '2026-01-01', '2026-01-01', 'owner', 'user'),
    ('rbms-user-admin', '관리자', 'admin@example.test', 0, '2026-01-02', '2026-01-02', 'admin', 'admin'),
    ('rbms-user-p1', '플레이어 p1', 'p1@example.test', 0, '2026-01-03', '2026-01-03', 'p1', 'user'),
    ('rbms-user-p2', '플레이어 p2', 'p2@example.test', 0, '2026-01-04', '2026-01-04', 'p2', 'user'),
    ('rbms-user-p3', '플레이어 p3', 'p3@example.test', 0, '2026-01-05', '2026-01-05', 'p3', 'user'),
    ('rbms-user-p4', '플레이어 p4', 'p4@example.test', 0, '2026-01-06', '2026-01-06', 'p4', 'user'),
    ('rbms-user-p5', '플레이어 p5', 'p5@example.test', 0, '2026-01-07', '2026-01-07', 'p5', 'user'),
    ('rbms-user-p6', '플레이어 p6', 'p6@example.test', 0, '2026-01-08', '2026-01-08', 'p6', 'user'),
    ('rbms-user-p7', '플레이어 p7', 'p7@example.test', 0, '2026-01-09', '2026-01-09', 'p7', 'user');

INSERT INTO session (id, expires_at, token, created_at, updated_at, user_id) VALUES
    ('rbms-session-owner', '2036-01-01', 'RbmsSessionTokenOwner00000000001', '2026-01-01', '2026-01-01', 'rbms-user-owner'),
    ('rbms-session-admin', '2036-01-01', 'RbmsSessionTokenAdmin00000000001', '2026-01-01', '2026-01-01', 'rbms-user-admin');

INSERT INTO api_token (id, user_id, token_hash, label, last_used_at, created_at)
    SELECT CONCAT('rbms-token-', login_id), id, SHA2(CONCAT('rbms_compare-token-of-the-', login_id), 256), '게임', NULL, '2026-01-01' FROM user;
