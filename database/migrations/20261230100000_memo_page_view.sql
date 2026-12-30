CREATE TABLE `memo_page_view` (
	`page_id` varchar(36) NOT NULL,
	`day` date NOT NULL,
	`count` int unsigned NOT NULL,
	PRIMARY KEY (`page_id`,`day`),
	CONSTRAINT `memo_page_view_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
