CREATE TABLE `memo_property` (
	`id` varchar(36) NOT NULL,
	`source_id` varchar(36) NOT NULL,
	`name` varchar(100) COLLATE utf8mb4_0900_as_ci NOT NULL,
	`type` enum('title','text','number','select','multi_select','status','date','person','files','checkbox','url','email','phone','relation','rollup','formula','unique_id','created_time','created_by','edited_time','edited_by','place','button','verification') NOT NULL,
	`config` json DEFAULT NULL,
	`description` varchar(500) DEFAULT NULL,
	`position` varchar(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`deleted_at` timestamp(3) NULL DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `memo_property_source_idx` (`source_id`,`deleted_at`,`position`),
	CONSTRAINT `memo_property_source_fk` FOREIGN KEY (`source_id`) REFERENCES `memo_source` (`id`) ON DELETE CASCADE
);
