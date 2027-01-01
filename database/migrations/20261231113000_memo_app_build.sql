CREATE TABLE `memo_app_build` (
	`platform` varchar(10) NOT NULL,
	`build` int unsigned NOT NULL,
	`version` varchar(30) NOT NULL,
	`file_key` varchar(255) NOT NULL,
	`file_name` varchar(100) NOT NULL,
	`size_bytes` bigint NOT NULL,
	`is_ready` boolean NOT NULL DEFAULT false,
	`created_at` datetime(3) NOT NULL,
	PRIMARY KEY (`platform`,`build`)
);
