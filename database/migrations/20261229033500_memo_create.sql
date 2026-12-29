CREATE TABLE `memo_space` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`seq` bigint unsigned NOT NULL DEFAULT 0,
	`forgotten_seq` bigint unsigned NOT NULL DEFAULT 0,
	`settings` json NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_space_user_unique` (`user_id`),
	CONSTRAINT `memo_space_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_page` (
	`id` varchar(36) NOT NULL,
	`space_id` varchar(36) NOT NULL,
	`parent_id` varchar(36) DEFAULT NULL,
	`kind` enum('page','folder','smart_folder','database') NOT NULL,
	`system_name` enum('notes','quick_notes','math_notes','call_recordings','imported') DEFAULT NULL,
	`source_id` varchar(36) DEFAULT NULL,
	`item_number` int unsigned DEFAULT NULL,
	`is_template` boolean NOT NULL DEFAULT false,
	`position` varchar(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`title` varchar(1000) NOT NULL DEFAULT '',
	`icon` json DEFAULT NULL,
	`cover` json DEFAULT NULL,
	`style` json DEFAULT NULL,
	`filter` json DEFAULT NULL,
	`inherits_access` boolean NOT NULL DEFAULT true,
	`is_pinned` boolean NOT NULL DEFAULT false,
	`is_read_only` boolean NOT NULL DEFAULT false,
	`encryption` json DEFAULT NULL,
	`archived_at` timestamp(3) NULL DEFAULT NULL,
	`trashed_at` timestamp(3) NULL DEFAULT NULL,
	`trashed_by` varchar(36) DEFAULT NULL,
	`trash_root_id` varchar(36) DEFAULT NULL,
	`revision` int unsigned NOT NULL DEFAULT 1,
	`created_by` varchar(36) DEFAULT NULL,
	`updated_by` varchar(36) DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_page_system_unique` (`space_id`,`system_name`),
	UNIQUE KEY `memo_page_number_unique` (`source_id`,`item_number`),
	KEY `memo_page_tree_idx` (`space_id`,`parent_id`,`position`),
	KEY `memo_page_parent_idx` (`parent_id`),
	KEY `memo_page_source_idx` (`source_id`,`trashed_at`,`position`),
	KEY `memo_page_updated_idx` (`space_id`,`trashed_at`,`updated_at`),
	KEY `memo_page_trash_idx` (`trash_root_id`),
	CONSTRAINT `memo_page_space_fk` FOREIGN KEY (`space_id`) REFERENCES `memo_space` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_page_created_by_fk` FOREIGN KEY (`created_by`) REFERENCES `user` (`id`) ON DELETE SET NULL,
	CONSTRAINT `memo_page_updated_by_fk` FOREIGN KEY (`updated_by`) REFERENCES `user` (`id`) ON DELETE SET NULL
);

CREATE TABLE `memo_change` (
	`space_id` varchar(36) NOT NULL,
	`entity` enum('page','document','tag','file','source','property','view','schedule','grant','thread','settings') NOT NULL,
	`entity_id` varchar(36) NOT NULL,
	`seq` bigint unsigned NOT NULL,
	`page_id` varchar(36) DEFAULT NULL,
	`is_deleted` boolean NOT NULL DEFAULT false,
	`changed_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`space_id`,`entity`,`entity_id`),
	UNIQUE KEY `memo_change_seq_unique` (`space_id`,`seq`),
	KEY `memo_change_deleted_idx` (`is_deleted`,`changed_at`),
	CONSTRAINT `memo_change_space_fk` FOREIGN KEY (`space_id`) REFERENCES `memo_space` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_mutation` (
	`user_id` varchar(36) NOT NULL,
	`id` varchar(36) NOT NULL,
	`response` json NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`user_id`,`id`),
	KEY `memo_mutation_created_idx` (`created_at`),
	CONSTRAINT `memo_mutation_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
