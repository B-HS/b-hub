CREATE TABLE `memo_mention` (
	`page_id` varchar(36) NOT NULL,
	`block_id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	PRIMARY KEY (`page_id`,`block_id`,`user_id`),
	KEY `memo_mention_user_idx` (`user_id`),
	CONSTRAINT `memo_mention_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
