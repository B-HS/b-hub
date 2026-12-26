-- The accounts keep the ids and passwords of the original. Only two of them are linked to users of the hub.
INSERT INTO iidx_account (id, user_id, email, password, name, linked_at, created_at, updated_at) VALUES
    ('0a000000-0000-4000-8000-000000000001', 'compare-user-normal', 'owner@example.test', 'a2eaafe6ade17f05dfecaaf04c5fc32b:53df03b50b8d63578f641c1ab2eb7f0ed23f5729ada3fa47cb81207b60bc6319a6f1339b33d479f94c3354eeedc2a925fade9dedb609211385996094aa8c86b1', '주인', '2026-01-02', '2026-01-01', '2026-01-01'),
    ('0a000000-0000-4000-8000-000000000002', NULL, 'free@example.test', 'eb913a4bcab5e96cec633a0273cc2605:9bf03f49ad94f934c3547fc652dbfddad6f37bc40359b268abb708e4729308f3a2051abb3e2188d901f949e28a1c8539a8f9ebd284da88d96218e6e8dc60b584', 'Free "User"', NULL, '2026-01-02', '2026-01-02'),
    ('0a000000-0000-4000-8000-000000000003', 'compare-user-admin', 'admin@example.test', 'a2eaafe6ade17f05dfecaaf04c5fc32b:53df03b50b8d63578f641c1ab2eb7f0ed23f5729ada3fa47cb81207b60bc6319a6f1339b33d479f94c3354eeedc2a925fade9dedb609211385996094aa8c86b1', '관리자', '2026-01-02', '2026-01-03', '2026-01-03'),
    ('0a000000-0000-4000-8000-000000000004', NULL, 'social@example.test', NULL, '비밀번호 없음', NULL, '2026-01-04', '2026-01-04');
INSERT INTO iidx_profile (account_id, handle, created_at, updated_at) VALUES
    ('0a000000-0000-4000-8000-000000000001', 'owner', '2026-01-01', '2026-01-01'),
    ('0a000000-0000-4000-8000-000000000002', 'free', '2026-01-02', '2026-01-02'),
    ('0a000000-0000-4000-8000-000000000003', 'admin', '2026-01-03', '2026-01-03');

INSERT INTO iidx_chart (id, title, difficulty, version, normal_personal, hard_personal, is_active) VALUES
    ('chart-11111111111111111111111111111111', '같은 곡', 'L', '1', 0, 0, 1),
    ('chart-22222222222222222222222222222222', '같은 곡', 'A', '1', 0, 0, 1),
    ('chart-33333333333333333333333333333333', '같은 곡', 'H', '1', 0, 0, 1),
    ('chart-00000000000000000000000000000000', '다른 곡', 'A', '1', 0, 0, 1);

-- Users of the hub who are signed in to the pages. The id of the session is the value of the cookie.
INSERT INTO session (id, token, user_id, expires_at, created_at, updated_at, impersonated_by) VALUES
    ('hub-owner', 'hub-session-owner', 'compare-user-normal', NOW() + INTERVAL 7 DAY, NOW(), NOW(), NULL),
    ('hub-owner-stale', 'hub-session-owner-stale', 'compare-user-normal', NOW() + INTERVAL 7 DAY, NOW() - INTERVAL 2 DAY, NOW(), NULL),
    ('hub-admin', 'hub-session-admin', 'compare-user-admin', NOW() + INTERVAL 7 DAY, NOW(), NOW(), NULL),
    ('hub-other', 'hub-session-other', 'compare-user-other', NOW() + INTERVAL 7 DAY, NOW(), NOW(), NULL),
    ('hub-looking', 'hub-session-looking', 'compare-user-normal', NOW() + INTERVAL 1 HOUR, NOW(), NOW(), 'compare-user-admin');
INSERT INTO site_session (token_hash, site, user_id, hub_session_id, expires_at)
    SELECT SHA2(id, 256), 'iidx', user_id, id, expires_at FROM session WHERE id LIKE 'hub-%';
