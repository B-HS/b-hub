CREATE TABLE `memo_link` (
	`id` bigint unsigned NOT NULL AUTO_INCREMENT,
	`page_id` varchar(36) NOT NULL,
	`block_id` varchar(36) COLLATE utf8mb4_0900_bin DEFAULT NULL,
	`kind` enum('page','synced') NOT NULL,
	`target_page_id` varchar(36) NOT NULL,
	`target_block_id` varchar(36) DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `memo_link_page_idx` (`page_id`),
	KEY `memo_link_target_idx` (`target_page_id`,`kind`),
	CONSTRAINT `memo_link_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
