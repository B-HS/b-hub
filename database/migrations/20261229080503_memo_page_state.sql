CREATE TABLE `memo_page_state` (
	`user_id` varchar(36) NOT NULL,
	`page_id` varchar(36) NOT NULL,
	`favorite_position` varchar(64) CHARACTER SET ascii COLLATE ascii_bin DEFAULT NULL,
	`visited_at` timestamp(3) NULL DEFAULT NULL,
	PRIMARY KEY (`user_id`,`page_id`),
	KEY `memo_page_state_visited_idx` (`user_id`,`visited_at`),
	KEY `memo_page_state_page_idx` (`page_id`),
	CONSTRAINT `memo_page_state_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_page_state_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
