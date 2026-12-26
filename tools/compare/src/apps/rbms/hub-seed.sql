-- The same players as in seed.sql in the tables of the new hub, linked to users of the hub who are signed in to the pages.
INSERT INTO rbms_account (id, user_id, login_id, name, email, linked_at, created_at, updated_at) VALUES
    ('rbms-user-owner', 'compare-user-normal', 'owner', '주인', 'owner@example.test', '2026-01-01', '2026-01-01', '2026-01-01'),
    ('rbms-user-admin', 'compare-user-admin', 'admin', '관리자', 'admin@example.test', '2026-01-01', '2026-01-02', '2026-01-02');

INSERT INTO rbms_api_token (id, account_id, token_hash, label, created_at) VALUES
    ('rbms-token-owner', 'rbms-user-owner', 'db8e37f451b3d38f879f8478b7e30d8ef3ee16d4f37a62e022fe1e51c35ba978', '게임', '2026-01-01');

INSERT INTO session (id, token, user_id, expires_at, created_at, updated_at) VALUES
    ('hub-owner', 'hub-session-owner', 'compare-user-normal', '2036-01-01', NOW(), NOW()),
    ('hub-admin', 'hub-session-admin', 'compare-user-admin', '2036-01-01', NOW(), NOW());
INSERT INTO site_session (token_hash, site, user_id, hub_session_id, expires_at)
    SELECT SHA2(id, 256), 'rbms', user_id, id, expires_at FROM session WHERE id IN ('hub-owner', 'hub-admin');
