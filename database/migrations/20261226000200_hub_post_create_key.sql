ALTER TABLE `posts`
	ADD COLUMN `create_key` varchar(36),
	ADD CONSTRAINT `uq_posts_create_key` UNIQUE(`create_key`);
