CREATE TABLE `memo_version` (
	`id` varchar(36) NOT NULL,
	`page_id` varchar(36) NOT NULL,
	`reason` enum('auto','manual','restore','import') NOT NULL,
	`name` varchar(100) DEFAULT NULL,
	`title` varchar(1000) NOT NULL,
	`state` longblob NOT NULL,
	`schema_version` smallint unsigned NOT NULL,
	`revision` int unsigned NOT NULL,
	`file_ids` json NOT NULL,
	`created_by` varchar(36) DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_version_page_idx` (`page_id`,`created_at`),
	KEY `memo_version_created_idx` (`created_at`),
	CONSTRAINT `memo_version_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_version_user_fk` FOREIGN KEY (`created_by`) REFERENCES `user` (`id`) ON DELETE SET NULL
);
