ALTER TABLE `account`
	MODIFY COLUMN `account_id` varchar(255) NOT NULL,
	MODIFY COLUMN `provider_id` varchar(32) NOT NULL,
	ADD CONSTRAINT `uq_account_provider_account` UNIQUE(`provider_id`,`account_id`);
