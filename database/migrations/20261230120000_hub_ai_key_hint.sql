-- The last letters of a key, by which its owner recognizes it, and when its service accepted it last.
ALTER TABLE `ai_providers`
	ADD COLUMN `key_hint` varchar(4),
	ADD COLUMN `checked_at` timestamp(3) NULL;
