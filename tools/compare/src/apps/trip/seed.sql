INSERT INTO trip_user (id, name, email, email_verified, username, display_username, role, created_at, updated_at) VALUES
    ('0a000000-0000-4000-8000-000000000001', 'owner', 'owner@example.test', 1, 'owner', 'Owner', 'user', '2026-01-01', '2026-01-01'),
    ('0a000000-0000-4000-8000-000000000002', 'other', 'other@example.test', 1, 'other', '다른 "사용자"', 'user', '2026-01-02', '2026-01-02');

INSERT INTO trip_session (id, expires_at, token, created_at, updated_at, user_id) VALUES
    ('0b000000-0000-4000-8000-000000000001', '2036-01-01', 'TripSessionTokenOwner00000000001', '2026-01-01', '2026-01-01', '0a000000-0000-4000-8000-000000000001'),
    ('0b000000-0000-4000-8000-000000000002', '2036-01-01', 'TripSessionTokenOther00000000001', '2026-01-01', '2026-01-01', '0a000000-0000-4000-8000-000000000002');
