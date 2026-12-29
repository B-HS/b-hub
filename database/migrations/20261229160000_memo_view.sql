CREATE TABLE `memo_view` (
	`id` varchar(36) NOT NULL,
	`page_id` varchar(36) NOT NULL,
	`source_id` varchar(36) DEFAULT NULL,
	`block_id` varchar(36) DEFAULT NULL,
	`name` varchar(100) NOT NULL DEFAULT '',
	`icon` json DEFAULT NULL,
	`type` enum('table','board','list','gallery','calendar','timeline','feed','chart','map','form','dashboard') NOT NULL,
	`config` json NOT NULL,
	`position` varchar(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`revision` int unsigned NOT NULL DEFAULT 1,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_view_page_idx` (`page_id`,`block_id`,`position`),
	KEY `memo_view_source_idx` (`source_id`),
	CONSTRAINT `memo_view_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_view_source_fk` FOREIGN KEY (`source_id`) REFERENCES `memo_source` (`id`) ON DELETE CASCADE
);
