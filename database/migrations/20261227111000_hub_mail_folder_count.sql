ALTER TABLE `mail_messages`
	DROP INDEX `idx_mail_messages_folder`,
	ADD INDEX `idx_mail_messages_folder_read` (`folder_id`, `is_read`);
