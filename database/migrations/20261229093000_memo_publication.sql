CREATE TABLE `memo_publication` (
	`page_id` varchar(36) NOT NULL,
	`slug` varchar(80) CHARACTER SET ascii COLLATE ascii_general_ci NOT NULL,
	`audience` enum('anyone','signed_in') NOT NULL,
	`options` json NOT NULL,
	`expires_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`page_id`),
	UNIQUE KEY `memo_publication_slug_unique` (`slug`),
	CONSTRAINT `memo_publication_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
