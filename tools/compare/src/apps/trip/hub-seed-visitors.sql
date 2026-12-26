-- The same as seed-visitors.sql in the tables of the new hub.
INSERT INTO user (id, name, email, email_verified, role) VALUES
    ('0a000000-0000-4000-8000-000000000003', 'unverified', 'unverified@example.test', 0, 'user');

INSERT INTO trip_profile (user_id, name, username, display_username, created_at, updated_at) VALUES
    ('0a000000-0000-4000-8000-000000000003', 'unverified', 'unverified', 'unverified', '2026-01-03', '2026-01-03');

INSERT INTO session (id, expires_at, token, created_at, updated_at, user_id) VALUES
    ('0b000000-0000-4000-8000-000000000003', '2036-01-01', 'TripSessionTokenUnver00000000001', '2026-01-01', '2026-01-01', '0a000000-0000-4000-8000-000000000003');

INSERT INTO trip_trip (id, owner_id, title, destination, start_date, end_date, created_at, updated_at) VALUES
    ('0c000000-0000-4000-8000-000000000001', '0a000000-0000-4000-8000-000000000001', '초대한 여행', 'Osaka', '2026-05-01', '2026-05-02', '2026-01-04', '2026-01-04'),
    ('0c000000-0000-4000-8000-000000000002', '0a000000-0000-4000-8000-000000000001', '초대한 둘째 여행', 'Kyoto', '2026-05-03', '2026-05-04', '2026-01-05', '2026-01-05');

INSERT INTO trip_member (trip_id, user_id, role, created_at) VALUES
    ('0c000000-0000-4000-8000-000000000001', '0a000000-0000-4000-8000-000000000001', 'owner', '2026-01-04'),
    ('0c000000-0000-4000-8000-000000000002', '0a000000-0000-4000-8000-000000000001', 'owner', '2026-01-05'),
    ('0c000000-0000-4000-8000-000000000002', '0a000000-0000-4000-8000-000000000002', 'viewer', '2026-01-05');

INSERT INTO trip_invite (id, trip_id, email, role, invited_by, accepted_at, created_at) VALUES
    ('0d000000-0000-4000-8000-000000000001', '0c000000-0000-4000-8000-000000000001', 'other@example.test', 'viewer', '0a000000-0000-4000-8000-000000000001', NULL, '2026-01-04'),
    ('0d000000-0000-4000-8000-000000000002', '0c000000-0000-4000-8000-000000000002', 'other@example.test', 'editor', '0a000000-0000-4000-8000-000000000001', NULL, '2026-01-05'),
    ('0d000000-0000-4000-8000-000000000003', '0c000000-0000-4000-8000-000000000001', 'unverified@example.test', 'editor', '0a000000-0000-4000-8000-000000000001', NULL, '2026-01-04');
