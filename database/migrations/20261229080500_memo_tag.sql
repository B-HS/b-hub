CREATE TABLE `memo_tag` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`name` varchar(100) COLLATE utf8mb4_0900_as_ci NOT NULL,
	`color` varchar(20) DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_tag_name_unique` (`user_id`,`name`),
	CONSTRAINT `memo_tag_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
