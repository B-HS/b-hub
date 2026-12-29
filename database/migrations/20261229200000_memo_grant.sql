CREATE TABLE `memo_grant` (
	`page_id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`role` enum('none','viewer','commenter','content_editor','editor','manager') NOT NULL,
	`granted_by` varchar(36) DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`page_id`,`user_id`),
	KEY `memo_grant_user_idx` (`user_id`),
	KEY `memo_grant_by_idx` (`granted_by`),
	CONSTRAINT `memo_grant_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_grant_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_grant_by_fk` FOREIGN KEY (`granted_by`) REFERENCES `user` (`id`) ON DELETE SET NULL
);
