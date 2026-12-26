-- The same accounts as in seed.sql. `owner` and `other` signed in with a password, and `admin` came through the hub.
INSERT INTO iidx_account (id, user_id, email, password, name, linked_at, created_at, updated_at) VALUES
    ('0a000000-0000-4000-8000-000000000001', NULL, 'owner@example.test', 'a2eaafe6ade17f05dfecaaf04c5fc32b:53df03b50b8d63578f641c1ab2eb7f0ed23f5729ada3fa47cb81207b60bc6319a6f1339b33d479f94c3354eeedc2a925fade9dedb609211385996094aa8c86b1', '주인', NULL, '2026-01-01', '2026-01-01'),
    ('0a000000-0000-4000-8000-000000000002', NULL, 'other@example.test', NULL, 'Other "User"', NULL, '2026-01-02', '2026-01-02'),
    ('0a000000-0000-4000-8000-000000000003', 'compare-user-admin', 'admin@example.test', NULL, '관리자', '2026-01-03', '2026-01-03', '2026-01-03');

INSERT INTO site_session (token_hash, site, user_id, hub_session_id, account_id, expires_at) VALUES
    (SHA2('IidxSessionTokenOwner00000000001', 256), 'iidx', NULL, NULL, '0a000000-0000-4000-8000-000000000001', '2036-01-01'),
    (SHA2('IidxSessionTokenOther00000000001', 256), 'iidx', NULL, NULL, '0a000000-0000-4000-8000-000000000002', '2036-01-01'),
    (SHA2('IidxSessionTokenAdmin00000000001', 256), 'iidx', 'compare-user-admin', 'compare-session-admin', NULL, '2036-01-01'),
    (SHA2('IidxSessionTokenExpired000000001', 256), 'iidx', NULL, NULL, '0a000000-0000-4000-8000-000000000001', '2026-01-01 00:01:40');

INSERT INTO iidx_profile (account_id, handle, bio, avatar_key, is_public, created_at, updated_at) VALUES
    ('0a000000-0000-4000-8000-000000000001', 'owner', '소개', NULL, 1, '2026-01-01', '2026-01-01'),
    ('0a000000-0000-4000-8000-000000000002', 'other', '', NULL, 0, '2026-01-02', '2026-01-02'),
    ('0a000000-0000-4000-8000-000000000003', 'admin', '', NULL, 1, '2026-01-03', '2026-01-03');

INSERT INTO iidx_catalog_source (id, updated_on, fetched_at, chart_count, url, revision, last_attempt_at) VALUES
    ('primary', '2026-01-01', '2026-01-02', 2, 'https://example.test/list', 1, '2026-01-02');

INSERT INTO iidx_chart (id, title, difficulty, version, normal_rank, hard_rank, normal_personal, hard_personal, is_active) VALUES
    ('chart-11111111111111111111111111111111', '첫 곡', 'A', '1', 'S', 'A+', 0, 1, 1),
    ('chart-22222222222222222222222222222222', 'Second "Song"', 'L', '30', NULL, 'F', 0, 0, 1),
    ('chart-33333333333333333333333333333333', '사라진 곡', 'A', '2', 'B', 'B', 0, 0, 0);

INSERT INTO iidx_record (account_id, chart_id, lamp, score_grade, memo, updated_at, ex_score, miss_count, source) VALUES
    ('0a000000-0000-4000-8000-000000000001', 'chart-11111111111111111111111111111111', 'CLEAR', 'AA', '메모', '2026-01-04', 1500, 12, 'eamusement');

INSERT INTO iidx_post (id, author_id, kind, title, content, comment_count, created_at, updated_at) VALUES
    ('0c000000-0000-4000-8000-000000000001', '0a000000-0000-4000-8000-000000000003', 'notice', '공지', '{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"안녕하세요"}]}]}', 1, '2026-01-05', '2026-01-05');

INSERT INTO iidx_comment (id, post_id, author_id, content, created_at) VALUES
    ('0d000000-0000-4000-8000-000000000001', '0c000000-0000-4000-8000-000000000001', '0a000000-0000-4000-8000-000000000001', '댓글', '2026-01-06');
