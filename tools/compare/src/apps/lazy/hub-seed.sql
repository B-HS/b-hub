INSERT INTO user (id, name, email, email_verified, role, banned, created_at, updated_at) VALUES
    ('compare-user-newcomer', 'newcomer', 'newcomer@example.test', 1, 'user', 0, '2026-01-01', '2026-01-01');

INSERT INTO account (id, account_id, provider_id, user_id, scope, created_at, updated_at) VALUES
    ('compare-account-newcomer', '2002', 'github', 'compare-user-newcomer', 'read:user', '2026-01-01', '2026-01-01');

INSERT INTO lazy_environments (user_id, recipe_id, pinned_version, custom_path, enabled, updated_at) VALUES
    ('compare-user-admin', 'go', 'go1.24.1', NULL, 1, '2026-01-01 00:00:00.001'),
    ('compare-user-admin', 'Bun', NULL, '/opt/bun', 0, '2026-01-02 00:00:00.000');

INSERT INTO lazy_custom_recipes (user_id, recipe_id, recipe_json, updated_at) VALUES
    ('compare-user-admin', 'my-tool', '{"category":"custom","displayName":"내 도구","id":"my-tool"}', '2026-01-01 00:00:00.000');
