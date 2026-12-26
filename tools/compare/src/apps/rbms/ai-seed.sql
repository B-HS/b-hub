-- What the cases about AI need besides seed.sql. The same for the new hub is in ai-hub-seed.sql.
INSERT INTO ai_credential (user_id, provider, ciphertext, iv, auth_tag, wrapped_dek, dek_iv, dek_tag, kek_version, key_hint, model, created_at, updated_at, last_validated_at) VALUES
    ('rbms-user-owner', 'anthropic', 'A12OaesxqzGe7r8KbrKImMOp3xHmcQ==', 'JE2QHrEQVx8c0Akw', 'uP3feVPFGxvDwrhHa4qv8g==', 'eG80+0LYR/pONQNG5p+iMUAbIDV1omnlyoBYghP2jck=', 'UBS1kpYMDOTGbukD', 'hqLUqTNEtXq6K/IvnEh2nA==', 'v1', '6789', 'claude-old', '2026-01-05', 1767571200000, 1767571200000);

INSERT INTO ai_usage (user_id, day, calls, input_tokens, output_tokens, cached_input_tokens) VALUES
    ('rbms-user-owner', DATE_FORMAT(UTC_DATE(), '%Y-%m-%d'), 2, 1200, 300, 100),
    ('rbms-user-owner', '2025-12-31', 5, 5, 5, 5),
    ('rbms-user-admin', DATE_FORMAT(UTC_DATE(), '%Y-%m-%d'), 1, 1, 1, 1);
