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
