CREATE TABLE `memo_key` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`derivation` json NOT NULL,
	`wrapped_key` varchar(100) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`recovery_key` varchar(100) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`hint` varchar(200) DEFAULT NULL,
	`revision` int unsigned NOT NULL DEFAULT 1,
	`retired_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_key_user_idx` (`user_id`,`retired_at`),
	CONSTRAINT `memo_key_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
