ALTER TABLE `tags`
	MODIFY COLUMN `tag` varchar(255) COLLATE utf8mb4_0900_as_ci NOT NULL,
	ADD CONSTRAINT `uq_tags_tag` UNIQUE(`tag`);
