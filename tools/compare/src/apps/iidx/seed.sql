INSERT INTO user (id, name, email, email_verified, role, image, created_at, updated_at) VALUES
    ('0a000000-0000-4000-8000-000000000001', '주인', 'owner@example.test', 0, 'user', NULL, 1767225600000, 1767225600000),
    ('0a000000-0000-4000-8000-000000000002', 'Other "User"', 'other@example.test', 0, 'user', NULL, 1767312000000, 1767312000000),
    ('0a000000-0000-4000-8000-000000000003', '관리자', 'admin@example.test', 1, 'admin', NULL, 1767398400000, 1767398400000);

INSERT INTO session (id, expires_at, token, created_at, updated_at, ip_address, user_agent, user_id) VALUES
    ('0b000000-0000-4000-8000-000000000001', 2082758400000, 'IidxSessionTokenOwner00000000001', 1767225600000, 1767225600000, NULL, NULL, '0a000000-0000-4000-8000-000000000001'),
    ('0b000000-0000-4000-8000-000000000002', 2082758400000, 'IidxSessionTokenOther00000000001', 1767225600000, 1767225600000, NULL, NULL, '0a000000-0000-4000-8000-000000000002'),
    ('0b000000-0000-4000-8000-000000000003', 2082758400000, 'IidxSessionTokenAdmin00000000001', 1767225600000, 1767225600000, NULL, NULL, '0a000000-0000-4000-8000-000000000003'),
    ('0b000000-0000-4000-8000-000000000004', 1767225700000, 'IidxSessionTokenExpired000000001', 1767225600000, 1767225600000, NULL, NULL, '0a000000-0000-4000-8000-000000000001');

-- The password is `correct horse battery`.
INSERT INTO account (id, account_id, provider_id, user_id, password, created_at, updated_at) VALUES
    ('0e000000-0000-4000-8000-000000000001', '0a000000-0000-4000-8000-000000000001', 'credential', '0a000000-0000-4000-8000-000000000001', 'a2eaafe6ade17f05dfecaaf04c5fc32b:53df03b50b8d63578f641c1ab2eb7f0ed23f5729ada3fa47cb81207b60bc6319a6f1339b33d479f94c3354eeedc2a925fade9dedb609211385996094aa8c86b1', 1767225600000, 1767225600000);

INSERT INTO user_profile (user_id, handle, bio, avatar_key, is_public, created_at, updated_at) VALUES
    ('0a000000-0000-4000-8000-000000000001', 'owner', '소개', NULL, 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
    ('0a000000-0000-4000-8000-000000000002', 'other', '', NULL, 0, '2026-01-02T00:00:00.000Z', '2026-01-02T00:00:00.000Z'),
    ('0a000000-0000-4000-8000-000000000003', 'admin', '', NULL, 1, '2026-01-03T00:00:00.000Z', '2026-01-03T00:00:00.000Z');

INSERT INTO catalog_source (id, updated_at, fetched_at, chart_count, url, revision, last_attempt_at) VALUES
    ('primary', '2026-01-01', '2026-01-02T00:00:00.000Z', 2, 'https://example.test/list', 1, '2026-01-02T00:00:00.000Z');

INSERT INTO catalog_charts (id, title, difficulty, version, normal_rank, hard_rank, normal_personal, hard_personal, is_active) VALUES
    ('chart-11111111111111111111111111111111', '첫 곡', 'A', '1', 'S', 'A+', 0, 1, 1),
    ('chart-22222222222222222222222222222222', 'Second "Song"', 'L', '30', NULL, 'F', 0, 0, 1),
    ('chart-33333333333333333333333333333333', '사라진 곡', 'A', '2', 'B', 'B', 0, 0, 0);

INSERT INTO user_record (user_id, chart_id, lamp, score_grade, memo, updated_at, ex_score, miss_count, source) VALUES
    ('0a000000-0000-4000-8000-000000000001', 'chart-11111111111111111111111111111111', 'CLEAR', 'AA', '메모', '2026-01-04T00:00:00.000Z', 1500, 12, 'eamusement');

INSERT INTO board_post (id, author_id, kind, title, content, comment_count, created_at, updated_at) VALUES
    ('0c000000-0000-4000-8000-000000000001', '0a000000-0000-4000-8000-000000000003', 'notice', '공지', '{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"안녕하세요"}]}]}', 1, '2026-01-05T00:00:00.000Z', '2026-01-05T00:00:00.000Z');

INSERT INTO board_comment (id, post_id, author_id, content, created_at) VALUES
    ('0d000000-0000-4000-8000-000000000001', '0c000000-0000-4000-8000-000000000001', '0a000000-0000-4000-8000-000000000001', '댓글', '2026-01-06T00:00:00.000Z');
