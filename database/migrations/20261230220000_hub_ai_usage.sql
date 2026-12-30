-- How much of the AI services each user has used, by the part of the hub that asked. Each part counts for itself.
CREATE TABLE `ai_usage` (
	`user_id` varchar(36) NOT NULL,
	`day` char(10) NOT NULL,
	`consumer` varchar(20) NOT NULL,
	`calls` int NOT NULL DEFAULT 0,
	`input_tokens` bigint NOT NULL DEFAULT 0,
	`output_tokens` bigint NOT NULL DEFAULT 0,
	`cached_input_tokens` bigint NOT NULL DEFAULT 0,
	PRIMARY KEY (`user_id`,`day`,`consumer`),
	CONSTRAINT `ai_usage_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
