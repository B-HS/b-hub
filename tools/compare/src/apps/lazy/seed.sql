INSERT INTO lazyenv_users (id, login, created_at) VALUES ('1001', 'owner', 1767225600000);

INSERT INTO lazyenv_environments (user_id, recipe_id, pinned_version, custom_path, enabled, updated_at) VALUES
    ('1001', 'go', 'go1.24.1', NULL, 1, 1767225600001),
    ('1001', 'Bun', NULL, '/opt/bun', 0, 1767312000000);

INSERT INTO lazyenv_custom_recipes (user_id, recipe_id, recipe_json, updated_at) VALUES
    ('1001', 'my-tool', '{"category":"custom","displayName":"내 도구","id":"my-tool"}', 1767225600000);
