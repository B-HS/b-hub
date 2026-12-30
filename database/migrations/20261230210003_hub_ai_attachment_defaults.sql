ALTER TABLE `ai_attachments`
	ALTER COLUMN `filename` SET DEFAULT '',
	ALTER COLUMN `mime_type` SET DEFAULT '',
	ALTER COLUMN `size_bytes` SET DEFAULT 0;
