INSERT INTO user (id, name, email, email_verified, created_at, updated_at, login_id, role) VALUES
    ('rbms-user-owner', '주인', 'owner@example.test', 0, '2026-01-01', '2026-01-01', 'owner', 'user'),
    ('rbms-user-admin', '관리자', 'admin@example.test', 0, '2026-01-02', '2026-01-02', 'admin', 'admin');

INSERT INTO session (id, expires_at, token, created_at, updated_at, user_id) VALUES
    ('rbms-session-owner', '2036-01-01', 'RbmsSessionTokenOwner00000000001', '2026-01-01', '2026-01-01', 'rbms-user-owner'),
    ('rbms-session-admin', '2036-01-01', 'RbmsSessionTokenAdmin00000000001', '2026-01-01', '2026-01-01', 'rbms-user-admin');

INSERT INTO api_token (id, user_id, token_hash, label, created_at) VALUES
    ('rbms-token-owner', 'rbms-user-owner', 'db8e37f451b3d38f879f8478b7e30d8ef3ee16d4f37a62e022fe1e51c35ba978', '게임', '2026-01-01');
