CREATE TABLE `memo_embedding` (
	`chunk_id` bigint unsigned NOT NULL,
	`model` varchar(100) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`content_hash` binary(32) NOT NULL,
	`vector` varbinary(1024) NOT NULL,
	PRIMARY KEY (`chunk_id`,`model`),
	CONSTRAINT `memo_embedding_chunk_fk` FOREIGN KEY (`chunk_id`) REFERENCES `memo_chunk` (`id`) ON DELETE CASCADE
);
