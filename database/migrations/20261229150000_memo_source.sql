CREATE TABLE `memo_source` (
	`id` varchar(36) NOT NULL,
	`database_id` varchar(36) NOT NULL,
	`title` varchar(255) NOT NULL DEFAULT '',
	`icon` json DEFAULT NULL,
	`description` text,
	`position` varchar(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`last_item_number` int unsigned NOT NULL DEFAULT 0,
	`settings` json DEFAULT NULL,
	`trashed_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_source_database_idx` (`database_id`,`position`),
	CONSTRAINT `memo_source_database_fk` FOREIGN KEY (`database_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
