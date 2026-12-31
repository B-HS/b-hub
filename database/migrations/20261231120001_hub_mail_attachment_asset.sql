ALTER TABLE `mail_attachments`
	ADD COLUMN `asset_id` int NULL,
	ADD COLUMN `save_tries_left` tinyint unsigned NOT NULL DEFAULT 0,
	ADD INDEX `idx_mail_attachments_save_tries_left` (`save_tries_left`),
	ADD CONSTRAINT `mail_attachments_asset_id_cloud_assets_id_fk` FOREIGN KEY (`asset_id`) REFERENCES `cloud_assets`(`id`) ON DELETE SET NULL;
