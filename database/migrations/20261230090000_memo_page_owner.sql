ALTER TABLE `memo_page`
	ADD COLUMN `owner_id` varchar(36) DEFAULT NULL,
	ADD COLUMN `verification` json DEFAULT NULL,
	ADD CONSTRAINT `memo_page_owner_fk` FOREIGN KEY (`owner_id`) REFERENCES `user` (`id`) ON DELETE SET NULL;
