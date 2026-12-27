CREATE TABLE `metrics_device` (
	`device_id` varchar(64) COLLATE utf8mb4_0900_bin NOT NULL,
	`token_id` int NOT NULL,
	`token_alias` varchar(100) NOT NULL,
	`hostname` varchar(255),
	`os` varchar(64),
	`arch` varchar(32),
	`agent_version` varchar(64),
	`interval_sec` int,
	`first_seen_at` timestamp(3) NOT NULL,
	`last_seen_at` timestamp(3) NOT NULL,
	CONSTRAINT `metrics_device_device_id` PRIMARY KEY(`device_id`)
);
