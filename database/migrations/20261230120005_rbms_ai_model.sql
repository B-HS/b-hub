-- The model that a player has chosen for each service. The keys no longer belong to the game account.
CREATE TABLE `rbms_ai_model` (
	`account_id` varchar(36) NOT NULL,
	`provider` varchar(20) NOT NULL,
	`model` varchar(128) NOT NULL,
	PRIMARY KEY (`account_id`,`provider`),
	CONSTRAINT `rbms_ai_model_account_id_rbms_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
