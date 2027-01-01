-- Files are in the storage since the hub has one. No file had a path on the disk any more.
ALTER TABLE `cloud_assets` DROP COLUMN `local_path`;
