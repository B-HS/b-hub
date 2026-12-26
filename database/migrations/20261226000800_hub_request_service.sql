ALTER TABLE `api_request_log`
	ADD COLUMN `service` varchar(32),
	ADD INDEX `idx_api_request_log_service_created_at` (`service`, `created_at`);
