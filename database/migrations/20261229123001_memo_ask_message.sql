CREATE TABLE `memo_ask_message` (
	`id` varchar(36) NOT NULL,
	`ask_id` varchar(36) NOT NULL,
	`position` int unsigned NOT NULL,
	`role` enum('user','assistant') NOT NULL,
	`content` mediumtext NOT NULL,
	`sources` json DEFAULT NULL,
	`provider` varchar(20) DEFAULT NULL,
	`model_id` varchar(100) DEFAULT NULL,
	`input_tokens` int unsigned DEFAULT NULL,
	`output_tokens` int unsigned DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_ask_message_position_unique` (`ask_id`,`position`),
	CONSTRAINT `memo_ask_message_ask_fk` FOREIGN KEY (`ask_id`) REFERENCES `memo_ask` (`id`) ON DELETE CASCADE
);
