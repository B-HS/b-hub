-- The same as seed-community.sql in the tables of the new hub.
INSERT INTO user (id, name, email, email_verified, role) VALUES
    ('0a000000-0000-4000-8000-000000000004', 'admin', 'trip-admin@example.test', 1, 'admin'),
    ('0a000000-0000-4000-8000-000000000005', 'target', 'target@example.test', 1, 'user');

INSERT INTO trip_profile (user_id, name, username, display_username, created_at, updated_at) VALUES
    ('0a000000-0000-4000-8000-000000000004', 'admin', 'admin', 'admin', '2026-01-04', '2026-01-04'),
    ('0a000000-0000-4000-8000-000000000005', 'target', 'target', 'target', '2026-01-05', '2026-01-05');

INSERT INTO session (id, expires_at, token, created_at, updated_at, user_id) VALUES
    ('0b000000-0000-4000-8000-000000000004', '2036-01-01', 'TripSessionTokenAdmin00000000001', '2026-01-01', '2026-01-01', '0a000000-0000-4000-8000-000000000004'),
    ('0b000000-0000-4000-8000-000000000005', '2036-01-01', 'TripSessionTokenTarge00000000001', '2026-01-01', '2026-01-01', '0a000000-0000-4000-8000-000000000005');

INSERT INTO trip_trip (id, owner_id, title, destination, start_date, end_date, is_public, share_slug, like_count, created_at, updated_at) VALUES
    ('0c000000-0000-4000-8000-000000000003', '0a000000-0000-4000-8000-000000000001', '공개 여행', 'Osaka', '2026-05-01', '2026-05-02', TRUE, 'public-trip', 1, '2026-01-06', '2026-01-06'),
    ('0c000000-0000-4000-8000-000000000004', '0a000000-0000-4000-8000-000000000005', '다른 공개 여행', 'Kyoto', CURRENT_DATE, CURRENT_DATE, TRUE, 'other-trip', 0, '2026-01-07', '2026-01-07');

INSERT INTO trip_like (trip_id, user_id, created_at) VALUES ('0c000000-0000-4000-8000-000000000003', '0a000000-0000-4000-8000-000000000002', '2026-01-08');

INSERT INTO trip_post (id, board_id, author_id, title, body, excerpt, trip_id, view_count, like_count, comment_count, created_at, updated_at, deleted_at) VALUES
    ('0e000000-0000-4000-8000-000000000001', 'fe7837bb-0f4e-4eb7-9c17-8b0c99ca9520', '0a000000-0000-4000-8000-000000000001', '자유 글 100%', '{"type":"doc","content":[{"type":"heading","attrs":{"level":2},"content":[{"type":"text","text":"큰 제목"}]},{"type":"paragraph","content":[{"type":"text","text":"굵게","marks":[{"type":"bold"}]},{"type":"hardBreak"},{"type":"text","text":"링크","marks":[{"type":"link","attrs":{"href":"https://example.test","target":"_blank","rel":"noopener noreferrer nofollow","class":null,"title":null}}]}]},{"type":"orderedList","attrs":{"start":3,"type":null},"content":[{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"항목"}]}]}]},{"type":"codeBlock","attrs":{"language":null},"content":[{"type":"text","text":"a = 1"}]},{"type":"image","attrs":{"src":"https://images.example.test/uploads/post/2026/a.png","alt":null,"title":null,"width":null,"height":null}},{"type":"youtube","attrs":{"src":"https://www.youtube.com/watch?v=dQw4w9WgXcQ","start":0,"width":640,"height":360}}]}', '큰 제목 굵게 링크 항목', '0c000000-0000-4000-8000-000000000003', 3, 1, 0, '2026-01-10', '2026-01-11', NULL),
    ('0e000000-0000-4000-8000-000000000002', '927f0e2b-cc33-4e77-b5c2-a2e5b1420e0f', '0a000000-0000-4000-8000-000000000001', '질문', '{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"질문"}]}]}', '질문', NULL, 0, 0, 3, '2026-01-12', '2026-01-12', NULL),
    ('0e000000-0000-4000-8000-000000000003', '3f624b16-c592-4a5e-a9f0-904cd610a53f', '0a000000-0000-4000-8000-000000000005', '후기', '{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"후기"}]}]}', '후기', '0c000000-0000-4000-8000-000000000004', 0, 0, 1, '2026-01-13', '2026-01-13', NULL),
    ('0e000000-0000-4000-8000-000000000004', 'fe7837bb-0f4e-4eb7-9c17-8b0c99ca9520', '0a000000-0000-4000-8000-000000000001', '지운 글', '{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"지운 글"}]}]}', '지운 글', NULL, 0, 0, 0, '2026-01-14', '2026-01-14', '2026-01-15');

INSERT INTO trip_post_like (user_id, post_id, created_at) VALUES ('0a000000-0000-4000-8000-000000000002', '0e000000-0000-4000-8000-000000000001', '2026-01-10');

INSERT INTO trip_comment (id, post_id, author_id, parent_id, body, created_at, updated_at) VALUES
    ('0f000000-0000-4000-8000-000000000001', '0e000000-0000-4000-8000-000000000002', '0a000000-0000-4000-8000-000000000002', NULL, '첫 답', '2026-01-13', '2026-01-13'),
    ('0f000000-0000-4000-8000-000000000002', '0e000000-0000-4000-8000-000000000002', '0a000000-0000-4000-8000-000000000005', NULL, '둘째 답', '2026-01-14', '2026-01-14'),
    ('0f000000-0000-4000-8000-000000000003', '0e000000-0000-4000-8000-000000000002', '0a000000-0000-4000-8000-000000000001', '0f000000-0000-4000-8000-000000000001', '답글', '2026-01-15', '2026-01-15'),
    ('0f000000-0000-4000-8000-000000000004', '0e000000-0000-4000-8000-000000000003', '0a000000-0000-4000-8000-000000000002', NULL, '후기의 댓글', '2026-01-16', '2026-01-16');
