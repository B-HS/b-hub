CREATE TABLE `memo_file_page` (
	`file_id` varchar(36) NOT NULL,
	`page_id` varchar(36) NOT NULL,
	PRIMARY KEY (`file_id`,`page_id`),
	KEY `memo_file_page_page_idx` (`page_id`),
	CONSTRAINT `memo_file_page_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
