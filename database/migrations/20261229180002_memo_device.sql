CREATE TABLE `memo_device` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`platform` enum('web','ios','android','macos','windows') NOT NULL,
	`name` varchar(100) NOT NULL DEFAULT '',
	`endpoint_hash` char(64) CHARACTER SET ascii COLLATE ascii_bin DEFAULT NULL,
	`subscription` json DEFAULT NULL,
	`armed_seq` bigint unsigned NOT NULL DEFAULT 0,
	`armed_until` timestamp(3) NULL DEFAULT NULL,
	`last_used_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_device_endpoint_unique` (`endpoint_hash`),
	KEY `memo_device_user_idx` (`user_id`,`last_used_at`),
	CONSTRAINT `memo_device_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
