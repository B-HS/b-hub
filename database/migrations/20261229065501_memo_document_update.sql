CREATE TABLE `memo_document_update` (
	`id` bigint unsigned NOT NULL AUTO_INCREMENT,
	`page_id` varchar(36) NOT NULL,
	`mutation_id` varchar(36) NOT NULL,
	`content` mediumblob NOT NULL,
	`created_by` varchar(36) DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_document_update_mutation_unique` (`page_id`,`mutation_id`),
	CONSTRAINT `memo_document_update_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_document_update_user_fk` FOREIGN KEY (`created_by`) REFERENCES `user` (`id`) ON DELETE SET NULL
);
