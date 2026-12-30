-- Copies for the blog were among the files of memos.
UPDATE `cloud_assets` SET `purpose` = 'blog' WHERE `purpose` = 'memo' AND `is_public` = TRUE AND `file_hash` LIKE 'public\_%';
