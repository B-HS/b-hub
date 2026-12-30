-- Does for the pictures of the AI what the one before does for the files of mails.
INSERT IGNORE INTO `cloud_assets` (`user_id`, `s3_key`, `original_name`, `mime_type`, `size_bytes`, `file_hash`, `upload_status`, `storage_tiers`,
                                   `purpose`, `is_public`, `created_at`, `updated_at`)
SELECT `user_id`, `r2_key`, `filename`, `mime_type`, `size_bytes`, CONCAT('ai_', UUID()), 'ready', 'L1', 'ai', FALSE, `created_at`, `created_at`
FROM `ai_attachments`
WHERE NOT EXISTS (SELECT 1 FROM `cloud_assets` WHERE `cloud_assets`.`s3_key` = `ai_attachments`.`r2_key`);
