CREATE TABLE `memo_option` (
	`id` varchar(36) NOT NULL,
	`property_id` varchar(36) NOT NULL,
	`name` varchar(100) COLLATE utf8mb4_0900_as_ci NOT NULL,
	`color` varchar(20) DEFAULT NULL,
	`description` varchar(255) DEFAULT NULL,
	`status_group` enum('todo','in_progress','complete') DEFAULT NULL,
	`position` varchar(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_option_name_unique` (`property_id`,`name`),
	CONSTRAINT `memo_option_property_fk` FOREIGN KEY (`property_id`) REFERENCES `memo_property` (`id`) ON DELETE CASCADE
);
