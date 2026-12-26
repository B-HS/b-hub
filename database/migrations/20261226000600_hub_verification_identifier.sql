ALTER TABLE `verification`
	MODIFY COLUMN `identifier` varchar(255) NOT NULL,
	ADD INDEX `idx_verification_identifier` (`identifier`);
