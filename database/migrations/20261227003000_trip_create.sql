CREATE TABLE `trip_profile` (
	`user_id` varchar(36) NOT NULL,
	`name` varchar(255) NOT NULL,
	`username` varchar(255) COLLATE utf8mb4_0900_ai_ci DEFAULT NULL,
	`display_username` text,
	`image` text,
	`bio` varchar(300) DEFAULT NULL,
	`banner_url` varchar(500) DEFAULT NULL,
	`banner_upload_id` varchar(36) DEFAULT NULL,
	`banned` tinyint(1) NOT NULL DEFAULT '0',
	`ban_reason` text,
	`ban_expires` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`user_id`),
	UNIQUE KEY `trip_profile_username_unique` (`username`),
	KEY `trip_profile_banner_upload_id_trip_upload_id_fk` (`banner_upload_id`),
	CONSTRAINT `trip_profile_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_ai_key` (
	`user_id` varchar(36) NOT NULL,
	`provider` enum('openai','anthropic','ollama') NOT NULL,
	`ciphertext` text NOT NULL,
	`iv` varchar(32) NOT NULL,
	`tag` varchar(32) NOT NULL,
	`hint` varchar(4) NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`user_id`,`provider`),
	KEY `ai_key_provider_idx` (`provider`),
	CONSTRAINT `trip_ai_key_user_id_trip_profile_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_board` (
	`id` varchar(36) NOT NULL,
	`key` varchar(40) NOT NULL,
	`name` varchar(40) NOT NULL,
	`kind` enum('free','qna','review') NOT NULL,
	`description` varchar(200) DEFAULT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`id`),
	UNIQUE KEY `board_key_idx` (`key`)
);
CREATE TABLE `trip_developer_api_token` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`token_hash` varchar(64) NOT NULL,
	`token_prefix` varchar(32) NOT NULL,
	`token_last4` varchar(4) NOT NULL,
	`label` varchar(80) NOT NULL,
	`scopes` json NOT NULL,
	`expires_at` timestamp(3) NULL DEFAULT NULL,
	`last_used_at` timestamp(3) NULL DEFAULT NULL,
	`revoked_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`id`),
	UNIQUE KEY `developer_api_token_hash_idx` (`token_hash`),
	KEY `developer_api_token_user_id_idx` (`user_id`),
	KEY `developer_api_token_active_idx` (`user_id`,`revoked_at`),
	CONSTRAINT `trip_developer_api_token_user_id_trip_profile_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_point_ledger` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`delta` int NOT NULL,
	`reason` enum('answer','accepted','revoked') NOT NULL,
	`ref_id` varchar(36) NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`id`),
	UNIQUE KEY `point_ledger_user_reason_ref_idx` (`user_id`,`reason`,`ref_id`),
	CONSTRAINT `trip_point_ledger_user_id_trip_profile_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_report` (
	`id` varchar(36) NOT NULL,
	`reporter_id` varchar(36) NOT NULL,
	`kind` enum('post','comment','user') NOT NULL,
	`target_id` varchar(36) NOT NULL,
	`reason` enum('spam','harassment','obscenity','defamation','illegal','privacy','other') NOT NULL,
	`memo` varchar(500) DEFAULT NULL,
	`status` enum('open','hidden','dismissed','banned') NOT NULL DEFAULT 'open',
	`handled_by` varchar(36) DEFAULT NULL,
	`handled_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`id`),
	UNIQUE KEY `report_reporter_kind_target_idx` (`reporter_id`,`kind`,`target_id`),
	KEY `trip_report_handled_by_trip_profile_user_id_fk` (`handled_by`),
	KEY `report_status_created_at_idx` (`status`,`created_at`),
	CONSTRAINT `trip_report_handled_by_trip_profile_user_id_fk` FOREIGN KEY (`handled_by`) REFERENCES `trip_profile` (`user_id`) ON DELETE SET NULL,
	CONSTRAINT `trip_report_reporter_id_trip_profile_user_id_fk` FOREIGN KEY (`reporter_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_trip` (
	`id` varchar(36) NOT NULL,
	`owner_id` varchar(36) NOT NULL,
	`title` varchar(120) NOT NULL,
	`eyebrow` varchar(120) DEFAULT NULL,
	`destination` varchar(120) NOT NULL,
	`start_date` date NOT NULL,
	`end_date` date NOT NULL,
	`period_note` varchar(200) DEFAULT NULL,
	`disclaimer` varchar(300) DEFAULT NULL,
	`verified_on` date DEFAULT NULL,
	`buffer_policy` text,
	`booking_note` text,
	`footer_note` text,
	`share_slug` varchar(64) COLLATE utf8mb4_0900_ai_ci DEFAULT NULL,
	`is_public` tinyint(1) NOT NULL DEFAULT '0',
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	`nights` int DEFAULT NULL,
	`days` int DEFAULT NULL,
	`sidebar_note` text,
	`like_count` int NOT NULL DEFAULT '0',
	`departure_airport_code` varchar(3) DEFAULT NULL,
	`revision` int NOT NULL DEFAULT '0',
	PRIMARY KEY (`id`),
	UNIQUE KEY `trip_share_slug_idx` (`share_slug`),
	KEY `trip_owner_id_idx` (`owner_id`),
	CONSTRAINT `trip_trip_owner_id_trip_profile_user_id_fk` FOREIGN KEY (`owner_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_upload` (
	`id` varchar(36) NOT NULL,
	`owner_id` varchar(36) NOT NULL,
	`kind` enum('booking','avatar','banner','post') NOT NULL,
	`key` varchar(300) NOT NULL,
	`url` varchar(500) NOT NULL,
	`mime` varchar(80) NOT NULL,
	`size` int NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`id`),
	KEY `upload_owner_id_idx` (`owner_id`),
	CONSTRAINT `trip_upload_owner_id_trip_profile_user_id_fk` FOREIGN KEY (`owner_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_user_block` (
	`blocker_id` varchar(36) NOT NULL,
	`blocked_id` varchar(36) NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`blocker_id`,`blocked_id`),
	KEY `user_block_blocked_id_idx` (`blocked_id`),
	CONSTRAINT `trip_user_block_blocked_id_trip_profile_user_id_fk` FOREIGN KEY (`blocked_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE,
	CONSTRAINT `trip_user_block_blocker_id_trip_profile_user_id_fk` FOREIGN KEY (`blocker_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_user_consent` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`document` varchar(32) NOT NULL,
	`version` varchar(32) NOT NULL,
	`accepted_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`id`),
	UNIQUE KEY `user_consent_user_document_version_idx` (`user_id`,`document`,`version`),
	KEY `user_consent_user_id_idx` (`user_id`),
	CONSTRAINT `trip_user_consent_user_id_trip_profile_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_ai_conversation` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`trip_id` varchar(36) NOT NULL,
	`title` varchar(160) DEFAULT NULL,
	`provider` enum('openai','anthropic','ollama') NOT NULL,
	`model` varchar(160) NOT NULL,
	`reasoning_effort` enum('low','medium','high') DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`id`),
	KEY `ai_conversation_user_id_idx` (`user_id`),
	KEY `ai_conversation_trip_id_idx` (`trip_id`),
	CONSTRAINT `trip_ai_conversation_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_ai_conversation_user_id_trip_profile_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_booking` (
	`id` varchar(36) NOT NULL,
	`trip_id` varchar(36) NOT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`title` varchar(120) NOT NULL,
	`when_label` varchar(120) DEFAULT NULL,
	`priority` enum('p1','p2','p3','onsite') NOT NULL DEFAULT 'p2',
	`link_label` varchar(120) DEFAULT NULL,
	`link_url` varchar(500) DEFAULT NULL,
	`action_note` varchar(200) DEFAULT NULL,
	`plan_status` varchar(80) DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `booking_trip_id_idx` (`trip_id`),
	CONSTRAINT `trip_booking_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_day` (
	`id` varchar(36) NOT NULL,
	`trip_id` varchar(36) NOT NULL,
	`day_index` int NOT NULL,
	`date` date NOT NULL,
	`short_label` varchar(40) NOT NULL,
	`title` varchar(120) NOT NULL,
	`subtitle` varchar(200) DEFAULT NULL,
	`overview` text,
	`plan_headline` varchar(255) DEFAULT NULL,
	`plan_note` text,
	`closing_headline` varchar(255) DEFAULT NULL,
	`closing_note` text,
	`morning_summary` varchar(120) DEFAULT NULL,
	`afternoon_summary` varchar(120) DEFAULT NULL,
	`evening_summary` varchar(120) DEFAULT NULL,
	PRIMARY KEY (`id`),
	UNIQUE KEY `day_trip_index_idx` (`trip_id`,`day_index`),
	KEY `day_trip_id_idx` (`trip_id`),
	CONSTRAINT `trip_day_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_destination` (
	`id` varchar(36) NOT NULL,
	`trip_id` varchar(36) NOT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`country_code` varchar(2) NOT NULL,
	`city` varchar(80) DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`id`),
	KEY `destination_trip_id_idx` (`trip_id`),
	CONSTRAINT `trip_destination_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_developer_api_idempotency` (
	`token_id` varchar(36) NOT NULL,
	`idempotency_key` varchar(255) COLLATE utf8mb4_0900_ai_ci NOT NULL,
	`request_hash` varchar(64) NOT NULL,
	`claim_nonce` varchar(36) NOT NULL,
	`status` enum('processing','completed') NOT NULL DEFAULT 'processing',
	`response` json DEFAULT NULL,
	`response_status` int DEFAULT NULL,
	`response_headers` json DEFAULT NULL,
	`claimed_at` timestamp(3) NOT NULL DEFAULT (now()),
	`completed_at` timestamp(3) NULL DEFAULT NULL,
	PRIMARY KEY (`token_id`,`idempotency_key`),
	KEY `developer_api_idempotency_claimed_idx` (`claimed_at`),
	KEY `developer_api_idempotency_completed_idx` (`completed_at`),
	CONSTRAINT `developer_api_idempotency_token_fk` FOREIGN KEY (`token_id`) REFERENCES `trip_developer_api_token` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_developer_api_rate_limit` (
	`token_id` varchar(36) NOT NULL,
	`bucket` enum('read','write') NOT NULL,
	`window_started_at` timestamp(3) NOT NULL,
	`request_count` int NOT NULL DEFAULT '0',
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`token_id`,`bucket`),
	KEY `developer_api_rate_limit_window_idx` (`window_started_at`),
	CONSTRAINT `developer_api_rate_limit_token_fk` FOREIGN KEY (`token_id`) REFERENCES `trip_developer_api_token` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_favorite` (
	`user_id` varchar(36) NOT NULL,
	`trip_id` varchar(36) NOT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`user_id`,`trip_id`),
	KEY `favorite_trip_id_idx` (`trip_id`),
	CONSTRAINT `trip_favorite_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_favorite_user_id_trip_profile_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_flight` (
	`id` varchar(36) NOT NULL,
	`trip_id` varchar(36) NOT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`direction` enum('outbound','inbound') NOT NULL,
	`label` varchar(120) NOT NULL,
	`depart_code` varchar(8) NOT NULL,
	`depart_time` varchar(8) NOT NULL,
	`depart_terminal` varchar(32) DEFAULT NULL,
	`arrive_code` varchar(8) NOT NULL,
	`arrive_time` varchar(8) NOT NULL,
	`arrive_terminal` varchar(32) DEFAULT NULL,
	`flight_number` varchar(32) DEFAULT NULL,
	`note` varchar(200) DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `flight_trip_id_idx` (`trip_id`),
	CONSTRAINT `trip_flight_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_info_section` (
	`id` varchar(36) NOT NULL,
	`trip_id` varchar(36) NOT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`title` varchar(120) NOT NULL,
	`is_default_open` tinyint(1) NOT NULL DEFAULT '0',
	PRIMARY KEY (`id`),
	KEY `info_section_trip_id_idx` (`trip_id`),
	CONSTRAINT `trip_info_section_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_invite` (
	`id` varchar(36) NOT NULL,
	`trip_id` varchar(36) NOT NULL,
	`email` varchar(255) COLLATE utf8mb4_0900_ai_ci NOT NULL,
	`role` enum('owner','editor','viewer') NOT NULL,
	`invited_by` varchar(36) NOT NULL,
	`accepted_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`id`),
	UNIQUE KEY `invite_trip_email_idx` (`trip_id`,`email`),
	KEY `trip_invite_invited_by_trip_profile_user_id_fk` (`invited_by`),
	KEY `invite_email_idx` (`email`),
	CONSTRAINT `trip_invite_invited_by_trip_profile_user_id_fk` FOREIGN KEY (`invited_by`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE,
	CONSTRAINT `trip_invite_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_like` (
	`user_id` varchar(36) NOT NULL,
	`trip_id` varchar(36) NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`user_id`,`trip_id`),
	KEY `like_trip_id_idx` (`trip_id`),
	CONSTRAINT `trip_like_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_like_user_id_trip_profile_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_lodging` (
	`id` varchar(36) NOT NULL,
	`trip_id` varchar(36) NOT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`name` varchar(160) NOT NULL,
	`name_local` varchar(160) DEFAULT NULL,
	`address` varchar(255) DEFAULT NULL,
	`access_note` varchar(255) DEFAULT NULL,
	`check_in` varchar(8) DEFAULT NULL,
	`check_out` varchar(8) DEFAULT NULL,
	`url` varchar(500) DEFAULT NULL,
	`note` varchar(255) DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `lodging_trip_id_idx` (`trip_id`),
	CONSTRAINT `trip_lodging_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_member` (
	`trip_id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`role` enum('owner','editor','viewer') NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`trip_id`,`user_id`),
	KEY `member_user_id_idx` (`user_id`),
	CONSTRAINT `trip_member_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_member_user_id_trip_profile_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_post` (
	`id` varchar(36) NOT NULL,
	`board_id` varchar(36) NOT NULL,
	`author_id` varchar(36) NOT NULL,
	`title` varchar(120) NOT NULL,
	`body` json NOT NULL,
	`excerpt` varchar(300) NOT NULL,
	`trip_id` varchar(36) DEFAULT NULL,
	`view_count` int NOT NULL DEFAULT '0',
	`like_count` int NOT NULL DEFAULT '0',
	`comment_count` int NOT NULL DEFAULT '0',
	`accepted_comment_id` varchar(36) DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	`deleted_at` timestamp(3) NULL DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `post_board_created_at_idx` (`board_id`,`created_at`),
	KEY `post_author_id_idx` (`author_id`),
	KEY `post_trip_id_idx` (`trip_id`),
	CONSTRAINT `trip_post_author_id_trip_profile_user_id_fk` FOREIGN KEY (`author_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE,
	CONSTRAINT `trip_post_board_id_trip_board_id_fk` FOREIGN KEY (`board_id`) REFERENCES `trip_board` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_post_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE SET NULL
);
CREATE TABLE `trip_schedule_kind` (
	`id` varchar(36) NOT NULL,
	`trip_id` varchar(36) NOT NULL,
	`key` varchar(40) NOT NULL,
	`label` varchar(40) NOT NULL,
	`legend_label` varchar(80) NOT NULL,
	`color_token` enum('muted','success','warning','destructive','chart-1','chart-2','chart-3','chart-4','chart-5') NOT NULL DEFAULT 'muted',
	`buffer_label` varchar(80) DEFAULT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	PRIMARY KEY (`id`),
	UNIQUE KEY `schedule_kind_trip_key_idx` (`trip_id`,`key`),
	KEY `schedule_kind_trip_id_idx` (`trip_id`),
	CONSTRAINT `trip_schedule_kind_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_sidebar_link` (
	`id` varchar(36) NOT NULL,
	`trip_id` varchar(36) NOT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`label` varchar(80) NOT NULL,
	`url` varchar(500) NOT NULL,
	`description` varchar(200) DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `sidebar_link_trip_id_idx` (`trip_id`),
	CONSTRAINT `trip_sidebar_link_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_ai_message` (
	`id` varchar(36) NOT NULL,
	`conversation_id` varchar(36) NOT NULL,
	`role` enum('user','assistant') NOT NULL,
	`content` text NOT NULL,
	`provider` enum('openai','anthropic','ollama') DEFAULT NULL,
	`model` varchar(160) DEFAULT NULL,
	`input_tokens` int DEFAULT NULL,
	`output_tokens` int DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`job_id` varchar(36) DEFAULT NULL,
	PRIMARY KEY (`id`),
	UNIQUE KEY `ai_message_job_idx` (`job_id`),
	KEY `ai_message_conversation_id_idx` (`conversation_id`),
	CONSTRAINT `trip_ai_message_conversation_id_trip_ai_conversation_id_fk` FOREIGN KEY (`conversation_id`) REFERENCES `trip_ai_conversation` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_booking_attachment` (
	`id` varchar(36) NOT NULL,
	`booking_id` varchar(36) NOT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`kind` enum('image','link') NOT NULL DEFAULT 'link',
	`url` varchar(500) NOT NULL,
	`label` varchar(80) DEFAULT NULL,
	`upload_id` varchar(36) DEFAULT NULL,
	`created_by` varchar(36) DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `booking_attachment_booking_id_idx` (`booking_id`),
	KEY `booking_attachment_upload_id_idx` (`upload_id`),
	CONSTRAINT `trip_booking_attachment_booking_id_trip_booking_id_fk` FOREIGN KEY (`booking_id`) REFERENCES `trip_booking` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_booking_attachment_upload_id_trip_upload_id_fk` FOREIGN KEY (`upload_id`) REFERENCES `trip_upload` (`id`) ON DELETE SET NULL
);
CREATE TABLE `trip_booking_check` (
	`booking_id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`checked_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`booking_id`,`user_id`),
	KEY `booking_check_user_id_idx` (`user_id`),
	CONSTRAINT `trip_booking_check_booking_id_trip_booking_id_fk` FOREIGN KEY (`booking_id`) REFERENCES `trip_booking` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_booking_check_user_id_trip_profile_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_comment` (
	`id` varchar(36) NOT NULL,
	`post_id` varchar(36) NOT NULL,
	`author_id` varchar(36) NOT NULL,
	`parent_id` varchar(36) DEFAULT NULL,
	`body` text NOT NULL,
	`is_accepted` tinyint(1) NOT NULL DEFAULT '0',
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	`deleted_at` timestamp(3) NULL DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `trip_comment_parent_id_trip_comment_id_fk` (`parent_id`),
	KEY `comment_post_id_idx` (`post_id`),
	KEY `comment_author_id_idx` (`author_id`),
	CONSTRAINT `trip_comment_author_id_trip_profile_user_id_fk` FOREIGN KEY (`author_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE,
	CONSTRAINT `trip_comment_parent_id_trip_comment_id_fk` FOREIGN KEY (`parent_id`) REFERENCES `trip_comment` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_comment_post_id_trip_post_id_fk` FOREIGN KEY (`post_id`) REFERENCES `trip_post` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_day_fact` (
	`id` varchar(36) NOT NULL,
	`day_id` varchar(36) NOT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`label` varchar(80) NOT NULL,
	`value` varchar(255) NOT NULL,
	PRIMARY KEY (`id`),
	KEY `day_fact_day_id_idx` (`day_id`),
	CONSTRAINT `trip_day_fact_day_id_trip_day_id_fk` FOREIGN KEY (`day_id`) REFERENCES `trip_day` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_day_memo` (
	`day_id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`content` text NOT NULL,
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`day_id`,`user_id`),
	KEY `day_memo_user_id_idx` (`user_id`),
	CONSTRAINT `trip_day_memo_day_id_trip_day_id_fk` FOREIGN KEY (`day_id`) REFERENCES `trip_day` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_day_memo_user_id_trip_profile_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_day_note` (
	`id` varchar(36) NOT NULL,
	`day_id` varchar(36) NOT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`leading` text,
	`link_label` varchar(120) DEFAULT NULL,
	`link_url` varchar(500) DEFAULT NULL,
	`trailing` text,
	PRIMARY KEY (`id`),
	KEY `day_note_day_id_idx` (`day_id`),
	CONSTRAINT `trip_day_note_day_id_trip_day_id_fk` FOREIGN KEY (`day_id`) REFERENCES `trip_day` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_info_block` (
	`id` varchar(36) NOT NULL,
	`section_id` varchar(36) NOT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`kind` enum('paragraph','bullet','heading','day_table') NOT NULL DEFAULT 'paragraph',
	`emphasis` varchar(255) DEFAULT NULL,
	`text` text,
	`link_label` varchar(120) DEFAULT NULL,
	`link_url` varchar(500) DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `info_block_section_id_idx` (`section_id`),
	CONSTRAINT `trip_info_block_section_id_trip_info_section_id_fk` FOREIGN KEY (`section_id`) REFERENCES `trip_info_section` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_post_like` (
	`user_id` varchar(36) NOT NULL,
	`post_id` varchar(36) NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`user_id`,`post_id`),
	KEY `post_like_post_id_idx` (`post_id`),
	CONSTRAINT `trip_post_like_post_id_trip_post_id_fk` FOREIGN KEY (`post_id`) REFERENCES `trip_post` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_post_like_user_id_trip_profile_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_route` (
	`id` varchar(36) NOT NULL,
	`day_id` varchar(36) NOT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`origin` varchar(120) NOT NULL,
	`destination` varchar(120) NOT NULL,
	`minutes` int NOT NULL,
	`path_text` varchar(255) DEFAULT NULL,
	`formula` varchar(255) DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `route_day_id_idx` (`day_id`),
	CONSTRAINT `trip_route_day_id_trip_day_id_fk` FOREIGN KEY (`day_id`) REFERENCES `trip_day` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_schedule_item` (
	`id` varchar(36) NOT NULL,
	`day_id` varchar(36) NOT NULL,
	`sort_order` int NOT NULL DEFAULT '0',
	`time_label` varchar(40) NOT NULL,
	`title` varchar(200) NOT NULL,
	`note` varchar(300) DEFAULT NULL,
	`buffer_note` varchar(80) DEFAULT NULL,
	`map_query` varchar(200) DEFAULT NULL,
	`kind_id` varchar(36) NOT NULL,
	PRIMARY KEY (`id`),
	KEY `schedule_item_day_id_idx` (`day_id`),
	KEY `schedule_item_kind_id_idx` (`kind_id`),
	CONSTRAINT `trip_schedule_item_day_id_trip_day_id_fk` FOREIGN KEY (`day_id`) REFERENCES `trip_day` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_schedule_item_kind_id_trip_schedule_kind_id_fk` FOREIGN KEY (`kind_id`) REFERENCES `trip_schedule_kind` (`id`) ON DELETE RESTRICT
);
CREATE TABLE `trip_ai_job` (
	`id` varchar(36) NOT NULL,
	`conversation_id` varchar(36) NOT NULL,
	`user_message_id` varchar(36) NOT NULL,
	`kind` enum('question','proposal') NOT NULL,
	`status` enum('queued','running','done','failed') NOT NULL DEFAULT 'queued',
	`attempts` int NOT NULL DEFAULT '0',
	`error` varchar(500) DEFAULT NULL,
	`proposal` json DEFAULT NULL,
	`lease_id` varchar(36) DEFAULT NULL,
	`lease_expires_at` timestamp(3) NULL DEFAULT NULL,
	`completed_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`id`),
	KEY `trip_ai_job_user_message_id_trip_ai_message_id_fk` (`user_message_id`),
	KEY `ai_job_conversation_id_idx` (`conversation_id`),
	KEY `ai_job_status_idx` (`status`),
	CONSTRAINT `trip_ai_job_conversation_id_trip_ai_conversation_id_fk` FOREIGN KEY (`conversation_id`) REFERENCES `trip_ai_conversation` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_ai_job_user_message_id_trip_ai_message_id_fk` FOREIGN KEY (`user_message_id`) REFERENCES `trip_ai_message` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_schedule_check` (
	`schedule_item_id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`checked_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`schedule_item_id`,`user_id`),
	KEY `schedule_check_user_id_idx` (`user_id`),
	CONSTRAINT `trip_schedule_check_schedule_item_id_trip_schedule_item_id_fk` FOREIGN KEY (`schedule_item_id`) REFERENCES `trip_schedule_item` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_schedule_check_user_id_trip_profile_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
CREATE TABLE `trip_ai_dispatch` (
	`job_id` varchar(36) NOT NULL,
	`status` enum('queued','sending','sent','failed') NOT NULL DEFAULT 'queued',
	`attempts` int NOT NULL DEFAULT '0',
	`lease_id` varchar(36) DEFAULT NULL,
	`lease_expires_at` timestamp(3) NULL DEFAULT NULL,
	`next_attempt_at` timestamp(3) NULL DEFAULT NULL,
	`last_error` varchar(500) DEFAULT NULL,
	`last_attempt_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`job_id`),
	KEY `ai_dispatch_status_idx` (`status`,`next_attempt_at`),
	CONSTRAINT `trip_ai_dispatch_job_id_trip_ai_job_id_fk` FOREIGN KEY (`job_id`) REFERENCES `trip_ai_job` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_ai_proposal` (
	`id` varchar(36) NOT NULL,
	`job_id` varchar(36) NOT NULL,
	`trip_id` varchar(36) NOT NULL,
	`status` enum('pending','approved','applying','rejected','applied') NOT NULL DEFAULT 'pending',
	`changes` json NOT NULL,
	`base_trip_updated_at` timestamp(3) NULL DEFAULT NULL,
	`lease_id` varchar(36) DEFAULT NULL,
	`lease_expires_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	`base_trip_revision` int DEFAULT NULL,
	PRIMARY KEY (`id`),
	UNIQUE KEY `ai_proposal_job_idx` (`job_id`),
	KEY `ai_proposal_trip_id_idx` (`trip_id`),
	CONSTRAINT `trip_ai_proposal_job_id_trip_ai_job_id_fk` FOREIGN KEY (`job_id`) REFERENCES `trip_ai_job` (`id`) ON DELETE CASCADE,
	CONSTRAINT `trip_ai_proposal_trip_id_trip_trip_id_fk` FOREIGN KEY (`trip_id`) REFERENCES `trip_trip` (`id`) ON DELETE CASCADE
);
CREATE TABLE `trip_ai_usage` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`conversation_id` varchar(36) DEFAULT NULL,
	`job_id` varchar(36) DEFAULT NULL,
	`provider` enum('openai','anthropic','ollama') NOT NULL,
	`model` varchar(160) NOT NULL,
	`input_tokens` int NOT NULL DEFAULT '0',
	`output_tokens` int NOT NULL DEFAULT '0',
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	PRIMARY KEY (`id`),
	UNIQUE KEY `ai_usage_job_idx` (`job_id`),
	KEY `trip_ai_usage_conversation_id_trip_ai_conversation_id_fk` (`conversation_id`),
	KEY `ai_usage_user_created_at_idx` (`user_id`,`created_at`),
	CONSTRAINT `trip_ai_usage_conversation_id_trip_ai_conversation_id_fk` FOREIGN KEY (`conversation_id`) REFERENCES `trip_ai_conversation` (`id`) ON DELETE SET NULL,
	CONSTRAINT `trip_ai_usage_job_id_trip_ai_job_id_fk` FOREIGN KEY (`job_id`) REFERENCES `trip_ai_job` (`id`) ON DELETE SET NULL,
	CONSTRAINT `trip_ai_usage_user_id_trip_profile_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `trip_profile` (`user_id`) ON DELETE CASCADE
);
ALTER TABLE `trip_profile` ADD CONSTRAINT `trip_profile_banner_upload_id_trip_upload_id_fk` FOREIGN KEY (`banner_upload_id`) REFERENCES `trip_upload` (`id`) ON DELETE SET NULL;
INSERT INTO `trip_board` (`id`, `key`, `name`, `kind`, `description`, `sort_order`) VALUES ('fe7837bb-0f4e-4eb7-9c17-8b0c99ca9520', 'free', '자유게시판', 'free', '여행 이야기를 자유롭게 나누는 공간입니다.', 0);
INSERT INTO `trip_board` (`id`, `key`, `name`, `kind`, `description`, `sort_order`) VALUES ('927f0e2b-cc33-4e77-b5c2-a2e5b1420e0f', 'qna', '질문게시판', 'qna', '여행 준비 중 궁금한 점을 물어보세요.', 1);
INSERT INTO `trip_board` (`id`, `key`, `name`, `kind`, `description`, `sort_order`) VALUES ('3f624b16-c592-4a5e-a9f0-904cd610a53f', 'review', '여행 후기', 'review', '다녀온 여행의 후기를 남겨 주세요.', 2);
