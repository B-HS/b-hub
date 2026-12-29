CREATE TABLE `memo_search` (
	`page_id` varchar(36) NOT NULL,
	`title` varchar(1000) NOT NULL,
	`body` longtext NOT NULL,
	`file_text` longtext NOT NULL,
	PRIMARY KEY (`page_id`),
	FULLTEXT KEY `memo_search_text_idx` (`title`,`body`,`file_text`) WITH PARSER ngram,
	CONSTRAINT `memo_search_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
