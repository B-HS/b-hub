-- What the cases about AI need besides hub-seed.sql. The same for the original is in ai-seed.sql.
-- The hub keeps the key for all applications, encrypted with AI_ENCRYPTION_KEY of config.ts.
INSERT INTO ai_providers (user_id, provider, auth_type, credentials, key_hint, checked_at, created_at, updated_at) VALUES
    ('compare-user-normal', 'anthropic', 'apikey', 'v2:BD7Tlk0EXjJciXt16Ye5ulMk3748Et1snPF4A9k7HayTK/MmoP2AVHBN2TaNhtY1kSUos0w1kgX+hgq8N9CbHyg6SRZF4OenQbNBYNxhFQ==', '6789', '2026-01-05', '2026-01-05', '2026-01-05');
INSERT INTO rbms_ai_model (account_id, provider, model) VALUES ('rbms-user-owner', 'anthropic', 'claude-old');

INSERT INTO ai_usage (user_id, consumer, day, calls, input_tokens, output_tokens, cached_input_tokens) VALUES
    ('compare-user-normal', 'rbms', DATE_FORMAT(UTC_DATE(), '%Y-%m-%d'), 2, 1200, 300, 100),
    ('compare-user-normal', 'rbms', '2025-12-31', 5, 5, 5, 5),
    ('compare-user-admin', 'rbms', DATE_FORMAT(UTC_DATE(), '%Y-%m-%d'), 1, 1, 1, 1);
