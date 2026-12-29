INSERT INTO `user` (`id`, `name`, `email`, `email_verified`, `image`, `created_at`, `updated_at`, `role`, `banned`) VALUES
    ('compare-user-admin', '관리자', 'admin@example.test', 1, 'https://example.test/admin.png', '2026-01-01 00:00:00.000', '2026-01-02 03:04:05.678', 'admin', 0),
    ('compare-user-normal', '일반 사용자', 'user@example.test', 1, NULL, '2026-01-03 00:00:00.000', '2026-01-03 00:00:00.000', 'user', 0),
    ('compare-user-other', 'Other "User" & <b>', 'other@example.test', 0, NULL, '2026-01-04 00:00:00.000', '2026-01-04 00:00:00.000', NULL, 0);

INSERT INTO `session` (`id`, `expires_at`, `token`, `created_at`, `updated_at`, `ip_address`, `user_agent`, `user_id`) VALUES
    ('compare-session-admin', '2036-01-01 00:00:00.000', 'compare-session-token-admin-0001', '2026-01-05 00:00:00.000', '2026-01-05 00:00:00.000', '203.0.113.1', 'compare', 'compare-user-admin'),
    ('compare-session-user', '2036-01-01 00:00:00.000', 'compare-session-token-user-00001', '2026-01-05 00:00:00.000', '2026-01-05 00:00:00.000', NULL, NULL, 'compare-user-normal'),
    ('compare-session-other', '2036-01-01 00:00:00.000', 'compare-session-token-other-0001', '2026-01-05 00:00:00.000', '2026-01-05 00:00:00.000', '', '', 'compare-user-other'),
    ('compare-session-expired', '2026-01-06 00:00:00.000', 'compare-session-token-expired-01', '2026-01-05 00:00:00.000', '2026-01-05 00:00:00.000', NULL, NULL, 'compare-user-normal');

INSERT INTO `account` (`id`, `account_id`, `provider_id`, `user_id`, `scope`, `created_at`, `updated_at`) VALUES
    ('compare-account-github', '1001', 'github', 'compare-user-admin', 'read:user,user:email', '2026-01-01 00:00:00.000', '2026-01-01 00:00:00.000'),
    ('compare-account-google', '2002', 'google', 'compare-user-admin', 'openid,email,profile', '2026-01-02 00:00:00.000', '2026-01-02 00:00:00.000');

INSERT INTO `categories` (`categoryId`, `category`, `isHide`) VALUES (1, '개발', 0), (2, '일상', 0), (3, '숨김', 1);

INSERT INTO `tags` (`tagId`, `tag`) VALUES (1, 'rust'), (2, '타입스크립트'), (3, '초안 전용'), (4, '글 없음');

INSERT INTO `posts` (`postId`, `categoryId`, `title`, `description`, `created_at`, `updated_at`, `published_at`, `revision`, `views`, `isPublished`, `isHide`, `isNotice`, `isComment`) VALUES
    (1, 1, '첫 글', '# 안녕하세요\n\n본문 **강조** 와 [링크](https://example.test) 입니다.', '2026-02-01 01:02:03', '2026-02-01 01:02:03', '2026-02-01 01:02:03', 1, 10, 1, 0, 0, 1),
    (2, 1, '공지 "따옴표" & <태그>', '공지 본문', '2026-02-02 00:00:00', '2026-02-03 00:00:00', '2026-02-02 00:00:00', 2, 20, 1, 0, 1, 0),
    (3, 2, '숨긴 글', '숨긴 본문', '2026-02-03 00:00:00', '2026-02-03 00:00:00', '2026-02-03 00:00:00', 1, 0, 1, 1, 0, 1),
    (4, NULL, '초안', '초안 본문', '2026-02-04 00:00:00', '2026-02-04 00:00:00', NULL, 0, 0, 0, 0, 0, 1),
    (5, 2, '예약 글', '예약 본문', '2026-02-05 00:00:00', '2026-02-05 00:00:00', '2036-02-05 00:00:00', 1, 0, 1, 0, 0, 1);

INSERT INTO `post_tags` (`postId`, `tagId`) VALUES (1, 1), (1, 2), (2, 1), (4, 3);

INSERT INTO `comments` (`commentId`, `postId`, `userId`, `comment`, `created_at`, `updated_at`, `isHide`) VALUES
    (1, 1, 'compare-user-normal', '좋은 글이네요', '2026-02-10 00:00:00', '2026-02-10 00:00:00', 0),
    (2, 1, 'compare-user-other', '비밀 댓글', '2026-02-11 00:00:00', '2026-02-11 00:00:00', 1);

INSERT INTO `api_token` (`id`, `user_id`, `token`, `name`, `expires_at`, `last_used_at`, `created_at`) VALUES
    (1, 'compare-user-admin', SHA2('api-token-admin', 256), '관리자 토큰', '2036-01-01 00:00:00.000', '2026-01-07 00:00:00.000', '2026-01-06 00:00:00.000'),
    (2, 'compare-user-normal', SHA2('api-token-user', 256), NULL, NULL, NULL, '2026-01-06 00:00:00.000');

INSERT INTO `resumes` (`id`, `user_id`, `type`, `title`, `data`, `is_public`, `created_at`, `updated_at`) VALUES
    (1, 'compare-user-admin', 'web', '관리자 웹', '{"profile": {"firstName": "관리"}, "count": 1.5}', 0, '2026-01-10 00:00:00.000', '2026-01-10 00:00:00.000'),
    (2, 'compare-user-normal', 'web', '사용자 웹', '{"profile": {"firstName": "사용"}}', 1, '2026-01-11 00:00:00.000', '2026-01-12 00:00:00.123'),
    (3, 'compare-user-normal', 'cv', '사용자 경력', '{"name": "이름"}', 0, '2026-01-13 00:00:00.000', '2026-01-13 00:00:00.000'),
    (4, 'compare-user-normal', 'resume', '사용자 이력', '{}', 0, '2026-01-14 00:00:00.000', '2026-01-14 00:00:00.000');

INSERT INTO `device_key` (`id`, `token`, `device_id`, `label`, `daily_limit`, `last_used_at`, `revoked_at`, `created_at`) VALUES
    (1, SHA2('device-key-named', 256), 'esp32-1', '거실', 2000, '2026-01-07 00:00:00.000', NULL, '2026-01-06 00:00:00.000'),
    (2, SHA2('device-key-anonymous', 256), NULL, NULL, 2000, NULL, NULL, '2026-01-07 00:00:00.000'),
    (3, SHA2('device-key-revoked', 256), 'esp32-2', NULL, 2000, NULL, '2026-01-08 00:00:00.000', '2026-01-08 00:00:00.000'),
    (4, SHA2('device-key-exhausted', 256), 'esp32-3', NULL, 1, NULL, NULL, '2026-01-09 00:00:00.000');

INSERT INTO `log_events` (`id`, `service`, `error_code`, `error_description`, `severity`, `category`, `device_id`, `source`, `correlation_id`, `occurred_at`, `resolved_at`, `details`, `ingest_ip`, `created_at`) VALUES
    (1, 'firmware', 'SENSOR', '센서 오류', 40, 'sensor', 'esp32-1', 'device', 'corr-seed', '2026-01-01 00:00:00.500', NULL, '{"b": 1, "aa": [1, 2.5]}', '203.0.113.5', '2036-01-05 00:00:00.000'),
    (2, 'firmware', 'WIFI', NULL, 30, NULL, 'esp32-1', 'device', NULL, NULL, '2026-01-02 00:00:00.000', NULL, NULL, '2036-01-04 00:00:00.000'),
    (3, 'b-hub-mail', 'MAIL_SEND_FAILED', '발송 실패', 40, NULL, 'esp32-3', 'server', NULL, NULL, NULL, NULL, NULL, '2036-01-03 00:00:00.000'),
    (4, 'b-hub-api', 'INFO', NULL, 20, NULL, NULL, 'server', NULL, NULL, NULL, NULL, NULL, DATE(NOW()) - INTERVAL 10 DAY),
    (5, 'b-hub-api', 'WARN', NULL, 30, NULL, NULL, 'server', NULL, NULL, NULL, NULL, NULL, DATE(NOW()) - INTERVAL 10 DAY),
    (6, 'b-hub-api', 'WARN_OLD', NULL, 30, NULL, NULL, 'server', NULL, NULL, NULL, NULL, NULL, DATE(NOW()) - INTERVAL 40 DAY),
    (7, 'b-hub-api', 'ERROR', NULL, 40, NULL, NULL, 'server', NULL, NULL, NULL, NULL, NULL, DATE(NOW()) - INTERVAL 40 DAY),
    (8, 'b-hub-api', 'ERROR_OLD', NULL, 50, NULL, NULL, 'server', NULL, NULL, NULL, NULL, NULL, DATE(NOW()) - INTERVAL 200 DAY);

INSERT INTO `weather_api_key` (`id`, `user_id`, `token`, `name`, `daily_limit`, `expires_at`, `last_used_at`, `created_at`) VALUES
    (1, 'compare-user-admin', SHA2('weather-key-active', 256), '거실 날씨', 1000, NULL, '2026-01-07 00:00:00.000', '2026-01-06 00:00:00.000'),
    (2, 'compare-user-normal', SHA2('weather-key-exhausted', 256), NULL, 1, '2036-01-01 00:00:00.000', NULL, '2026-01-06 00:00:00.000'),
    (3, 'compare-user-normal', SHA2('weather-key-expired', 256), '만료', 100, '2026-01-07 00:00:00.000', NULL, '2026-01-06 00:00:00.000');

INSERT INTO `weather_api_log` (`id`, `key_id`, `user_id`, `endpoint`, `status_code`, `created_at`) VALUES
    (1, 2, 'compare-user-normal', '/api/weather/current', 200, '2036-01-05 00:00:00'),
    (2, 1, 'compare-user-admin', '/api/weather/current', 200, '2026-01-05 00:00:00');

INSERT INTO `metrics_token` (`id`, `token`, `alias`, `scope`, `daily_limit`, `expires_at`, `last_used_at`, `revoked_at`, `created_at`) VALUES
    (1, SHA2('metrics-admin', 256), '관리', 'admin', 20000, NULL, '2026-01-07 00:00:00.000', NULL, '2026-01-06 00:00:00.000'),
    (2, SHA2('metrics-client', 256), '맥', 'client', 20000, '2036-01-01 00:00:00.000', NULL, NULL, '2026-01-07 00:00:00.000'),
    (3, SHA2('metrics-revoked', 256), '폐기', 'admin', 20000, NULL, NULL, '2026-01-08 00:00:00.000', '2026-01-08 00:00:00.000'),
    (4, SHA2('metrics-expired', 256), '만료', 'admin', 20000, '2026-01-09 00:00:00.000', NULL, NULL, '2026-01-09 00:00:00.000'),
    (5, SHA2('metrics-exhausted', 256), '한도', 'client', 1, NULL, NULL, NULL, '2026-01-10 00:00:00.000');

INSERT INTO `user` (`id`, `name`, `email`, `email_verified`, `image`, `created_at`, `updated_at`, `role`, `banned`, `ban_reason`, `ban_expires`) VALUES
    ('compare-user-banned', '차단된 사용자', 'banned@example.test', 1, NULL, '2026-01-05 00:00:00.000', '2026-01-05 00:00:00.000', 'user', 1, '도배', NULL),
    ('compare-user-released', '차단이 끝난 사용자', 'released@example.test', 1, NULL, '2026-01-06 00:00:00.000', '2026-01-06 00:00:00.000', 'user', 1, '도배', '2026-01-07 00:00:00.000');

INSERT INTO `account` (`id`, `account_id`, `provider_id`, `user_id`, `scope`, `created_at`, `updated_at`) VALUES
    ('compare-account-banned', '3003', 'github', 'compare-user-banned', 'read:user,user:email', '2026-01-05 00:00:00.000', '2026-01-05 00:00:00.000'),
    ('compare-account-released', '4004', 'github', 'compare-user-released', 'read:user,user:email', '2026-01-06 00:00:00.000', '2026-01-06 00:00:00.000');

INSERT INTO `session` (`id`, `expires_at`, `token`, `created_at`, `updated_at`, `ip_address`, `user_agent`, `user_id`) VALUES
    ('compare-session-stale', DATE(NOW()) + INTERVAL 5 DAY, 'compare-session-token-stale-0001', '2026-01-05 00:00:00.000', '2026-01-05 00:00:00.000', NULL, NULL, 'compare-user-normal'),
    ('compare-session-banned', '2036-01-01 00:00:00.000', 'compare-session-token-banned-001', '2026-01-05 00:00:00.000', '2026-01-05 00:00:00.000', NULL, NULL, 'compare-user-banned');

INSERT INTO `image_assets` (`id`, `r2_key`, `bucket`, `mime_type`, `size_bytes`, `width`, `height`, `uploaded_by`, `created_at`, `updated_at`) VALUES
    ('11111111-1111-4111-8111-111111111111', '11111111-1111-4111-8111-111111111111.webp', 'compare-bucket', 'image/webp', 1000, 640, 480, 'compare-user-admin', '2026-02-01 00:00:00', '2026-02-01 00:00:00'),
    ('22222222-2222-4222-8222-222222222222', 'blog/22222222-2222-4222-8222-222222222222.webp', 'compare-bucket', 'image/webp', 2000, NULL, NULL, 'compare-user-admin', '2026-02-02 00:00:00', '2026-02-02 00:00:00'),
    ('33333333-3333-4333-8333-333333333333', 'messages/33333333.webp', 'compare-bucket', 'image/webp', 3000, 100, 200, NULL, '2026-02-03 00:00:00', '2026-02-03 00:00:00'),
    ('44444444-4444-4444-8444-444444444444', 'elsewhere/4.webp', 'compare-bucket', 'image/webp', 4000, 1, 2, 'compare-user-normal', '2026-02-04 00:00:00', '2026-02-04 00:00:00');

INSERT INTO `posts` (`postId`, `categoryId`, `title`, `description`, `created_at`, `updated_at`, `published_at`, `revision`, `views`, `isPublished`, `isHide`, `isNotice`, `isComment`) VALUES
    (6, 2, '100% 완성_글', CONCAT('![그림](https://blogimg.gumyo.net/11111111-1111-4111-8111-111111111111.webp "제목")\n<img src="https://blogimg.gumyo.net/blog/22222222-2222-4222-8222-222222222222.webp">\n![밖](https://example.test/a.png)\n\n```ts\nconst a = 1\n```\n\n| 이름 | 값 |\n| --- | :-: |\n| 가 | 1 |\n\n- [ ] 할 일\n1. 하나\n> 인용 https://example.test/b 끝 <b>굵게</b> ~~취소~~ `코드`\n\n', REPEAT('긴 본문입니다. ', 200)), '2026-02-06 00:00:00', '2026-02-06 00:00:00', '2026-02-02 00:00:00', 0, 3, 1, 0, 0, 1),
    (7, 1, '지울 글', '지울 본문', '2026-02-07 00:00:00', '2026-02-07 00:00:00', '2026-02-07 00:00:00', 0, 0, 1, 0, 0, 1);

INSERT INTO `post_tags` (`postId`, `tagId`) VALUES (6, 2), (6, 3), (7, 1);

INSERT INTO `post_drafts` (`post_id`, `title`, `description`, `category_id`, `tag_ids`, `is_notice`, `is_hide`, `is_comment`, `revision`, `base_revision`, `saved_at`, `created_at`) VALUES
    (2, '공지 수정안', '공지 수정 본문', 2, '[2, 3]', 1, 0, 1, 3, 1, '2026-02-08 00:00:00', '2026-02-07 00:00:00'),
    (6, '', '', NULL, NULL, 0, 0, 1, 1, 0, '2026-02-09 00:00:00', '2026-02-09 00:00:00');

INSERT INTO `comments` (`commentId`, `postId`, `userId`, `comment`, `created_at`, `updated_at`, `isHide`) VALUES
    (3, 3, 'compare-user-normal', '숨긴 글의 댓글', '2026-02-12 00:00:00', '2026-02-12 00:00:00', 0),
    (4, 7, 'compare-user-admin', '지울 글의 댓글', '2026-02-13 00:00:00', '2026-02-13 00:00:00', 0);

INSERT INTO `messages` (`id`, `userId`, `body`, `replyToId`, `retweetOfId`, `created_at`, `updated_at`, `deleted_at`) VALUES
    ('compare-message-1', 'compare-user-admin', '첫 메시지', NULL, NULL, '2026-03-01 00:00:00', '2026-03-01 00:00:00', NULL),
    ('compare-message-2', 'compare-user-admin', '그림 메시지', 'compare-message-1', NULL, '2026-03-02 00:00:00', '2026-03-02 00:00:00', NULL),
    ('compare-message-3', 'compare-user-admin', '지운 메시지', NULL, 'compare-message-1', '2026-03-03 00:00:00', '2026-03-03 00:00:00', '2026-03-04 00:00:00'),
    ('compare-message-4', 'compare-user-normal', '다른 사람 메시지', NULL, NULL, '2026-03-05 00:00:00', '2026-03-05 00:00:00', NULL);

INSERT INTO `message_images` (`messageId`, `imageId`, `order`, `created_at`) VALUES
    ('compare-message-2', '33333333-3333-4333-8333-333333333333', 1, '2026-03-02 00:00:00'),
    ('compare-message-2', '44444444-4444-4444-8444-444444444444', 0, '2026-03-02 00:00:00');

INSERT INTO `follows` (`followerId`, `followingId`, `created_at`) VALUES
    ('compare-user-normal', 'compare-user-admin', '2026-03-01 00:00:00'),
    ('compare-user-other', 'compare-user-admin', '2026-03-01 00:00:00'),
    ('compare-user-admin', 'compare-user-other', '2026-03-01 00:00:00');

INSERT INTO `site_tools` (`id`, `slug`, `section`, `label`, `href`, `icon`, `sort_order`, `is_hide`, `created_at`, `updated_at`) VALUES
    (1, 'tools-mail', 'tools', '메일', 'https://mail.gumyo.net', 'mail', 20, 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
    (2, 'tools-box', 'tools', '드라이브 "박스"', 'https://box.gumyo.net/a?b=1&c=2', 'box', 10, 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
    (3, 'tools-hidden', 'tools', '숨김', 'https://hidden.gumyo.net', 'link', 30, 1, '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
    (4, 'tools-insecure', 'tools', '안전하지 않은 주소', 'http://gumyo.net', 'link', 40, 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
    (5, 'tools-icon', 'tools', '없는 아이콘', 'https://gumyo.net', 'rocket', 50, 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
    (6, 'about-mail', 'about', '연락처', 'mailto:me@example.test', 'mail', 10, 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
    (7, 'about-github', 'about', '깃허브', 'https://github.com/example', 'github', 20, 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00');

INSERT INTO `site_profile` (`id`, `name`, `handle`, `role_label`, `tagline`, `log_bio`, `started_on`, `location`, `created_at`, `updated_at`) VALUES
    (1, '이름', 'handle', '개발자', '한 줄 소개', '', '2020-03-01', '서울', '2026-01-01 00:00:00', '2026-01-01 00:00:00');

UPDATE `account` SET `scope` = 'openid,email,profile,https://www.googleapis.com/auth/drive.file', `refresh_token` = 'compare-google-refresh' WHERE `id` = 'compare-account-google';

UPDATE `user` SET `storage_quota_bytes` = 10000 WHERE `id` = 'compare-user-normal';

INSERT INTO `drive_folders` (`id`, `user_id`, `parent_id`, `name`, `created_at`, `updated_at`) VALUES
    ('compare-folder-docs', 'compare-user-normal', NULL, '문서', '2026-04-01 00:00:00.000', '2026-04-01 00:00:00.000'),
    ('compare-folder-work', 'compare-user-normal', 'compare-folder-docs', '업무', '2026-04-02 00:00:00.000', '2026-04-02 00:00:00.000'),
    ('compare-folder-2026', 'compare-user-normal', 'compare-folder-work', '2026', '2026-04-03 00:00:00.000', '2026-04-03 00:00:00.000'),
    ('compare-folder-photos', 'compare-user-normal', NULL, 'Photos', '2026-04-04 00:00:00.000', '2026-04-04 00:00:00.000'),
    ('compare-folder-admin', 'compare-user-admin', NULL, '관리자', '2026-04-05 00:00:00.000', '2026-04-05 00:00:00.000');

INSERT INTO `cloud_assets` (`id`, `user_id`, `s3_key`, `original_name`, `mime_type`, `size_bytes`, `file_hash`, `folder_id`, `thumbnail_blob`, `is_public`, `upload_status`, `upload_token`, `gdrive_file_id`, `storage_tiers`, `access_count`, `last_viewed_at`, `created_at`, `updated_at`) VALUES
    (1, 'compare-user-normal', 'users/compare-user-normal/a/보고서 1.pdf', '보고서 1.pdf', 'application/pdf', 1000, 'hash-1', NULL, NULL, 0, 'ready', NULL, NULL, 'L1', 2, '2026-04-10 00:00:00.000', '2026-04-01 00:00:00.000', '2026-04-01 00:00:00.000'),
    (2, 'compare-user-normal', 'users/compare-user-normal/b/photo.png', 'photo.png', 'image/png', 2000, 'hash-2', 'compare-folder-photos', 'thumbnail', 1, 'ready', NULL, 'gd-2', 'L1,L3', 0, NULL, '2026-04-02 00:00:00.000', '2026-04-02 00:00:00.000'),
    (3, 'compare-user-normal', 'users/compare-user-normal/c/video.mp4', 'video.mp4', 'video/mp4', 3000, 'hash-3', 'compare-folder-work', NULL, 0, 'ready', NULL, 'gd-3', 'L3', 9, NOW(3), '2026-04-03 00:00:00.000', '2026-04-03 00:00:00.000'),
    (4, 'compare-user-normal', 'users/compare-user-normal/d/old.bin', 'old.bin', 'application/octet-stream', 10, 'hash-4', NULL, NULL, 0, 'preparing', 'token-4', NULL, '', 0, NULL, '2026-04-04 00:00:00.000', '2026-04-04 00:00:00.000'),
    (5, 'compare-user-normal', 'users/compare-user-normal/e/lost.txt', 'lost.txt', 'text/plain', 20, 'hash-5', NULL, NULL, 0, 'ready', NULL, 'gd-5', '', 0, NULL, '2026-04-05 00:00:00.000', '2026-04-05 00:00:00.000'),
    (6, 'compare-user-admin', 'users/compare-user-admin/f/admin.txt', 'admin.txt', 'text/plain', 30, 'hash-1', 'compare-folder-admin', NULL, 0, 'ready', NULL, 'gd-6', 'L1,L3', 0, NOW(3), '2026-04-06 00:00:00.000', '2026-04-06 00:00:00.000'),
    (7, 'compare-user-normal', 'users/compare-user-normal/g/deep.txt', 'deep.txt', 'text/plain', 40, 'hash-7', 'compare-folder-2026', NULL, 0, 'ready', NULL, NULL, 'L1', 0, NOW(3), '2026-04-07 00:00:00.000', '2026-04-07 00:00:00.000'),
    (8, 'compare-user-normal', 'users/compare-user-normal/h/fresh.bin', 'fresh.bin', 'application/octet-stream', 50, 'hash-8', NULL, NULL, 0, 'uploading', 'token-8', NULL, '', 0, NULL, DATE_ADD(DATE(NOW()), INTERVAL 1 DAY), '2026-04-08 00:00:00.000');

UPDATE `user` SET `timezone` = 'America/New_York' WHERE `id` = 'compare-user-admin';

INSERT INTO `calendar_group` (`id`, `user_id`, `name`, `color`, `sort_order`, `is_visible`, `created_at`, `updated_at`) VALUES
    ('compare-group-work', 'compare-user-normal', '업무', '#ff0000', 1, 1, '2026-05-01 00:00:00.000', '2026-05-01 00:00:00.000'),
    ('compare-group-home', 'compare-user-normal', '집', 'blue', 0, 0, '2026-05-02 00:00:00.000', '2026-05-02 00:00:00.000'),
    ('compare-group-admin', 'compare-user-admin', '관리', 'green', 0, 1, '2026-05-03 00:00:00.000', '2026-05-03 00:00:00.000');

INSERT INTO `calendar_event` (`id`, `user_id`, `uid`, `summary`, `description`, `location`, `dtstart`, `dtend`, `is_all_day`, `rrule`, `exdate`, `status`, `transp`, `priority`, `categories`, `color`, `group_id`, `sequence`, `dtstamp`, `created_at`, `updated_at`) VALUES
    ('compare-event-1', 'compare-user-normal', 'meeting-1@b-calendar', '회의; "주간", 정리', '첫 줄\n둘째 줄 & <끝>', '서울, 강남', '2026-05-04 10:00:00', '2026-05-04 11:30:00', 0, NULL, NULL, 'TENTATIVE', 'OPAQUE', 5, '["업무, 회의", "중요"]', '#123456', 'compare-group-work', 2, '2026-05-01 00:00:00', '2026-05-01 00:00:00.000', '2026-05-01 01:02:03.456'),
    ('compare-event-2', 'compare-user-normal', 'holiday-2', '휴가', NULL, NULL, '2026-05-10 00:00:00', '2026-05-13 00:00:00', 1, NULL, '["20260511T000000Z"]', 'CONFIRMED', 'TRANSPARENT', NULL, NULL, NULL, NULL, 0, '2026-05-02 00:00:00', '2026-05-02 00:00:00.000', '2026-05-02 00:00:00.000'),
    ('compare-event-3', 'compare-user-normal', 'weekly-3@b-calendar', '반복', NULL, NULL, '2026-05-05 09:00:00', '2026-05-05 09:30:00', 0, '{"freq": "WEEKLY", "interval": 1, "byDay": ["TU", "TH"], "until": "2026-06-30T00:00:00.000Z"}', '["20260507T090000"]', 'CONFIRMED', 'OPAQUE', 0, NULL, NULL, 'compare-group-home', 0, '2026-05-03 00:00:00', '2026-05-03 00:00:00.000', '2026-05-03 00:00:00.000'),
    ('compare-event-4', 'compare-user-normal', 'birthday-4', '생일', NULL, NULL, '2020-05-20 00:00:00', '2020-05-21 00:00:00', 1, '{"freq": "YEARLY"}', NULL, NULL, NULL, NULL, NULL, NULL, NULL, 0, '2026-05-04 00:00:00', '2026-05-04 00:00:00.000', '2026-05-04 00:00:00.000'),
    ('compare-event-5', 'compare-user-admin', 'admin-5', '관리자 일정', NULL, NULL, '2026-05-04 10:00:00', '2026-05-04 11:00:00', 0, NULL, NULL, 'CONFIRMED', 'OPAQUE', NULL, NULL, NULL, 'compare-group-admin', 0, '2026-05-05 00:00:00', '2026-05-05 00:00:00.000', '2026-05-05 00:00:00.000');

INSERT INTO `calendar_subscription` (`id`, `user_id`, `token`, `ics_token`, `name`, `is_active`, `ctag`, `last_accessed_at`, `created_at`, `updated_at`) VALUES
    ('compare-subscription-user', 'compare-user-normal', 'caldav-token-user', 'ics-token-user', 'Schedule', 1, 'momk4jnk', NULL, '2026-05-01 00:00:00.000', '2026-05-01 00:00:00.000'),
    ('compare-subscription-admin', 'compare-user-admin', 'caldav-token-admin', 'ics-token-admin', NULL, 1, '0', '2036-01-01 00:00:00', '2026-05-01 00:00:00.000', '2026-05-01 00:00:00.000'),
    ('compare-subscription-banned', 'compare-user-banned', 'caldav-token-off', 'ics-token-off', 'Off', 0, '0', NULL, '2026-05-01 00:00:00.000', '2026-05-01 00:00:00.000');

INSERT INTO `account` (`id`, `account_id`, `provider_id`, `user_id`, `access_token`, `refresh_token`, `access_token_expires_at`, `scope`, `created_at`, `updated_at`) VALUES
    ('compare-spotify-valid', 'spotify-valid', 'spotify', 'compare-user-normal', 'spotify-valid-token', 'spotify-valid-refresh', '2036-01-01 00:00:00.000', 'user-read-playback-state', '2026-06-01 00:00:00.000', '2026-06-01 00:00:00.000'),
    ('compare-spotify-expired', 'spotify-expired', 'spotify', 'compare-user-normal', 'spotify-expired-token', 'spotify-expired-refresh', '2026-06-01 01:00:00.000', 'user-read-playback-state', '2026-06-02 00:00:00.000', '2026-06-02 00:00:00.000'),
    ('compare-spotify-revoked', 'spotify-revoked', 'spotify', 'compare-user-normal', 'spotify-revoked-token', 'spotify-revoked-refresh', '2036-01-01 00:00:00.000', 'user-read-playback-state', '2026-06-03 00:00:00.000', '2026-06-03 00:00:00.000'),
    ('compare-spotify-idle', 'spotify-idle', 'spotify', 'compare-user-admin', 'spotify-idle-token', NULL, '2036-01-01 00:00:00.000', 'user-read-playback-state', '2026-06-04 00:00:00.000', '2026-06-04 00:00:00.000');

INSERT INTO `spotify_accounts` (`id`, `user_id`, `spotify_user_id`, `display_name`, `email`, `better_auth_account_id`, `is_active`, `created_at`, `updated_at`) VALUES
    (1, 'compare-user-normal', 'spotify-valid', '듣는 사람', 'listener@example.test', 'compare-spotify-valid', 1, '2026-06-01 00:00:00.000', '2026-06-01 00:00:00.000'),
    (2, 'compare-user-normal', 'spotify-expired', NULL, NULL, 'compare-spotify-expired', 1, '2026-06-02 00:00:00.000', '2026-06-02 00:00:00.000'),
    (3, 'compare-user-normal', 'spotify-inactive', '꺼짐', NULL, 'compare-spotify-valid', 0, '2026-06-03 00:00:00.000', '2026-06-03 00:00:00.000'),
    (4, 'compare-user-normal', 'spotify-unlinked', '연결 끊김', NULL, NULL, 1, '2026-06-04 00:00:00.000', '2026-06-04 00:00:00.000'),
    (5, 'compare-user-admin', 'spotify-idle', '관리자', NULL, 'compare-spotify-idle', 1, '2026-06-05 00:00:00.000', '2026-06-05 00:00:00.000'),
    (6, 'compare-user-normal', 'spotify-revoked', NULL, NULL, 'compare-spotify-revoked', 1, '2026-06-06 00:00:00.000', '2026-06-06 00:00:00.000');

INSERT INTO `spotify_api_keys` (`id`, `user_id`, `spotify_account_id`, `token`, `name`, `expires_at`, `last_used_at`, `created_at`) VALUES
    (1, 'compare-user-normal', 1, SHA2('spotify-key', 256), '스크립트', NULL, NULL, '2026-06-01 00:00:00.000'),
    (2, 'compare-user-normal', 1, SHA2('spotify-key-expired', 256), NULL, '2026-06-02 00:00:00.000', '2026-06-01 12:00:00.000', '2026-06-01 00:00:00.000'),
    (3, 'compare-user-admin', 5, SHA2('spotify-key-admin', 256), '관리자', '2036-01-01 00:00:00.000', NULL, '2026-06-01 00:00:00.000');

INSERT INTO `spotify_widget_tokens` (`id`, `user_id`, `spotify_account_id`, `token`, `name`, `is_active`, `created_at`, `updated_at`) VALUES
    (1, 'compare-user-normal', 1, SHA2('widget-playing', 256), '블로그', 1, '2026-06-01 00:00:00.000', '2026-06-01 00:00:00.000'),
    (2, 'compare-user-admin', 5, SHA2('widget-idle', 256), NULL, 1, '2026-06-01 00:00:00.000', '2026-06-01 00:00:00.000'),
    (3, 'compare-user-normal', 1, SHA2('widget-off', 256), NULL, 0, '2026-06-01 00:00:00.000', '2026-06-01 00:00:00.000'),
    (4, 'compare-user-normal', 3, SHA2('widget-inactive-account', 256), NULL, 1, '2026-06-01 00:00:00.000', '2026-06-01 00:00:00.000');

INSERT INTO `ai_providers` (`id`, `user_id`, `provider`, `auth_type`, `credentials`, `status`, `status_detail`, `display_name`, `last_used_at`, `created_at`, `updated_at`) VALUES
    (1, 'compare-user-normal', 'anthropic', 'apikey', 'v2:/Lpz8db6qavSpfHV0+HIutLe3LupWydDBa77u92o+F0UDCTIWOQzsUXzCXLVCVajdPt8X/iidpB9Vw5j7uRZXXcDZL/IsQ==', 'active', NULL, '내 클로드', '2026-07-05 00:00:00.000', '2026-07-01 00:00:00.000', '2026-07-01 00:00:00.000'),
    (2, 'compare-user-normal', 'ollama', 'apikey', 'v2:3JtYukz4ap+QTYca/ZoB7KIHW8AbXV5f6cI24C0//ud5f/plFAXEOkvH/B4Spk2Ejl+/vX6C717uFz8nJfATWMbAFQ==', 'active', NULL, NULL, NULL, '2026-07-02 00:00:00.000', '2026-07-02 00:00:00.000'),
    (3, 'compare-user-normal', 'codex', 'oauth', 'v2:D1vtukkeFHFq6Vh+6Dyw68pnuNGpx04dwmjE8t+H7CyiGgDzCOl2KwZfibwfuATvqF2w8F+WTiw+8X4kVVo2qJgGR8ET0l5GaWMPGlJvF9qLk5P4ZQD6La0mkNkabf7z7mUg7WMsaXRSW39Z7q9sjkLWjI10fUP4KtoNXX7K3dE+P+L0YIktnm48BqN36PtuefXffg7M3RB6kfr2AzawZgo/nSKxMGyaZzmqN8KOJQoYJZaKIzssgNQ4cJV81ZfXAqbYHIp2NY+rslAcE+pHRPObn2H1+xJ7yz69jBC3m2F8PmKDqjz8uveNSnLatlKj6BuhSo+WcDMwIIYu6DmEzhfZWyIAlvapMODMNoT5bM0CLRqNES+XqOfNKpZc395a5Bht5Np3wcI5W0Umnd0tTDzfirxuzJ1yBMc=', 'active', NULL, NULL, NULL, '2026-07-03 00:00:00.000', '2026-07-03 00:00:00.000'),
    (4, 'compare-user-admin', 'codex', 'token', 'v2:i9MYVhUYTUJBnD5rScVwrn0zeOF9ZfQvZhmUOcMUC2xJ0Z4W6dgR+jpMuQ6RiLnP+h1+bAd6a8cIQNORGlzcYLSZRGJhy1XWas/iFIxT/aI6ZuzMV4xCPnr/WLGSLrf6pWwXyMjBxdtIldF3uEes4WHdBIqGtqO/Rda9Dsfwa4kI64meVFc=', 'active', NULL, NULL, NULL, '2026-07-01 00:00:00.000', '2026-07-01 00:00:00.000'),
    (5, 'compare-user-admin', 'anthropic', 'apikey', 'v2:/Lpz8db6qavSpfHV0+HIutLe3LupWydDBa77u92o+F0UDCTIWOQzsUXzCXLVCVajdPt8X/iidpB9Vw5j7uRZXXcDZL/IsQ==', 'reauth_required', '다시 등록 필요', NULL, NULL, '2026-07-02 00:00:00.000', '2026-07-02 00:00:00.000'),
    (6, 'compare-user-admin', 'ollama', 'apikey', 'v2:3JtYukz4ap+QTYca/ZoB7KIHW8AbXV5f6cI24C0//ud5f/plFAXEOkvH/B4Spk2Ejl+/vX6C717uFz8nJfATWMbAFQ==', 'disabled', NULL, NULL, NULL, '2026-07-03 00:00:00.000', '2026-07-03 00:00:00.000'),
    (7, 'compare-user-other', 'codex', 'oauth', 'v2:zL/s45GeHY93uKTC8R0uUvo4XVm0drKTsLHh51b21HIXoi0Z4G4JtG6v8kss3A1LkaGRiMZ1gYj7S0DK8V1HqvdTLxvAj+6UTAsiGgmlgeonLQE7yYlR4ilyalTfXiz8Oi71DUx+jMeBKOw1vCPBR5LQ8SQ0fUX+xCcdkkzEouFS3G5sG3WXUHoo5mV8Tc4nlVcTuK/A/stkSwEhmpdRTVLvvbS8AbQS9QHNyOsBm0T2NEYS62E+ibxNCKB2GP3bAzYprN/4SYjc+XwHYkZVeI4Gu1vHQRrYSzZhsQcgpCHjx4FnFj5us6wznVZ1CW4ryL/Fr+c5VPH/DG8c18hyD6m1jcVxPddpl9EstP7SRedl', 'active', NULL, NULL, NULL, '2026-07-01 00:00:00.000', '2026-07-01 00:00:00.000');

INSERT INTO `ai_models` (`id`, `provider_id`, `model_id`, `display_name`, `metadata`, `fetched_at`, `created_at`) VALUES
    (1, 1, 'claude-b', NULL, NULL, '2026-07-01 00:00:00.000', '2026-07-01 00:00:00.000'),
    (2, 1, 'claude-a', '클로드 A', '{"createdAt": "2026-01-01T00:00:00Z"}', '2026-07-01 00:00:00.000', '2026-07-01 00:00:00.000');

INSERT INTO `ai_prompts` (`id`, `user_id`, `name`, `description`, `stage`, `content`, `feature_key`, `sort_order`, `is_active`, `created_at`, `updated_at`) VALUES
    (1, 'compare-user-normal', '기본', '설명', 'system', '시스템 지시', 'mail', 2, 1, '2026-07-01 00:00:00.000', '2026-07-01 00:00:00.000'),
    (2, 'compare-user-normal', '맥락', NULL, 'context', '맥락 지시', NULL, 1, 1, '2026-07-02 00:00:00.000', '2026-07-02 00:00:00.000'),
    (3, 'compare-user-normal', '예시 질문', NULL, 'user', '예시 질문', 'mail', 3, 1, '2026-07-03 00:00:00.000', '2026-07-03 00:00:00.000'),
    (4, 'compare-user-normal', '예시 답', NULL, 'assistant', '예시 답', 'mail', 4, 1, '2026-07-04 00:00:00.000', '2026-07-04 00:00:00.000'),
    (5, 'compare-user-normal', '꺼짐', NULL, 'system', '쓰지 않는 지시', NULL, 0, 0, '2026-07-05 00:00:00.000', '2026-07-05 00:00:00.000'),
    (6, 'compare-user-admin', '관리자', NULL, 'system', '관리자 지시', NULL, 0, 1, '2026-07-06 00:00:00.000', '2026-07-06 00:00:00.000');

INSERT INTO `ai_sessions` (`id`, `user_id`, `provider_id`, `provider`, `model_id`, `title`, `feature_key`, `prompt_ids`, `last_message_at`, `created_at`, `updated_at`) VALUES
    ('compare-ai-anthropic', 'compare-user-normal', 1, 'anthropic', 'claude-a', '클로드 대화', 'mail', '[4, 1, 2, 3, 5]', '2026-07-10 00:00:00.000', '2026-07-01 00:00:00.000', '2026-07-01 00:00:00.000'),
    ('compare-ai-ollama', 'compare-user-normal', 2, 'ollama', 'llama', NULL, NULL, NULL, NULL, '2026-07-02 00:00:00.000', '2026-07-02 00:00:00.000'),
    ('compare-ai-codex', 'compare-user-normal', 3, 'codex', 'gpt-5.5', NULL, 'mail', '[]', '2026-07-09 00:00:00.000', '2026-07-03 00:00:00.000', '2026-07-03 00:00:00.000'),
    ('compare-ai-admin', 'compare-user-admin', 4, 'codex', 'gpt-5.5', NULL, NULL, NULL, NULL, '2026-07-04 00:00:00.000', '2026-07-04 00:00:00.000'),
    ('compare-ai-reauth', 'compare-user-admin', 5, 'anthropic', 'claude-a', NULL, NULL, NULL, NULL, '2026-07-05 00:00:00.000', '2026-07-05 00:00:00.000'),
    ('compare-ai-disabled', 'compare-user-admin', 6, 'ollama', 'llama', NULL, NULL, NULL, NULL, '2026-07-06 00:00:00.000', '2026-07-06 00:00:00.000'),
    ('compare-ai-revoked', 'compare-user-other', 7, 'codex', 'gpt-5.5', NULL, NULL, NULL, NULL, '2026-07-07 00:00:00.000', '2026-07-07 00:00:00.000');

INSERT INTO `ai_messages` (`id`, `session_id`, `role`, `content`, `model_id`, `input_tokens`, `output_tokens`, `duration_ms`, `created_at`) VALUES
    (1, 'compare-ai-anthropic', 'user', '지난 질문', NULL, NULL, NULL, NULL, '2026-07-10 00:00:00.000'),
    (2, 'compare-ai-anthropic', 'assistant', '지난 답', 'claude-a', 10, 20, 300, '2026-07-10 00:00:00.000'),
    (3, 'compare-ai-codex', 'user', '코덱스 질문', NULL, NULL, NULL, NULL, '2026-07-09 00:00:00.000'),
    (4, 'compare-ai-codex', 'assistant', '코덱스 답', 'gpt-5.5', NULL, NULL, 100, '2026-07-09 00:00:01.000');

INSERT INTO `ai_attachments` (`id`, `user_id`, `message_id`, `filename`, `mime_type`, `size_bytes`, `r2_key`, `created_at`) VALUES
    (1, 'compare-user-normal', NULL, '없어진 그림.png', 'image/png', 100, 'ai/attachments/compare-user-normal/a/missing.png', '2026-07-01 00:00:00.000'),
    (2, 'compare-user-admin', NULL, 'admin.png', 'image/png', 100, 'ai/attachments/compare-user-admin/b/admin.png', '2026-07-01 00:00:00.000');

INSERT INTO `account` (`id`, `account_id`, `provider_id`, `user_id`, `access_token`, `refresh_token`, `access_token_expires_at`, `scope`, `created_at`, `updated_at`) VALUES
    ('compare-mail-valid', 'google-valid', 'google', 'compare-user-normal', 'mail-valid-token', 'mail-valid-refresh', '2036-01-01 00:00:00.000', 'openid,email', '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    ('compare-mail-expired', 'google-expired', 'google', 'compare-user-normal', 'mail-expired-token', 'mail-expired-refresh', '2026-01-01 00:00:00.000', 'openid,email', '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    ('compare-mail-revoked', 'google-revoked', 'google', 'compare-user-normal', 'mail-revoked-token', 'mail-revoked-refresh', NULL, 'openid,email', '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    ('compare-mail-fresh', 'google-fresh', 'google', 'compare-user-other', 'mail-fresh-token', NULL, NULL, 'openid,email', '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000');

INSERT INTO `mail_accounts` (`id`, `user_id`, `provider`, `email`, `display_name`, `signature`, `credentials`, `imap_host`, `imap_port`, `imap_tls`, `smtp_host`, `smtp_port`, `smtp_tls`, `last_sync_status`, `better_auth_account_id`, `sort_order`, `created_at`, `updated_at`) VALUES
    (1, 'compare-user-normal', 'gmail', 'me@gmail.test', '나', '서명', NULL, NULL, NULL, 1, NULL, NULL, 1, 'success', 'compare-mail-valid', 1, '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    (2, 'compare-user-normal', 'imap', 'me@mail.test', NULL, NULL, 'v2:fac/bSA9q02hYl+0fC6OKh2wyFLtMpXgYvrF9dI9LZ42IcI1kMTwxXsZZL0BckyOK3hLyVmeDqXvWOYtfa/ni4yHLQzDbYfLqustcU8g2D3MrTFrJ4t47mWF0A==', '127.0.0.1', 143, 0, '127.0.0.1', 25, 0, 'pending', NULL, 0, '2026-08-02 00:00:00.000', '2026-08-02 00:00:00.000'),
    (3, 'compare-user-normal', 'naver', 'me@naver.test', NULL, NULL, NULL, NULL, NULL, 1, NULL, NULL, 1, 'pending', NULL, 2, '2026-08-03 00:00:00.000', '2026-08-03 00:00:00.000'),
    (4, 'compare-user-normal', 'gmail', 'expired@gmail.test', NULL, NULL, NULL, NULL, NULL, 1, NULL, NULL, 1, 'pending', 'compare-mail-expired', 3, '2026-08-04 00:00:00.000', '2026-08-04 00:00:00.000'),
    (5, 'compare-user-normal', 'gmail', 'revoked@gmail.test', NULL, NULL, NULL, NULL, NULL, 1, NULL, NULL, 1, 'error', 'compare-mail-revoked', 4, '2026-08-05 00:00:00.000', '2026-08-05 00:00:00.000'),
    (6, 'compare-user-normal', 'imap', 'wrong@mail.test', NULL, NULL, 'v2:prAy5ORuqzz3eUyvM0MJlFwZrqc1LXxGUIsecxXr7u0nwt5LECg8jZ8JQKMgexVytQO6N7VgRZEQZs3DMGxIxQ==', '127.0.0.1', 143, 0, '127.0.0.1', 25, 0, 'pending', NULL, 5, '2026-08-06 00:00:00.000', '2026-08-06 00:00:00.000'),
    (7, 'compare-user-admin', 'naver', 'admin@naver.test', '관리자', NULL, NULL, NULL, NULL, 1, NULL, NULL, 1, NULL, NULL, 0, '2026-08-07 00:00:00.000', '2026-08-07 00:00:00.000'),
    (8, 'compare-user-other', 'gmail', 'fresh@gmail.test', NULL, NULL, NULL, NULL, NULL, 1, NULL, NULL, 1, 'pending', 'compare-mail-fresh', 0, '2026-08-08 00:00:00.000', '2026-08-08 00:00:00.000'),
    (9, 'compare-user-other', 'gmail', 'unlinked@gmail.test', NULL, NULL, NULL, NULL, NULL, 1, NULL, NULL, 1, 'pending', NULL, 1, '2026-08-09 00:00:00.000', '2026-08-09 00:00:00.000');

INSERT INTO `mail_folders` (`id`, `account_id`, `remote_folder_id`, `name`, `type`, `message_count`, `unread_count`, `sync_cursor`, `created_at`, `updated_at`) VALUES
    (1, 1, 'INBOX', 'INBOX', 'inbox', 2, 1, '100', '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    (2, 1, 'SENT', 'SENT', 'sent', 1, 0, '100', '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    (3, 1, 'TRASH', 'TRASH', 'trash', 1, 1, '100', '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    (4, 1, 'Label_1', '업무', 'custom', 1, 1, '100', '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    (5, 1, 'DRAFT', 'DRAFT', 'drafts', 1, 0, '100', '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    (6, 7, 'INBOX', 'INBOX', 'inbox', 1, 1, NULL, '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    (7, 2, 'INBOX', 'INBOX', 'inbox', 0, 0, NULL, '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    (8, 2, 'Sent', 'Sent', 'custom', 0, 0, NULL, '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    (9, 2, 'Trash', '옛 이름', 'trash', 0, 0, NULL, '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    (10, 2, '스팸메일함', '스팸메일함', 'spam', 0, 0, NULL, '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    (11, 2, '업무/2026', '2026', 'custom', 0, 0, NULL, '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000'),
    (12, 8, 'SENT', 'SENT', 'sent', 0, 0, NULL, '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000');

INSERT INTO `mail_messages` (`id`, `account_id`, `folder_id`, `remote_message_id`, `message_id_header`, `thread_id`, `in_reply_to`, `references_header`, `from_address`, `to_addresses`, `cc_addresses`, `bcc_addresses`, `subject`, `body_html`, `body_text`, `snippet`, `is_read`, `is_starred`, `is_draft`, `has_attachments`, `sent_at`, `received_at`, `uid`, `created_at`, `updated_at`) VALUES
    (1, 1, 1, 'm1', '<m1@example.test>', 't1', NULL, NULL, '{"name": "김철수", "address": "kim@example.test"}', '[{"name": "나", "address": "me@gmail.test"}]', '[]', '[]', '회의 안내 메일입니다', '<p>내일 회의가 있습니다 <img src="cid:logo"></p>', '내일 회의가 있습니다', '내일 회의가', 0, 0, 0, 1, '2026-08-01 01:00:00.000', '2026-08-01 01:00:05.000', NULL, '2026-08-01 02:00:00.000', '2026-08-01 02:00:00.000'),
    (2, 1, 1, 'm2', '<m2@example.test>', 't1', '<m1@example.test>', '<m1@example.test>', '{"name": "이영희 100%", "address": "lee_1@example.test"}', '[{"name": "", "address": "me@gmail.test"}, {"name": "박", "address": "park@example.test"}]', '[{"name": "", "address": "cc@example.test"}]', '[]', 'Re: 회의 안내 메일입니다', NULL, '회의에 참석합니다\n감사합니다 <이영희>', '회의에 참석합니다', 1, 1, 0, 0, '2026-08-02 01:00:00.000', '2026-08-02 01:00:05.000', NULL, '2026-08-02 02:00:00.000', '2026-08-02 02:00:00.000'),
    (3, 1, 2, 'm3', NULL, 't3', NULL, NULL, '{"name": "나", "address": "me@gmail.test"}', '[{"name": "", "address": "kim@example.test"}]', '[]', '[]', '보고서 전달', '<p>보고서</p>', '보고서', '보고서', 1, 1, 0, 0, '2026-08-03 01:00:00.000', '2026-08-03 01:00:00.000', NULL, '2026-08-03 02:00:00.000', '2026-08-03 02:00:00.000'),
    (4, 1, 3, 'm4', NULL, 't4', NULL, NULL, '{"name": "김 아무개", "address": "kim@example.test"}', '[]', '[]', '[]', '버린 회의 안내', NULL, '회의 취소', '회의 취소', 0, 0, 0, 0, '2026-08-04 01:00:00.000', '2026-08-04 01:00:00.000', NULL, '2026-08-04 02:00:00.000', '2026-08-04 02:00:00.000'),
    (5, 1, 4, 'm5', NULL, NULL, NULL, NULL, NULL, '[]', '[]', '[]', NULL, NULL, NULL, NULL, 0, 0, 0, 1, NULL, '2026-08-05 01:00:00.000', NULL, '2026-08-05 02:00:00.000', '2026-08-05 02:00:00.000'),
    (6, 1, 5, 'local-draft:1', NULL, 't1', '<m1@example.test>', '<m1@example.test>', '{"name": "나", "address": "me@gmail.test"}', '[]', '[]', '[]', '쓰던 글', '<p>쓰던 <b>글</b></p>', NULL, '쓰던 글', 1, 0, 1, 0, NULL, '2026-08-06 01:00:00.000', NULL, '2026-08-06 02:00:00.000', '2026-08-06 02:00:00.000'),
    (7, 7, 6, '1', NULL, 'admin', NULL, NULL, '{"name": "", "address": "secret@example.test"}', '[]', '[]', '[]', '관리자 회의', NULL, '회의 비밀', '회의 비밀', 0, 0, 0, 1, NULL, '2026-08-07 01:00:00.000', 1, '2026-08-07 02:00:00.000', '2026-08-07 02:00:00.000');

INSERT INTO `mail_attachments` (`id`, `message_id`, `remote_attachment_id`, `filename`, `mime_type`, `size_bytes`, `content_id`, `is_inline`, `r2_key`, `created_at`) VALUES
    (1, 1, 'att-1', '보고서 (최종).pdf', 'application/pdf', 11, NULL, 0, NULL, '2026-08-01 02:00:00.000'),
    (2, 1, 'att-logo', 'logo.png', 'image/png', 4, 'logo', 1, NULL, '2026-08-01 02:00:00.000'),
    (3, 5, 'att-stale', '바뀐 첨부.txt', 'text/plain', 5, NULL, 0, NULL, '2026-08-05 02:00:00.000'),
    (4, 5, 'att-broken', '없는 첨부.txt', 'text/plain', 9, NULL, 0, NULL, '2026-08-05 02:00:00.000'),
    (5, 7, '2', 'secret.txt', 'text/plain', 5, NULL, 0, NULL, '2026-08-07 02:00:00.000'),
    (6, 5, NULL, '원본 없음.txt', NULL, NULL, NULL, 0, NULL, '2026-08-05 02:00:00.000');

INSERT INTO `mail_uploads` (`id`, `user_id`, `filename`, `mime_type`, `size_bytes`, `r2_key`, `is_inline`, `created_at`) VALUES
    (1, 'compare-user-normal', '없어진 파일.txt', 'text/plain', 5, 'mail/uploads/compare-user-normal/a/missing.txt', 0, '2026-08-01 00:00:00.000'),
    (2, 'compare-user-admin', 'admin.txt', 'text/plain', 5, 'mail/uploads/compare-user-admin/b/admin.txt', 0, '2026-08-01 00:00:00.000');

INSERT INTO `mail_sync_logs` (`id`, `account_id`, `sync_type`, `status`, `folder_id`, `messages_added`, `messages_updated`, `messages_deleted`, `duration_ms`, `error_message`, `started_at`, `completed_at`, `created_at`) VALUES
    (1, 1, 'incremental', 'error', NULL, 0, 0, 0, 10, '실패', '2026-08-01 00:00:00.000', '2026-08-01 00:00:01.000', '2026-08-01 00:00:00.000'),
    (2, 1, 'folder', 'success', 1, 1, 2, 3, 40, NULL, '2026-08-02 00:00:00.000', '2026-08-02 00:00:01.000', '2026-08-02 00:00:00.000');

INSERT INTO `mail_sync_sessions` (`id`, `account_id`, `folder_id`, `sync_type`, `status`, `total_estimate`, `synced_count`, `cursor`, `started_at`, `last_batch_at`, `completed_at`, `created_at`) VALUES
    (1, 1, 1, 'historical', 'paused', 300, 100, 'page-2', '2026-08-01 00:00:00.000', '2026-08-01 00:00:00.000', NULL, '2026-08-01 00:00:00.000'),
    (2, 7, 6, 'historical', 'paused', 300, 100, '10', NOW(), NOW(), NULL, '2026-08-01 00:00:00.000');

INSERT INTO `message_likes` (`messageId`, `userId`, `created_at`) VALUES
    ('compare-message-1', 'compare-user-normal', '2026-03-06 00:00:00'),
    ('compare-message-1', 'compare-user-other', '2026-03-07 00:00:00');

INSERT INTO `message_bookmarks` (`messageId`, `userId`, `created_at`) VALUES ('compare-message-1', 'compare-user-other', '2026-03-08 00:00:00');

INSERT INTO `weather_current` (`nx`, `ny`, `base_date`, `base_time`, `category`, `obsr_value`, `created_at`) VALUES
    (11, 12, '20260101', '0900', 'T1H', '1.5', '2026-01-01 00:00:00'),
    (11, 12, '20260101', '1000', 'T1H', '2.5', '2026-01-01 01:00:00'),
    (13, 14, '20260102', '0900', 'REH', '50', '2026-01-02 00:00:00');

INSERT INTO `weather_ultra` (`nx`, `ny`, `base_date`, `base_time`, `fcst_date`, `fcst_time`, `category`, `fcst_value`, `created_at`) VALUES
    (11, 12, '20260101', '0930', '20260101', '1000', 'T1H', '2', '2026-01-01 00:00:00');

INSERT INTO `weather_short` (`nx`, `ny`, `base_date`, `base_time`, `fcst_date`, `fcst_time`, `category`, `fcst_value`, `created_at`) VALUES
    (11, 12, '20260101', '0800', '20260101', '1200', 'TMP', '3', '2026-01-01 00:00:00');

INSERT INTO `storage_lifecycle_logs` (`asset_id`, `action`, `from_tier`, `to_tier`, `reason`, `created_at`) VALUES
    (5, 'evict', 'L1', 'L3', '30일 동안 쓰지 않음', '2026-04-20 00:00:00.000'),
    (6, 'promote', 'L3', 'L1', '자주 찾음', '2026-04-21 00:00:00.000');

INSERT INTO `deleted_calendar_event` (`id`, `user_id`, `uid`, `deleted_at`, `sync_token`) VALUES
    ('compare-deleted-event', 'compare-user-banned', 'deleted-uid@example.test', '2026-05-02 00:00:00', '0');

INSERT INTO `trender_sources` (`id`, `provider_key`, `value`, `vendor`, `last_received_at`) VALUES
    (1, 'sample-news', 'https://news.example.test/rss.xml', NULL, '2026-11-20 03:00:00.000'),
    (2, NULL, 'https://archive.example.test/feed', NULL, '2026-06-30 00:00:00.000'),
    (3, 'sample-topic', 'zenn:topic:sample', NULL, '2026-11-20 01:00:00.000'),
    (4, 'sample-google-blog', 'https://google-blog.example.test/rss.xml', 'google', '2026-11-20 02:00:00.000'),
    (5, 'sample-google-research', 'https://google-research.example.test/rss.xml', 'google', '2026-11-19 02:00:00.000'),
    (6, 'sample-openai', 'https://openai.example.test/rss.xml', 'openai', '2026-11-20 03:00:00.000'),
    (7, 'sample-silent', 'https://silent.example.test/atom.xml', NULL, NULL);

INSERT INTO `trender_articles` (`id`, `source_id`, `url`, `lang`, `title_original`, `title_translated_ko`, `content_original`, `published_at`, `fetched_at`, `sort_at`) VALUES
    (1, 1, 'https://news.example.test/1', 'ko', '첫 기사', NULL, '<p>첫 <b>본문</b></p><script>alert(1)</script>', '2026-11-01 00:00:00.000', '2026-11-01 00:30:00.000', '2026-11-01 00:00:00.000'),
    (2, 1, 'https://news.example.test/2', 'ko', '같은 시각 하나', NULL, '본문', '2026-11-02 00:00:00.000', '2026-11-02 00:30:00.000', '2026-11-02 00:00:00.000'),
    (3, 1, 'https://news.example.test/3', 'ko', '같은 시각 둘', NULL, '본문', '2026-11-02 00:00:00.000', '2026-11-02 00:30:00.000', '2026-11-02 00:00:00.000'),
    (4, 2, 'https://archive.example.test/4', 'ko', '같은 시각 셋', NULL, '본문', '2026-11-02 00:00:00.000', '2026-11-02 01:30:00.000', '2026-11-02 00:00:00.000'),
    (5, 1, 'https://news.example.test/5', 'ko', '발행 시각이 없는 기사', NULL, '본문', NULL, '2026-11-03 00:00:00.500', '2026-11-03 00:00:00.500'),
    (6, 1, 'https://news.example.test/6', 'ko', '할인 100% 와 snake_case', NULL, '본문', '2026-11-04 00:00:00.000', '2026-11-04 00:30:00.000', '2026-11-04 00:00:00.000'),
    (7, 2, 'https://archive.example.test/7', 'ko', '할인 1000 과 snake case', NULL, NULL, '2026-11-05 00:00:00.000', '2026-11-05 00:30:00.000', '2026-11-05 00:00:00.000'),
    (8, 3, 'https://topic.example.test/8', 'ja', 'サンプル記事', '번역으로만 찾는 기사', '# 見出し', '2026-11-06 00:00:00.000', '2026-11-06 00:30:00.000', '2026-11-06 00:00:00.000'),
    (9, 3, 'https://topic.example.test/9', 'ja', 'もう一つの記事', NULL, NULL, '2026-11-07 00:00:00.000', '2026-11-07 00:30:00.000', '2026-11-07 00:00:00.000'),
    (10, 2, 'https://archive.example.test/10', 'en', 'Research &amp; <b>development</b>', NULL, '<p>Text</p>', '2026-11-08 00:00:00.000', '2026-11-08 00:30:00.000', '2026-11-08 00:00:00.000'),
    (11, 4, 'https://google-blog.example.test/11', 'en', 'A product', NULL, '<p>Text</p>', '2026-11-09 00:00:00.000', '2026-11-09 00:30:00.000', '2026-11-09 00:00:00.000'),
    (12, 5, 'https://google-research.example.test/12', 'en', 'A paper', NULL, '<p>Text</p>', '2026-11-09 00:00:00.000', '2026-11-09 01:30:00.000', '2026-11-09 00:00:00.000'),
    (13, 6, 'https://openai.example.test/13', 'en', 'A model', NULL, '<p>Text</p>', '2026-11-10 00:00:00.000', '2026-11-10 00:30:00.000', '2026-11-10 00:00:00.000'),
    (14, 6, 'https://openai.example.test/14', 'ko', '새 모델', NULL, '<p>본문</p>', DATE(NOW()) - INTERVAL 5 DAY, DATE(NOW()) - INTERVAL 5 DAY + INTERVAL 1 HOUR, DATE(NOW()) - INTERVAL 5 DAY),
    (15, 4, 'https://google-blog.example.test/15', 'en', 'Another product', NULL, '<p>Text</p>', DATE(NOW()) - INTERVAL 2 DAY, DATE(NOW()) - INTERVAL 2 DAY + INTERVAL 1 HOUR, DATE(NOW()) - INTERVAL 2 DAY),
    (16, 1, 'https://news.example.test/16', 'ko', '최근 기사', NULL, '본문', DATE(NOW()) - INTERVAL 1 DAY, DATE(NOW()) - INTERVAL 1 DAY + INTERVAL 1 HOUR, DATE(NOW()) - INTERVAL 1 DAY);

INSERT INTO `trender_article_keywords` (`id`, `article_id`, `keyword`) VALUES (1, 1, '하드웨어'), (2, 1, 'AI'), (3, 1, '가격'), (4, 8, '見出し');

INSERT INTO `trender_reports` (`id`, `kind`, `lang`, `vendor`, `period_start`, `period_end`, `title`, `markdown`, `created_at`) VALUES
    (1, 'daily', 'ko', NULL, '2026-11-02', '2026-11-02', '일간 리포트', '# 요약\n\n첫 소식 [#1], 다음 소식 [#2][#5]', '2026-11-03 00:00:00.000'),
    (2, 'weekly', 'ko', NULL, '2026-10-27', '2026-11-02', '주간 리포트', '인용 없음', '2026-11-03 00:00:00.000'),
    (3, 'weekly', 'en', 'google', '2026-11-03', '2026-11-09', 'Google weekly', 'Products [#1] and papers [#2]', '2026-11-10 00:00:00.000'),
    (4, 'daily', 'en', 'openai', '2026-11-10', '2026-11-10', 'OpenAI daily', 'A model [#1]', '2026-11-11 00:00:00.000'),
    (5, 'daily', 'ja', NULL, '2026-11-06', '2026-11-06', '日報', '記事 [#1]', '2026-11-07 00:00:00.000');

INSERT INTO `trender_report_items` (`report_id`, `citation_number`, `article_id`) VALUES (1, 1, 1), (1, 2, 3), (1, 5, 2), (3, 1, 11), (3, 2, 12), (4, 1, 13), (5, 1, 8);

INSERT INTO `trender_article_bookmarks` (`user_id`, `article_id`) VALUES
    ('compare-user-normal', 1), ('compare-user-normal', 5), ('compare-user-normal', 11), ('compare-user-admin', 1), ('compare-user-admin', 13);

INSERT INTO `trender_report_bookmarks` (`user_id`, `report_id`) VALUES ('compare-user-normal', 1), ('compare-user-admin', 1), ('compare-user-admin', 3);

INSERT INTO `trender_article_views` (`user_id`, `article_id`) VALUES ('compare-user-normal', 1), ('compare-user-normal', 2), ('compare-user-admin', 2);

INSERT INTO `trender_legacy_users` (`id`, `name`) VALUES ('legacy-user-0001', 'legacy-sample-a'), ('legacy-user-0002', 'legacy-sample-b');

INSERT INTO `trender_legacy_marks` (`legacy_user_id`, `kind`, `target_id`) VALUES
    ('legacy-user-0001', 'article_bookmark', 1), ('legacy-user-0001', 'article_bookmark', 3),
    ('legacy-user-0001', 'report_bookmark', 2), ('legacy-user-0001', 'report_bookmark', 99),
    ('legacy-user-0001', 'article_view', 1), ('legacy-user-0001', 'article_view', 4),
    ('legacy-user-0002', 'article_bookmark', 3), ('legacy-user-0002', 'article_bookmark', 8), ('legacy-user-0002', 'article_view', 4);

INSERT INTO `memo_space` (`id`, `user_id`, `seq`, `settings`) VALUES
    ('compare-memo-space-user', 'compare-user-normal', 1, '{}'), ('compare-memo-space-admin', 'compare-user-admin', 8, '{}');

INSERT INTO `memo_page` (`id`, `space_id`, `parent_id`, `kind`, `system_name`, `position`, `title`, `created_by`, `updated_by`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000001', 'compare-memo-space-user', NULL, 'folder', 'notes', 'a0', '메모', 'compare-user-normal', 'compare-user-normal'),
    ('6f1d2c3b-0000-4000-8000-000000000002', 'compare-memo-space-admin', NULL, 'folder', 'notes', 'a0', '메모', 'compare-user-admin', 'compare-user-admin'),
    ('6f1d2c3b-0000-4000-8000-000000000003', 'compare-memo-space-admin', '6f1d2c3b-0000-4000-8000-000000000002', 'page', NULL, 'a0', '관리자 메모', 'compare-user-admin', 'compare-user-admin'),
    ('6f1d2c3b-0000-4000-8000-000000000005', 'compare-memo-space-admin', NULL, 'folder', NULL, 'a1', '관리자 폴더', 'compare-user-admin', 'compare-user-admin');

INSERT INTO `memo_page` (`id`, `space_id`, `kind`, `position`, `title`, `created_by`, `updated_by`, `trashed_at`, `trashed_by`, `trash_root_id`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000007', 'compare-memo-space-admin', 'page', 'a2', '관리자가 버린 메모', 'compare-user-admin', 'compare-user-admin', '2026-07-01 00:00:00.000', 'compare-user-admin', '6f1d2c3b-0000-4000-8000-000000000007');

INSERT INTO `memo_change` (`space_id`, `entity`, `entity_id`, `seq`, `page_id`) VALUES
    ('compare-memo-space-user', 'page', '6f1d2c3b-0000-4000-8000-000000000001', 1, '6f1d2c3b-0000-4000-8000-000000000001'),
    ('compare-memo-space-admin', 'page', '6f1d2c3b-0000-4000-8000-000000000002', 1, '6f1d2c3b-0000-4000-8000-000000000002'),
    ('compare-memo-space-admin', 'page', '6f1d2c3b-0000-4000-8000-000000000003', 2, '6f1d2c3b-0000-4000-8000-000000000003'),
    ('compare-memo-space-admin', 'page', '6f1d2c3b-0000-4000-8000-000000000005', 3, '6f1d2c3b-0000-4000-8000-000000000005'),
    ('compare-memo-space-admin', 'page', '6f1d2c3b-0000-4000-8000-000000000007', 4, '6f1d2c3b-0000-4000-8000-000000000007');

INSERT INTO `memo_document` (`page_id`, `state`, `size`, `revision`, `schema_version`, `projection_version`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000003', X'010cf2a6c6b30c00070104626f647903097061726167726170680700f2a6c6b30c00060400f2a6c6b30c0112eab480eba6acec9e90ec9d9820eab88020612800f2a6c6b30c000269640177016187f2a6c6b30c0003097061726167726170680700f2a6c6b30c0b060400f2a6c6b30c0c12eab480eba6acec9e90ec9d9820eab88020622800f2a6c6b30c0b0269640177016287f2a6c6b30c0b03097061726167726170680700f2a6c6b30c16060400f2a6c6b30c1712eab480eba6acec9e90ec9d9820eab88020632800f2a6c6b30c160269640177016300', 216, 1, 1, 65535);

INSERT INTO `memo_version` (`id`, `page_id`, `reason`, `title`, `state`, `schema_version`, `revision`, `file_ids`, `created_by`, `created_at`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000008', '6f1d2c3b-0000-4000-8000-000000000003', 'manual', '관리자 메모의 처음', X'010cf2a6c6b30c00070104626f647903097061726167726170680700f2a6c6b30c00060400f2a6c6b30c0112eab480eba6acec9e90ec9d9820eab88020612800f2a6c6b30c000269640177016187f2a6c6b30c0003097061726167726170680700f2a6c6b30c0b060400f2a6c6b30c0c12eab480eba6acec9e90ec9d9820eab88020622800f2a6c6b30c0b0269640177016287f2a6c6b30c0b03097061726167726170680700f2a6c6b30c16060400f2a6c6b30c1712eab480eba6acec9e90ec9d9820eab88020632800f2a6c6b30c160269640177016300', 1, 0, '[]', 'compare-user-admin', '2026-07-01 00:00:00.000');

INSERT INTO `memo_file` (`id`, `space_id`, `asset_id`, `file_hash`, `kind`, `name`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000004', 'compare-memo-space-admin', 0, REPEAT('a', 64), 'pdf', '관리자의 첨부.pdf');

INSERT INTO `memo_file_page` (`file_id`, `page_id`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000004', '6f1d2c3b-0000-4000-8000-000000000003');

INSERT INTO `memo_tag` (`id`, `user_id`, `name`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000006', 'compare-user-admin', '관리자의태그');

INSERT INTO `memo_page_tag` (`page_id`, `tag_id`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000003', '6f1d2c3b-0000-4000-8000-000000000006');

INSERT INTO `memo_search` (`page_id`, `title`, `body`, `file_text`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000003', '관리자 메모', 'memo 관리자의 글', '');

INSERT INTO `memo_publication` (`page_id`, `slug`, `audience`, `options`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000003', 'admin-page', 'signed_in', '{}');

INSERT INTO `memo_webhook` (`id`, `user_id`, `name`, `url`, `secret`, `events`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000009', 'compare-user-admin', '관리자의 웹훅', 'https://hooks.example.com/memo', 'unreadable', '["page.updated"]');

INSERT INTO `memo_webhook_delivery` (`id`, `webhook_id`, `event`, `payload`, `status`, `attempts`, `next_at`, `failure`, `created_at`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000010', '6f1d2c3b-0000-4000-8000-000000000009', 'page.updated', '{}', 'failed', 10, NULL, '받는 서버가 답하지 않았습니다.', '2026-07-01 00:00:00.000');

INSERT INTO `memo_automation` (`id`, `page_id`, `name`, `kind`, `cause`, `actions`, `created_by`) VALUES
    ('6f1d2c3b-0000-4000-8000-00000000002f', '6f1d2c3b-0000-4000-8000-000000000003', '관리자의 버튼', 'button', '{"type":"button"}', '[{"type":"add_page","title":"관리자의 글"}]', 'compare-user-admin');

INSERT INTO `memo_connection` (`id`, `space_id`, `page_id`, `kind`, `target`, `title`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000030', 'compare-memo-space-admin', '6f1d2c3b-0000-4000-8000-000000000003', 'event', 'admin-5', '관리자의 일정');

INSERT INTO `memo_chunk` (`id`, `page_id`, `position`, `block_id`, `content`, `content_hash`) VALUES
    (1, '6f1d2c3b-0000-4000-8000-000000000003', 0, NULL, 'memo 관리자의 글', UNHEX(SHA2('관리자 메모\nmemo 관리자의 글', 256)));

INSERT INTO `memo_ask` (`id`, `user_id`, `title`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000011', 'compare-user-admin', '관리자의 질문');

INSERT INTO `memo_ask_message` (`id`, `ask_id`, `position`, `role`, `content`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000012', '6f1d2c3b-0000-4000-8000-000000000011', 0, 'user', '관리자의 질문');

INSERT INTO `memo_page` (`id`, `space_id`, `parent_id`, `kind`, `position`, `title`, `created_by`, `updated_by`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000013', 'compare-memo-space-admin', NULL, 'database', 'a3', '관리자의 데이터베이스', 'compare-user-admin', 'compare-user-admin');

INSERT INTO `memo_source` (`id`, `database_id`, `title`, `position`, `last_item_number`, `settings`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000014', '6f1d2c3b-0000-4000-8000-000000000013', '관리자의 소스', 'a0', 1, '{"tasks":{"statusId":"6f1d2c3b-0000-4000-8000-000000000017"}}'),
    ('6f1d2c3b-0000-4000-8000-000000000019', '6f1d2c3b-0000-4000-8000-000000000013', '관리자의 둘째 소스', 'a1', 0, NULL);

INSERT INTO `memo_page` (`id`, `space_id`, `parent_id`, `kind`, `source_id`, `item_number`, `position`, `title`, `created_by`, `updated_by`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000015', 'compare-memo-space-admin', '6f1d2c3b-0000-4000-8000-000000000013', 'page', '6f1d2c3b-0000-4000-8000-000000000014', 1, 'a0', '관리자의 행', 'compare-user-admin', 'compare-user-admin');

INSERT INTO `memo_property` (`id`, `source_id`, `name`, `type`, `config`, `position`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000016', '6f1d2c3b-0000-4000-8000-000000000014', '이름', 'title', '{}', 'a0'),
    ('6f1d2c3b-0000-4000-8000-000000000017', '6f1d2c3b-0000-4000-8000-000000000014', '관리자의 속성', 'select', '{}', 'a1'),
    ('6f1d2c3b-0000-4000-8000-000000000025', '6f1d2c3b-0000-4000-8000-000000000014', '관리자의 관계', 'relation', '{"relation":{"sourceId":"6f1d2c3b-0000-4000-8000-000000000014"}}', 'a2'),
    ('6f1d2c3b-0000-4000-8000-000000000020', '6f1d2c3b-0000-4000-8000-000000000019', '이름', 'title', '{}', 'a0');

INSERT INTO `memo_option` (`id`, `property_id`, `name`, `position`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000018', '6f1d2c3b-0000-4000-8000-000000000017', '관리자의 선택지', 'a0');

INSERT INTO `memo_value` (`page_id`, `property_id`, `position`, `option_id`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000015', '6f1d2c3b-0000-4000-8000-000000000017', 0, '6f1d2c3b-0000-4000-8000-000000000018');

INSERT INTO `memo_change` (`space_id`, `entity`, `entity_id`, `seq`, `page_id`) VALUES
    ('compare-memo-space-admin', 'page', '6f1d2c3b-0000-4000-8000-000000000013', 5, '6f1d2c3b-0000-4000-8000-000000000013'),
    ('compare-memo-space-admin', 'source', '6f1d2c3b-0000-4000-8000-000000000014', 6, '6f1d2c3b-0000-4000-8000-000000000013'),
    ('compare-memo-space-admin', 'page', '6f1d2c3b-0000-4000-8000-000000000015', 7, '6f1d2c3b-0000-4000-8000-000000000015'),
    ('compare-memo-space-admin', 'source', '6f1d2c3b-0000-4000-8000-000000000019', 8, '6f1d2c3b-0000-4000-8000-000000000013');

INSERT INTO `memo_view` (`id`, `page_id`, `source_id`, `name`, `type`, `config`, `position`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000021', '6f1d2c3b-0000-4000-8000-000000000013', '6f1d2c3b-0000-4000-8000-000000000014', '관리자의 보기', 'table', '{}', 'a0'),
    ('6f1d2c3b-0000-4000-8000-000000000022', '6f1d2c3b-0000-4000-8000-000000000013', '6f1d2c3b-0000-4000-8000-000000000014', '관리자의 둘째 보기', 'board', '{}', 'a1');

INSERT INTO `memo_schedule` (`id`, `page_id`, `user_id`, `kind`, `property_id`, `starts_at`, `time_zone`, `next_at`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000023', '6f1d2c3b-0000-4000-8000-000000000015', 'compare-user-admin', 'reminder', NULL, '2037-01-01 00:00:00.000', 'Asia/Seoul', '2037-01-01 00:00:00.000');

INSERT INTO `memo_notification` (`id`, `user_id`, `kind`, `page_id`, `schedule_id`) VALUES
    (1, 'compare-user-admin', 'reminder', '6f1d2c3b-0000-4000-8000-000000000015', '6f1d2c3b-0000-4000-8000-000000000023');

INSERT INTO `memo_device` (`id`, `user_id`, `platform`, `name`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000024', 'compare-user-admin', 'ios', '관리자의 기기');

INSERT INTO `memo_key` (`id`, `user_id`, `derivation`, `wrapped_key`, `recovery_key`, `hint`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000026', 'compare-user-admin', '{"algorithm":"PBKDF2-SHA256","iterations":600000,"salt":"AQEBAQEBAQEBAQEBAQEBAQ=="}', 'AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEB', 'AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgIC', '관리자의 힌트');

INSERT INTO `memo_grant` (`page_id`, `user_id`, `role`, `granted_by`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000005', 'compare-user-other', 'viewer', 'compare-user-admin');

INSERT INTO `memo_invite` (`id`, `page_id`, `kind`, `email`, `user_id`, `role`, `message`, `created_by`, `expires_at`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000027', '6f1d2c3b-0000-4000-8000-000000000005', 'invite', 'friend@example.test', NULL, 'editor', NULL, 'compare-user-admin', '2036-01-01 00:00:00.000'),
    ('6f1d2c3b-0000-4000-8000-000000000028', '6f1d2c3b-0000-4000-8000-000000000005', 'request', NULL, 'compare-user-other', 'editor', '같이 고치고 싶어요', 'compare-user-other', NULL);

INSERT INTO `memo_thread` (`id`, `page_id`, `created_by`) VALUES
    ('6f1d2c3b-0000-4000-8000-000000000029', '6f1d2c3b-0000-4000-8000-000000000003', 'compare-user-admin');

INSERT INTO `memo_comment` (`id`, `thread_id`, `author_id`, `text`) VALUES
    ('6f1d2c3b-0000-4000-8000-00000000002a', '6f1d2c3b-0000-4000-8000-000000000029', 'compare-user-admin', '관리자의 댓글');
