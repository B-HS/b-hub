ALTER TABLE `cloud_assets`
	ADD COLUMN `purpose` enum('drive','memo') NOT NULL DEFAULT 'drive',
	DROP INDEX `uq_cloud_assets_user_hash`,
	ADD CONSTRAINT `uq_cloud_assets_user_purpose_hash` UNIQUE (`user_id`,`purpose`,`file_hash`);
