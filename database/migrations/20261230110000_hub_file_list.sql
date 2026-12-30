-- Every file in object storage that belongs to a user is in one list, whichever application it is for.
ALTER TABLE `cloud_assets` MODIFY COLUMN `purpose` enum('drive','memo','blog','mail','ai') NOT NULL DEFAULT 'drive';
UPDATE `cloud_assets` SET `purpose` = 'blog' WHERE `purpose` = 'memo' AND `is_public` = TRUE AND `file_hash` LIKE 'public\_%';
-- Where a picture was before it moved. Posts and mails may still show it there.
ALTER TABLE `image_assets`
	ADD COLUMN `former_key` varchar(255),
	ADD CONSTRAINT `uq_image_assets_former_key` UNIQUE (`former_key`);
