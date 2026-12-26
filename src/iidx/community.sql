INSERT INTO iidx_record (account_id, chart_id, lamp, updated_at) VALUES ('{account}', 'chart-1', 'CLEAR', NOW());
INSERT INTO iidx_import (id, account_id, channel, game_version, style, generated_at, received_count, matched_count, changed_count, created_at)
    VALUES (1, '{account}', 'web', 33, 0, NOW(), 1, 1, 1, NOW());
INSERT INTO iidx_record_history (account_id, chart_id, lamp, source, import_id, recorded_at) VALUES ('{account}', 'chart-1', 'CLEAR', 'eamusement', 1, NOW());
INSERT INTO iidx_record_revision (account_id, revision, updated_at) VALUES ('{account}', 1, NOW());
INSERT INTO iidx_display_preference (account_id, updated_at) VALUES ('{account}', NOW());
INSERT INTO iidx_post (id, author_id, kind, title, content, comment_count, created_at, updated_at) VALUES
    ('own-post', '{account}', 'general', '내 글', '{"src":"/api/files/board/00000000-0000-4000-8000-000000000002.png"}', 1, NOW(), NOW()),
    ('post-of-another', '0a000000-0000-4000-8000-000000000002', 'general', '남의 글', '{"src":"/api/files/board/00000000-0000-4000-8000-000000000003.png"}', 3, NOW(), NOW());
INSERT INTO iidx_comment (id, post_id, author_id, content, created_at) VALUES
    ('comment-1', 'own-post', '0a000000-0000-4000-8000-000000000002', '1', NOW()),
    ('comment-2', 'post-of-another', '{account}', '2', NOW()),
    ('comment-3', 'post-of-another', '0a000000-0000-4000-8000-000000000002', '3', NOW()),
    ('comment-4', 'post-of-another', '0a000000-0000-4000-8000-000000000002', '4', NOW());
INSERT INTO iidx_file (`key`, owner_id, purpose, content_type, size, created_at) VALUES
    ('avatar/00000000-0000-4000-8000-000000000001.png', '{account}', 'avatar', 'image/png', 1, NOW()),
    ('board/00000000-0000-4000-8000-000000000002.png', '{account}', 'board', 'image/png', 1, NOW()),
    ('board/00000000-0000-4000-8000-000000000003.png', '{account}', 'board', 'image/png', 1, NOW()),
    ('board/00000000-0000-4000-8000-000000000004.png', '0a000000-0000-4000-8000-000000000002', 'board', 'image/png', 1, NOW());
INSERT INTO iidx_follow (follower_id, followee_id, created_at) VALUES ('{account}', '0a000000-0000-4000-8000-000000000002', NOW()), ('0a000000-0000-4000-8000-000000000002', '{account}', NOW());
INSERT INTO iidx_block (blocker_id, blocked_id, created_at) VALUES ('{account}', '0a000000-0000-4000-8000-000000000002', NOW()), ('0a000000-0000-4000-8000-000000000002', '{account}', NOW());
