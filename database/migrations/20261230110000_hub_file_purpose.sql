-- Every file in object storage that belongs to a user is in one list, whichever application it is for.
ALTER TABLE `cloud_assets` MODIFY COLUMN `purpose` enum('drive','memo','blog','mail','ai') NOT NULL DEFAULT 'drive';
