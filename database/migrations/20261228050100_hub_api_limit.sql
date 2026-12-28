CREATE TABLE `api_limit` (
	`user_id` varchar(36) NOT NULL,
	`requests_per_minute` int unsigned NOT NULL,
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`user_id`),
	CONSTRAINT `api_limit_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE,
	CONSTRAINT `api_limit_positive` CHECK (`requests_per_minute` > 0)
);

CREATE TABLE `api_limit_default` (
	`id` tinyint NOT NULL,
	`requests_per_minute` int unsigned NOT NULL,
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	CONSTRAINT `api_limit_default_single` CHECK (`id` = 1),
	CONSTRAINT `api_limit_default_positive` CHECK (`requests_per_minute` > 0)
);
