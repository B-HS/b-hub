CREATE TABLE `memo_index_model` (
	`role` enum('current','next') NOT NULL,
	`name` varchar(100) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`chosen_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`seen_at` timestamp(3) NULL DEFAULT NULL,
	PRIMARY KEY (`role`)
);
