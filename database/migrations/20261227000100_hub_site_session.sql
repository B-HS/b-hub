CREATE TABLE `site_session` (
	`token_hash` char(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`site` varchar(16) NOT NULL,
	`user_id` varchar(36),
	`hub_session_id` varchar(36),
	`account_id` varchar(36) COLLATE utf8mb4_0900_bin,
	`expires_at` timestamp(3) NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	CONSTRAINT `site_session_token_hash` PRIMARY KEY(`token_hash`),
	KEY `idx_site_session_user` (`user_id`,`site`),
	KEY `idx_site_session_hub_session` (`hub_session_id`),
	KEY `idx_site_session_account` (`account_id`,`site`),
	KEY `idx_site_session_expires` (`expires_at`),
	CONSTRAINT `site_session_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE,
	CONSTRAINT `site_session_hub_session_id_session_id_fk` FOREIGN KEY (`hub_session_id`) REFERENCES `session` (`id`) ON DELETE CASCADE,
	CONSTRAINT `site_session_owner` CHECK ((`user_id` IS NULL) = (`hub_session_id` IS NULL) AND (`user_id` IS NULL) <> (`account_id` IS NULL))
);
