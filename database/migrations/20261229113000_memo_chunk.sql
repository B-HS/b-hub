CREATE TABLE `memo_chunk` (
	`id` bigint unsigned NOT NULL AUTO_INCREMENT,
	`page_id` varchar(36) NOT NULL,
	`position` int unsigned NOT NULL,
	`block_id` varchar(36) DEFAULT NULL,
	`content` text NOT NULL,
	`content_hash` binary(32) NOT NULL,
	PRIMARY KEY (`id`),
	KEY `memo_chunk_page_idx` (`page_id`,`position`),
	FULLTEXT KEY `memo_chunk_content_idx` (`content`) WITH PARSER ngram,
	CONSTRAINT `memo_chunk_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
