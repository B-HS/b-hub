ALTER TABLE `mail_accounts`
	ADD COLUMN `attachments_saved_since` timestamp(3) NULL,
	ADD COLUMN `attachments_folder_id` varchar(36) NULL;
