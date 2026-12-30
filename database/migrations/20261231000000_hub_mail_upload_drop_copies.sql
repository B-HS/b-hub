-- The list of files says the same. The server before the one that stopped reading these cannot run any more after this.
ALTER TABLE `mail_uploads`
	DROP COLUMN `filename`,
	DROP COLUMN `mime_type`,
	DROP COLUMN `size_bytes`;
