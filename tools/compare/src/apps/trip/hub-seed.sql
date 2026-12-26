-- The sample data of the hub has somebody with the same email.
DELETE FROM user WHERE email = 'other@example.test';

INSERT INTO user (id, name, email, email_verified, role) VALUES
    ('0a000000-0000-4000-8000-000000000001', 'owner', 'owner@example.test', 1, 'user'),
    ('0a000000-0000-4000-8000-000000000002', 'other', 'other@example.test', 1, 'user');

INSERT INTO session (id, expires_at, token, created_at, updated_at, user_id) VALUES
    ('0b000000-0000-4000-8000-000000000001', '2036-01-01', 'TripSessionTokenOwner00000000001', '2026-01-01', '2026-01-01', '0a000000-0000-4000-8000-000000000001'),
    ('0b000000-0000-4000-8000-000000000002', '2036-01-01', 'TripSessionTokenOther00000000001', '2026-01-01', '2026-01-01', '0a000000-0000-4000-8000-000000000002');

INSERT INTO trip_profile (user_id, name, username, display_username, created_at, updated_at) VALUES
    ('0a000000-0000-4000-8000-000000000001', 'owner', 'owner', 'Owner', '2026-01-01', '2026-01-01'),
    ('0a000000-0000-4000-8000-000000000002', 'other', 'other', '다른 "사용자"', '2026-01-02', '2026-01-02');

UPDATE domain_switch SET mode = 'on' WHERE domain = 'trip';
