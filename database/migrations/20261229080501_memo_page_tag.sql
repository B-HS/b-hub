CREATE TABLE `memo_page_tag` (
	`page_id` varchar(36) NOT NULL,
	`tag_id` varchar(36) NOT NULL,
	PRIMARY KEY (`page_id`,`tag_id`),
	KEY `memo_page_tag_tag_idx` (`tag_id`),
	CONSTRAINT `memo_page_tag_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_page_tag_tag_fk` FOREIGN KEY (`tag_id`) REFERENCES `memo_tag` (`id`) ON DELETE CASCADE
);
