CREATE TABLE `account_merge` (
	`site` varchar(16) NOT NULL,
	`old_user_id` varchar(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`is_primary` boolean NOT NULL,
	`merged_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	CONSTRAINT `account_merge_site_old_user_id` PRIMARY KEY(`site`,`old_user_id`),
	CONSTRAINT `account_merge_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`)
);
