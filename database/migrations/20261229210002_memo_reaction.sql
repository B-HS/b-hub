CREATE TABLE `memo_reaction` (
	`comment_id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`emoji` varchar(64) COLLATE utf8mb4_bin NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`comment_id`,`user_id`,`emoji`),
	KEY `memo_reaction_user_idx` (`user_id`),
	CONSTRAINT `memo_reaction_comment_fk` FOREIGN KEY (`comment_id`) REFERENCES `memo_comment` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_reaction_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
