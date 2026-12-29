CREATE TABLE `memo_document` (
	`page_id` varchar(36) NOT NULL,
	`state` longblob NOT NULL,
	`schema_version` smallint unsigned NOT NULL,
	`revision` int unsigned NOT NULL DEFAULT 1,
	`size` int unsigned NOT NULL,
	`snippet` varchar(300) NOT NULL DEFAULT '',
	`projected_update_id` bigint unsigned NOT NULL DEFAULT 0,
	`projection_version` smallint unsigned NOT NULL DEFAULT 0,
	PRIMARY KEY (`page_id`),
	CONSTRAINT `memo_document_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
