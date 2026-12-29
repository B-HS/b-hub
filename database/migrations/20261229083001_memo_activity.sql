CREATE TABLE `memo_activity` (
	`id` bigint unsigned NOT NULL AUTO_INCREMENT,
	`page_id` varchar(36) NOT NULL,
	`user_id` varchar(36) DEFAULT NULL,
	`source` enum('app','token','automation','restore','import') NOT NULL,
	`token_name` varchar(100) DEFAULT NULL,
	`kind` enum('created','edited','renamed','moved','values_changed','trashed','restored','archived','unarchived','locked','unlocked','version_restored','shared','published','unpublished') NOT NULL,
	`details` json DEFAULT NULL,
	`started_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`ended_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_activity_page_idx` (`page_id`,`id`),
	KEY `memo_activity_ended_idx` (`ended_at`),
	CONSTRAINT `memo_activity_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_activity_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE SET NULL
);
