CREATE TABLE `job_run` (
	`id` bigint AUTO_INCREMENT NOT NULL,
	`domain` varchar(32) NOT NULL,
	`name` varchar(64) NOT NULL,
	`status` varchar(16) NOT NULL,
	`started_at` timestamp(3) NOT NULL,
	`finished_at` timestamp(3),
	`result` json,
	`error_code` varchar(64),
	CONSTRAINT `job_run_id` PRIMARY KEY(`id`),
	INDEX `idx_job_run_name_started` (`domain`, `name`, `started_at`),
	INDEX `idx_job_run_started` (`started_at`)
);
