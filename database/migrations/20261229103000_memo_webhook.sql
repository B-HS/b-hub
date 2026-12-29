CREATE TABLE `memo_webhook` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`name` varchar(100) NOT NULL,
	`url` varchar(2048) NOT NULL,
	`secret` text NOT NULL,
	`previous_secret` text DEFAULT NULL,
	`previous_secret_until` timestamp(3) NULL DEFAULT NULL,
	`events` json NOT NULL,
	`page_id` varchar(36) DEFAULT NULL,
	`is_active` boolean NOT NULL DEFAULT true,
	`failing_since` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_webhook_user_idx` (`user_id`,`is_active`),
	KEY `memo_webhook_page_idx` (`page_id`),
	CONSTRAINT `memo_webhook_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_webhook_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
