CREATE TABLE `memo_comment` (
	`id` varchar(36) NOT NULL,
	`thread_id` varchar(36) NOT NULL,
	`author_id` varchar(36) DEFAULT NULL,
	`text` text NOT NULL,
	`edited_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_comment_thread_idx` (`thread_id`,`created_at`,`id`),
	KEY `memo_comment_author_idx` (`author_id`),
	CONSTRAINT `memo_comment_thread_fk` FOREIGN KEY (`thread_id`) REFERENCES `memo_thread` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_comment_author_fk` FOREIGN KEY (`author_id`) REFERENCES `user` (`id`) ON DELETE SET NULL
);
