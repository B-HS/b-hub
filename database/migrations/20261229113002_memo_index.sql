CREATE TABLE `memo_index` (
	`space_id` varchar(36) NOT NULL,
	`indexer` enum('server','device') NOT NULL,
	`agreed_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`space_id`),
	KEY `memo_index_indexer_idx` (`indexer`),
	CONSTRAINT `memo_index_space_fk` FOREIGN KEY (`space_id`) REFERENCES `memo_space` (`id`) ON DELETE CASCADE
);
