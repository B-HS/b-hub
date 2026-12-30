-- The list of files is the only place that says what a file is called, of what type it is and how large it is. Files that are not on it yet are added.
INSERT IGNORE INTO `cloud_assets` (`user_id`, `s3_key`, `original_name`, `mime_type`, `size_bytes`, `file_hash`, `upload_status`, `storage_tiers`,
                                   `purpose`, `is_public`, `created_at`, `updated_at`)
SELECT `user_id`, `r2_key`, `filename`, `mime_type`, `size_bytes`, CONCAT('mail_', UUID()), 'ready', 'L1', 'mail', `is_inline`, `created_at`, `created_at`
FROM `mail_uploads`
WHERE NOT EXISTS (SELECT 1 FROM `cloud_assets` WHERE `cloud_assets`.`s3_key` = `mail_uploads`.`r2_key`);
