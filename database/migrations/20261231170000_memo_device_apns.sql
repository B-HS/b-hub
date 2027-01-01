ALTER TABLE `memo_device`
	ADD COLUMN `apns` json DEFAULT NULL AFTER `subscription`;
