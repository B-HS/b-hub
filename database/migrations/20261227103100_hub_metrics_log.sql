CREATE TABLE `metrics_log` (
	`id` bigint AUTO_INCREMENT NOT NULL,
	`device_id` varchar(64) COLLATE utf8mb4_0900_bin NOT NULL,
	`token_id` int NOT NULL,
	`token_alias` varchar(100) NOT NULL,
	`hostname` varchar(255),
	`os` varchar(64),
	`arch` varchar(32),
	`agent_version` varchar(64),
	`payload` json NOT NULL,
	`received_at` timestamp(3) NOT NULL,
	CONSTRAINT `metrics_log_id` PRIMARY KEY(`id`),
	INDEX `idx_metrics_log_device_received` (`device_id`, `received_at`),
	INDEX `idx_metrics_log_token_received` (`token_id`, `received_at`),
	INDEX `idx_metrics_log_received` (`received_at`)
);
