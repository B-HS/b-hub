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
