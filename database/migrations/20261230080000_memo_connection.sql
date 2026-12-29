CREATE TABLE `memo_connection` (
	`id` varchar(36) NOT NULL,
	`space_id` varchar(36) NOT NULL,
	`page_id` varchar(36) NOT NULL,
	`kind` enum('event','mail','article','file','post') NOT NULL,
	`target` varchar(255) COLLATE utf8mb4_bin NOT NULL,
	`occurrence_date` date DEFAULT NULL,
	`reference` varchar(500) DEFAULT NULL,
	`title` varchar(1000) NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_connection_page_idx` (`page_id`),
	KEY `memo_connection_target_idx` (`space_id`,`kind`,`target`),
	CONSTRAINT `memo_connection_space_fk` FOREIGN KEY (`space_id`) REFERENCES `memo_space` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_connection_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
