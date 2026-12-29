CREATE TABLE `memo_block` (
	`page_id` varchar(36) NOT NULL,
	`id` varchar(36) COLLATE utf8mb4_0900_bin NOT NULL,
	`parent_id` varchar(36) COLLATE utf8mb4_0900_bin DEFAULT NULL,
	`position` int unsigned NOT NULL,
	`type` varchar(40) NOT NULL,
	`text` mediumtext NOT NULL,
	`is_checked` boolean DEFAULT NULL,
	`props` json DEFAULT NULL,
	PRIMARY KEY (`page_id`,`id`),
	CONSTRAINT `memo_block_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
