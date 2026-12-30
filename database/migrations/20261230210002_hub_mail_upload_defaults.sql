-- Nothing reads or writes these any more. They stay until this server has run for a while, so that the one before it still works.
ALTER TABLE `mail_uploads`
	ALTER COLUMN `filename` SET DEFAULT '',
	ALTER COLUMN `mime_type` SET DEFAULT '',
	ALTER COLUMN `size_bytes` SET DEFAULT 0;
