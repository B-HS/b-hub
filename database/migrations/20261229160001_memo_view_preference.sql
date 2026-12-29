CREATE TABLE `memo_view_preference` (
	`user_id` varchar(36) NOT NULL,
	`view_id` varchar(36) NOT NULL,
	`config` json NOT NULL,
	PRIMARY KEY (`user_id`,`view_id`),
	KEY `memo_view_preference_view_idx` (`view_id`),
	CONSTRAINT `memo_view_preference_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_view_preference_view_fk` FOREIGN KEY (`view_id`) REFERENCES `memo_view` (`id`) ON DELETE CASCADE
);
