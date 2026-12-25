CREATE TABLE `account` (
	`id` varchar(36) NOT NULL,
	`account_id` text NOT NULL,
	`provider_id` text NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`access_token` text,
	`refresh_token` text,
	`id_token` text,
	`access_token_expires_at` timestamp(3),
	`refresh_token_expires_at` timestamp(3),
	`scope` text,
	`password` text,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL,
	CONSTRAINT `account_id` PRIMARY KEY(`id`)
);
CREATE TABLE `ai_attachments` (
	`id` int AUTO_INCREMENT NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`message_id` bigint,
	`filename` varchar(255) NOT NULL,
	`mime_type` varchar(100) NOT NULL,
	`size_bytes` int NOT NULL,
	`r2_key` varchar(255) NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `ai_attachments_id` PRIMARY KEY(`id`),
	CONSTRAINT `ai_attachments_r2_key_unique` UNIQUE(`r2_key`)
);
CREATE TABLE `ai_messages` (
	`id` bigint AUTO_INCREMENT NOT NULL,
	`session_id` varchar(36) NOT NULL,
	`role` varchar(20) NOT NULL,
	`content` longtext NOT NULL,
	`model_id` varchar(100),
	`input_tokens` int,
	`output_tokens` int,
	`duration_ms` int,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `ai_messages_id` PRIMARY KEY(`id`)
);
CREATE TABLE `ai_models` (
	`id` int AUTO_INCREMENT NOT NULL,
	`provider_id` int NOT NULL,
	`model_id` varchar(100) NOT NULL,
	`display_name` varchar(255),
	`metadata` json,
	`fetched_at` timestamp(3) NOT NULL DEFAULT (now()),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `ai_models_id` PRIMARY KEY(`id`),
	CONSTRAINT `uq_ai_models_provider_model` UNIQUE(`provider_id`,`model_id`)
);
CREATE TABLE `ai_prompts` (
	`id` int AUTO_INCREMENT NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`name` varchar(100) NOT NULL,
	`description` varchar(255),
	`stage` varchar(20) NOT NULL DEFAULT 'system',
	`content` text NOT NULL,
	`feature_key` varchar(50),
	`sort_order` int NOT NULL DEFAULT 0,
	`is_active` boolean NOT NULL DEFAULT true,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `ai_prompts_id` PRIMARY KEY(`id`)
);
CREATE TABLE `ai_providers` (
	`id` int AUTO_INCREMENT NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`provider` varchar(20) NOT NULL,
	`auth_type` varchar(10) NOT NULL,
	`credentials` text NOT NULL,
	`status` varchar(20) NOT NULL DEFAULT 'active',
	`status_detail` varchar(255),
	`display_name` varchar(100),
	`last_used_at` timestamp(3),
	`last_refreshed_at` timestamp(3),
	`models_fetched_at` timestamp(3),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `ai_providers_id` PRIMARY KEY(`id`),
	CONSTRAINT `uq_ai_providers_user_provider` UNIQUE(`user_id`,`provider`)
);
CREATE TABLE `ai_sessions` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`provider_id` int,
	`provider` varchar(20) NOT NULL,
	`model_id` varchar(100) NOT NULL,
	`title` varchar(255),
	`feature_key` varchar(50),
	`prompt_ids` json,
	`last_message_at` timestamp(3),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `ai_sessions_id` PRIMARY KEY(`id`)
);
CREATE TABLE `api_request_log` (
	`id` int AUTO_INCREMENT NOT NULL,
	`method` varchar(10) NOT NULL,
	`path` varchar(500) NOT NULL,
	`status_code` int NOT NULL,
	`user_id` varchar(36),
	`ip` varchar(45),
	`user_agent` text,
	`duration_ms` int,
	`error_code` varchar(50),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `api_request_log_id` PRIMARY KEY(`id`)
);
CREATE TABLE `api_token` (
	`id` int AUTO_INCREMENT NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`token` varchar(64) NOT NULL,
	`name` varchar(100),
	`expires_at` timestamp(3),
	`last_used_at` timestamp(3),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `api_token_id` PRIMARY KEY(`id`),
	CONSTRAINT `api_token_token_unique` UNIQUE(`token`)
);
CREATE TABLE `calendar_event` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`uid` varchar(255) NOT NULL,
	`summary` varchar(500) NOT NULL,
	`description` text,
	`location` varchar(500),
	`dtstart` datetime NOT NULL,
	`dtend` datetime NOT NULL,
	`is_all_day` boolean NOT NULL DEFAULT false,
	`rrule` json,
	`exdate` json,
	`status` enum('TENTATIVE','CONFIRMED','CANCELLED') DEFAULT 'CONFIRMED',
	`transp` enum('TRANSPARENT','OPAQUE') DEFAULT 'OPAQUE',
	`priority` tinyint,
	`categories` json,
	`color` varchar(50),
	`group_id` varchar(36),
	`sequence` tinyint NOT NULL DEFAULT 0,
	`dtstamp` datetime NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `calendar_event_id` PRIMARY KEY(`id`),
	CONSTRAINT `calendar_event_uid_unique` UNIQUE(`uid`)
);
CREATE TABLE `calendar_group` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`name` varchar(255) NOT NULL,
	`color` varchar(50) NOT NULL,
	`sort_order` int NOT NULL DEFAULT 0,
	`is_visible` boolean NOT NULL DEFAULT true,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `calendar_group_id` PRIMARY KEY(`id`)
);
CREATE TABLE `calendar_subscription` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`token` varchar(64) NOT NULL,
	`ics_token` varchar(64) NOT NULL,
	`name` varchar(255),
	`is_active` boolean NOT NULL DEFAULT true,
	`ctag` varchar(64) NOT NULL DEFAULT '0',
	`last_accessed_at` datetime,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `calendar_subscription_id` PRIMARY KEY(`id`),
	CONSTRAINT `calendar_subscription_token_unique` UNIQUE(`token`),
	CONSTRAINT `calendar_subscription_ics_token_unique` UNIQUE(`ics_token`),
	CONSTRAINT `uq_calendar_subscription_user` UNIQUE(`user_id`)
);
CREATE TABLE `categories` (
	`categoryId` int AUTO_INCREMENT NOT NULL,
	`category` varchar(255) COLLATE utf8mb4_0900_as_ci NOT NULL,
	`isHide` boolean NOT NULL DEFAULT false,
	CONSTRAINT `categories_categoryId` PRIMARY KEY(`categoryId`),
	CONSTRAINT `uq_categories_category` UNIQUE(`category`)
);
CREATE TABLE `cloud_assets` (
	`id` int AUTO_INCREMENT NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`s3_key` varchar(500) NOT NULL,
	`original_name` varchar(255) NOT NULL,
	`mime_type` varchar(100) NOT NULL,
	`size_bytes` bigint NOT NULL,
	`file_hash` varchar(64) NOT NULL,
	`folder_id` varchar(36),
	`thumbnail_blob` mediumblob,
	`is_public` boolean NOT NULL DEFAULT false,
	`upload_status` varchar(20) NOT NULL DEFAULT 'ready',
	`upload_token` varchar(64),
	`local_path` varchar(1000),
	`gdrive_file_id` varchar(100),
	`storage_tiers` varchar(20) NOT NULL DEFAULT 'L1',
	`access_count` int NOT NULL DEFAULT 0,
	`last_viewed_at` timestamp(3),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `cloud_assets_id` PRIMARY KEY(`id`),
	CONSTRAINT `cloud_assets_s3_key_unique` UNIQUE(`s3_key`),
	CONSTRAINT `uq_cloud_assets_user_hash` UNIQUE(`user_id`,`file_hash`)
);
CREATE TABLE `comments` (
	`commentId` int AUTO_INCREMENT NOT NULL,
	`postId` int NOT NULL,
	`userId` varchar(36) NOT NULL,
	`comment` text NOT NULL,
	`updated_at` datetime NOT NULL,
	`created_at` datetime NOT NULL,
	`isHide` boolean NOT NULL DEFAULT false,
	`moderated_at` datetime,
	CONSTRAINT `comments_commentId` PRIMARY KEY(`commentId`)
);
CREATE TABLE `deleted_calendar_event` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`uid` varchar(255) NOT NULL,
	`deleted_at` timestamp(3) NOT NULL DEFAULT (now()),
	`sync_token` varchar(64) NOT NULL,
	CONSTRAINT `deleted_calendar_event_id` PRIMARY KEY(`id`)
);
CREATE TABLE `device_key` (
	`id` int AUTO_INCREMENT NOT NULL,
	`token` varchar(64) NOT NULL,
	`device_id` varchar(64),
	`label` varchar(100),
	`daily_limit` int NOT NULL DEFAULT 2000,
	`last_used_at` timestamp(3),
	`revoked_at` timestamp(3),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `device_key_id` PRIMARY KEY(`id`),
	CONSTRAINT `device_key_token_unique` UNIQUE(`token`)
);
CREATE TABLE `drive_folders` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`parent_id` varchar(36),
	`name` varchar(255) NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `drive_folders_id` PRIMARY KEY(`id`)
);
CREATE TABLE `follows` (
	`followerId` varchar(36) NOT NULL,
	`followingId` varchar(36) NOT NULL,
	`created_at` datetime NOT NULL,
	CONSTRAINT `follows_followerId_followingId_unique` UNIQUE(`followerId`,`followingId`)
);
CREATE TABLE `image_assets` (
	`id` varchar(36) NOT NULL,
	`r2_key` varchar(255) NOT NULL,
	`bucket` varchar(100) NOT NULL,
	`mime_type` varchar(100) NOT NULL,
	`size_bytes` int NOT NULL,
	`width` int,
	`height` int,
	`checksum` varchar(64),
	`uploaded_by` varchar(36),
	`created_at` datetime NOT NULL,
	`updated_at` datetime NOT NULL,
	CONSTRAINT `image_assets_id` PRIMARY KEY(`id`),
	CONSTRAINT `image_assets_r2_key_unique` UNIQUE(`r2_key`)
);
CREATE TABLE `images` (
	`imageId` int AUTO_INCREMENT NOT NULL,
	`userId` varchar(36) NOT NULL,
	`fileName` varchar(255) NOT NULL,
	`originalName` varchar(255) NOT NULL,
	`url` text NOT NULL,
	`mimeType` varchar(100) NOT NULL,
	`fileSize` int NOT NULL,
	`width` int NOT NULL,
	`height` int NOT NULL,
	`created_at` datetime NOT NULL,
	`updated_at` datetime NOT NULL,
	CONSTRAINT `images_imageId` PRIMARY KEY(`imageId`)
);
CREATE TABLE `log_events` (
	`id` bigint AUTO_INCREMENT NOT NULL,
	`service` varchar(64) NOT NULL,
	`error_code` varchar(64) NOT NULL,
	`error_description` text,
	`severity` smallint NOT NULL DEFAULT 20,
	`category` varchar(64),
	`device_id` varchar(64),
	`firmware_version` varchar(32),
	`source` varchar(32),
	`correlation_id` varchar(36),
	`session_id` varchar(36),
	`retry_count` smallint,
	`occurred_at` datetime(3),
	`resolved_at` datetime(3),
	`details` json,
	`ingest_ip` varchar(45),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `log_events_id` PRIMARY KEY(`id`)
);
CREATE TABLE `mail_accounts` (
	`id` int AUTO_INCREMENT NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`provider` varchar(20) NOT NULL,
	`email` varchar(255) NOT NULL,
	`display_name` varchar(100),
	`signature` text,
	`credentials` text,
	`imap_host` varchar(255),
	`imap_port` int,
	`imap_tls` boolean DEFAULT true,
	`smtp_host` varchar(255),
	`smtp_port` int,
	`smtp_tls` boolean DEFAULT true,
	`is_active` boolean NOT NULL DEFAULT true,
	`last_sync_at` timestamp(3),
	`last_sync_status` varchar(20) DEFAULT 'pending',
	`sync_cursor` text,
	`better_auth_account_id` varchar(36),
	`sort_order` int NOT NULL DEFAULT 0,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `mail_accounts_id` PRIMARY KEY(`id`),
	CONSTRAINT `uq_mail_accounts_user_email` UNIQUE(`user_id`,`email`)
);
CREATE TABLE `mail_attachments` (
	`id` int AUTO_INCREMENT NOT NULL,
	`message_id` int NOT NULL,
	`remote_attachment_id` varchar(512),
	`filename` varchar(255),
	`mime_type` varchar(100),
	`size_bytes` int,
	`content_id` varchar(255),
	`is_inline` boolean NOT NULL DEFAULT false,
	`r2_key` varchar(255),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `mail_attachments_id` PRIMARY KEY(`id`),
	CONSTRAINT `uq_mail_attachments_msg_remote` UNIQUE(`message_id`,`remote_attachment_id`)
);
CREATE TABLE `mail_folders` (
	`id` int AUTO_INCREMENT NOT NULL,
	`account_id` int NOT NULL,
	`remote_folder_id` varchar(255) NOT NULL,
	`name` varchar(255) NOT NULL,
	`type` varchar(20) NOT NULL DEFAULT 'custom',
	`parent_id` int,
	`message_count` int NOT NULL DEFAULT 0,
	`unread_count` int NOT NULL DEFAULT 0,
	`uid_validity` int,
	`sync_cursor` text,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `mail_folders_id` PRIMARY KEY(`id`),
	CONSTRAINT `uq_mail_folders_account_remote` UNIQUE(`account_id`,`remote_folder_id`)
);
CREATE TABLE `mail_messages` (
	`id` int AUTO_INCREMENT NOT NULL,
	`account_id` int NOT NULL,
	`folder_id` int NOT NULL,
	`remote_message_id` varchar(500) NOT NULL,
	`message_id_header` varchar(500),
	`thread_id` varchar(255),
	`in_reply_to` varchar(500),
	`references_header` text,
	`from_address` json,
	`to_addresses` json DEFAULT ('[]'),
	`cc_addresses` json DEFAULT ('[]'),
	`bcc_addresses` json DEFAULT ('[]'),
	`subject` text,
	`body_html` longtext,
	`body_text` longtext,
	`snippet` varchar(500),
	`is_read` boolean NOT NULL DEFAULT false,
	`is_starred` boolean NOT NULL DEFAULT false,
	`is_draft` boolean NOT NULL DEFAULT false,
	`has_attachments` boolean NOT NULL DEFAULT false,
	`sent_at` timestamp(3),
	`received_at` timestamp(3),
	`uid` int,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `mail_messages_id` PRIMARY KEY(`id`),
	CONSTRAINT `uq_mail_messages_account_remote` UNIQUE(`account_id`,`folder_id`,`remote_message_id`)
);
CREATE TABLE `mail_sync_logs` (
	`id` int AUTO_INCREMENT NOT NULL,
	`account_id` int NOT NULL,
	`sync_type` varchar(20) NOT NULL,
	`status` varchar(20) NOT NULL,
	`folder_id` int,
	`messages_added` int DEFAULT 0,
	`messages_updated` int DEFAULT 0,
	`messages_deleted` int DEFAULT 0,
	`duration_ms` int,
	`error_message` text,
	`started_at` timestamp(3),
	`completed_at` timestamp(3),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `mail_sync_logs_id` PRIMARY KEY(`id`)
);
CREATE TABLE `mail_sync_sessions` (
	`id` int AUTO_INCREMENT NOT NULL,
	`account_id` int NOT NULL,
	`folder_id` int,
	`sync_type` varchar(20) NOT NULL,
	`status` varchar(20) NOT NULL,
	`total_estimate` int,
	`synced_count` int DEFAULT 0,
	`cursor` text,
	`started_at` timestamp(3),
	`last_batch_at` timestamp(3),
	`completed_at` timestamp(3),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `mail_sync_sessions_id` PRIMARY KEY(`id`)
);
CREATE TABLE `mail_uploads` (
	`id` int AUTO_INCREMENT NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`filename` varchar(255) NOT NULL,
	`mime_type` varchar(100) NOT NULL,
	`size_bytes` int NOT NULL,
	`r2_key` varchar(255) NOT NULL,
	`is_inline` boolean NOT NULL DEFAULT false,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `mail_uploads_id` PRIMARY KEY(`id`),
	CONSTRAINT `mail_uploads_r2_key_unique` UNIQUE(`r2_key`)
);
CREATE TABLE `message_bookmarks` (
	`messageId` varchar(36) NOT NULL,
	`userId` varchar(36) NOT NULL,
	`created_at` datetime NOT NULL,
	CONSTRAINT `message_bookmarks_messageId_userId_unique` UNIQUE(`messageId`,`userId`)
);
CREATE TABLE `message_images` (
	`messageId` varchar(36) NOT NULL,
	`imageId` varchar(36) NOT NULL,
	`order` int,
	`created_at` datetime NOT NULL,
	CONSTRAINT `message_images_messageId_imageId_unique` UNIQUE(`messageId`,`imageId`)
);
CREATE TABLE `message_likes` (
	`messageId` varchar(36) NOT NULL,
	`userId` varchar(36) NOT NULL,
	`created_at` datetime NOT NULL,
	CONSTRAINT `message_likes_messageId_userId_unique` UNIQUE(`messageId`,`userId`)
);
CREATE TABLE `messages` (
	`id` varchar(36) NOT NULL,
	`userId` varchar(36) NOT NULL,
	`body` text NOT NULL,
	`replyToId` varchar(36),
	`retweetOfId` varchar(36),
	`created_at` datetime NOT NULL,
	`updated_at` datetime NOT NULL,
	`deleted_at` datetime,
	CONSTRAINT `messages_id` PRIMARY KEY(`id`)
);
CREATE TABLE `metrics_token` (
	`id` int AUTO_INCREMENT NOT NULL,
	`token` varchar(64) NOT NULL,
	`alias` varchar(100) NOT NULL,
	`scope` varchar(16) NOT NULL DEFAULT 'client',
	`daily_limit` int NOT NULL DEFAULT 20000,
	`expires_at` datetime(3),
	`last_used_at` timestamp(3),
	`revoked_at` timestamp(3),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `metrics_token_id` PRIMARY KEY(`id`),
	CONSTRAINT `metrics_token_token_unique` UNIQUE(`token`)
);
CREATE TABLE `post_drafts` (
	`post_id` int NOT NULL,
	`title` varchar(255) NOT NULL,
	`description` longtext NOT NULL,
	`category_id` int,
	`tag_ids` json,
	`is_notice` boolean NOT NULL,
	`is_hide` boolean NOT NULL,
	`is_comment` boolean NOT NULL,
	`revision` int NOT NULL DEFAULT 1,
	`base_revision` int NOT NULL,
	`saved_at` datetime NOT NULL,
	`created_at` datetime NOT NULL,
	CONSTRAINT `post_drafts_post_id` PRIMARY KEY(`post_id`)
);
CREATE TABLE `post_tags` (
	`postId` int NOT NULL,
	`tagId` int NOT NULL,
	CONSTRAINT `post_tags_postId_tagId_unique` UNIQUE(`postId`,`tagId`)
);
CREATE TABLE `posts` (
	`postId` int AUTO_INCREMENT NOT NULL,
	`categoryId` int,
	`title` varchar(255) NOT NULL,
	`description` longtext NOT NULL,
	`updated_at` datetime NOT NULL,
	`created_at` datetime NOT NULL,
	`published_at` datetime,
	`revision` int NOT NULL DEFAULT 0,
	`views` int NOT NULL DEFAULT 0,
	`isPublished` boolean NOT NULL DEFAULT false,
	`isHide` boolean NOT NULL DEFAULT false,
	`isNotice` boolean NOT NULL DEFAULT false,
	`isComment` boolean NOT NULL DEFAULT true,
	`create_key` varchar(36),
	CONSTRAINT `posts_postId` PRIMARY KEY(`postId`),
	CONSTRAINT `uq_posts_create_key` UNIQUE(`create_key`)
);
CREATE TABLE `resumes` (
	`id` int AUTO_INCREMENT NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`type` varchar(10) NOT NULL,
	`title` varchar(255) NOT NULL,
	`data` json NOT NULL,
	`is_public` boolean NOT NULL DEFAULT false,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `resumes_id` PRIMARY KEY(`id`)
);
CREATE TABLE `session` (
	`id` varchar(36) NOT NULL,
	`expires_at` timestamp(3) NOT NULL,
	`token` varchar(255) NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL,
	`ip_address` text,
	`user_agent` text,
	`user_id` varchar(36) NOT NULL,
	`impersonated_by` text,
	CONSTRAINT `session_id` PRIMARY KEY(`id`),
	CONSTRAINT `session_token_unique` UNIQUE(`token`)
);
CREATE TABLE `site_profile` (
	`id` int NOT NULL,
	`name` varchar(100) NOT NULL,
	`handle` varchar(50) NOT NULL,
	`role_label` varchar(100) NOT NULL,
	`tagline` varchar(200) NOT NULL,
	`log_bio` varchar(200) NOT NULL,
	`started_on` date,
	`location` varchar(100) NOT NULL,
	`created_at` datetime NOT NULL,
	`updated_at` datetime NOT NULL,
	CONSTRAINT `site_profile_id` PRIMARY KEY(`id`)
);
CREATE TABLE `site_tools` (
	`id` int AUTO_INCREMENT NOT NULL,
	`slug` varchar(50) NOT NULL,
	`section` varchar(20) NOT NULL DEFAULT 'tools',
	`label` varchar(100) NOT NULL,
	`href` varchar(500) NOT NULL,
	`icon` varchar(50) NOT NULL,
	`sort_order` int NOT NULL DEFAULT 0,
	`is_hide` boolean NOT NULL DEFAULT false,
	`created_at` datetime NOT NULL,
	`updated_at` datetime NOT NULL,
	CONSTRAINT `site_tools_id` PRIMARY KEY(`id`),
	CONSTRAINT `uq_site_tools_slug` UNIQUE(`slug`)
);
CREATE TABLE `spotify_accounts` (
	`id` int AUTO_INCREMENT NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`spotify_user_id` varchar(255) NOT NULL,
	`display_name` varchar(100),
	`email` varchar(255),
	`better_auth_account_id` varchar(36),
	`is_active` boolean NOT NULL DEFAULT true,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `spotify_accounts_id` PRIMARY KEY(`id`),
	CONSTRAINT `uq_spotify_accounts_user_spotify` UNIQUE(`user_id`,`spotify_user_id`)
);
CREATE TABLE `spotify_api_keys` (
	`id` int AUTO_INCREMENT NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`spotify_account_id` int NOT NULL,
	`token` varchar(64) NOT NULL,
	`name` varchar(100),
	`expires_at` timestamp(3),
	`last_used_at` timestamp(3),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `spotify_api_keys_id` PRIMARY KEY(`id`),
	CONSTRAINT `spotify_api_keys_token_unique` UNIQUE(`token`)
);
CREATE TABLE `spotify_widget_tokens` (
	`id` int AUTO_INCREMENT NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`spotify_account_id` int NOT NULL,
	`token` varchar(64) NOT NULL,
	`name` varchar(100),
	`is_active` boolean NOT NULL DEFAULT true,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `spotify_widget_tokens_id` PRIMARY KEY(`id`),
	CONSTRAINT `spotify_widget_tokens_token_unique` UNIQUE(`token`)
);
CREATE TABLE `storage_lifecycle_logs` (
	`id` int AUTO_INCREMENT NOT NULL,
	`asset_id` int NOT NULL,
	`action` varchar(20) NOT NULL,
	`from_tier` varchar(5) NOT NULL,
	`to_tier` varchar(5) NOT NULL,
	`reason` varchar(255) NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `storage_lifecycle_logs_id` PRIMARY KEY(`id`)
);
CREATE TABLE `tags` (
	`tagId` int AUTO_INCREMENT NOT NULL,
	`tag` varchar(255) COLLATE utf8mb4_0900_as_ci NOT NULL,
	CONSTRAINT `tags_tagId` PRIMARY KEY(`tagId`),
	CONSTRAINT `uq_tags_tag` UNIQUE(`tag`)
);
CREATE TABLE `trender_article_bookmarks` (
	`user_id` varchar(36) NOT NULL,
	`article_id` bigint NOT NULL,
	CONSTRAINT `trender_article_bookmarks_user_id_article_id_unique` UNIQUE(`user_id`,`article_id`)
);
CREATE TABLE `trender_article_keywords` (
	`id` bigint AUTO_INCREMENT NOT NULL,
	`article_id` bigint NOT NULL,
	`keyword` varchar(191) NOT NULL,
	CONSTRAINT `trender_article_keywords_id` PRIMARY KEY(`id`)
);
CREATE TABLE `trender_article_views` (
	`user_id` varchar(36) NOT NULL,
	`article_id` bigint NOT NULL,
	CONSTRAINT `trender_article_views_user_id_article_id_unique` UNIQUE(`user_id`,`article_id`)
);
CREATE TABLE `trender_articles` (
	`id` bigint AUTO_INCREMENT NOT NULL,
	`source_id` bigint NOT NULL,
	`url` varchar(768) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
	`lang` varchar(10) NOT NULL,
	`title_original` varchar(512) NOT NULL,
	`title_translated_ko` varchar(512),
	`content_original` longtext,
	`published_at` datetime(3),
	`fetched_at` timestamp(3) NOT NULL DEFAULT (now()),
	`sort_at` datetime(3) NOT NULL,
	CONSTRAINT `trender_articles_id` PRIMARY KEY(`id`),
	CONSTRAINT `trender_articles_url_unique` UNIQUE(`url`)
);
CREATE TABLE `trender_legacy_marks` (
	`legacy_user_id` varchar(36) NOT NULL,
	`kind` varchar(20) NOT NULL,
	`target_id` bigint NOT NULL,
	`is_added` boolean NOT NULL DEFAULT false,
	CONSTRAINT `trender_legacy_marks_legacy_user_id_kind_target_id_unique` UNIQUE(`legacy_user_id`,`kind`,`target_id`)
);
CREATE TABLE `trender_legacy_users` (
	`id` varchar(36) NOT NULL,
	`name` varchar(64) NOT NULL,
	`user_id` varchar(36),
	CONSTRAINT `trender_legacy_users_id` PRIMARY KEY(`id`)
);
CREATE TABLE `trender_report_bookmarks` (
	`user_id` varchar(36) NOT NULL,
	`report_id` bigint NOT NULL,
	CONSTRAINT `trender_report_bookmarks_user_id_report_id_unique` UNIQUE(`user_id`,`report_id`)
);
CREATE TABLE `trender_report_items` (
	`report_id` bigint NOT NULL,
	`citation_number` int NOT NULL,
	`article_id` bigint NOT NULL,
	CONSTRAINT `uq_trender_report_items_report_number` UNIQUE(`report_id`,`citation_number`)
);
CREATE TABLE `trender_reports` (
	`id` bigint AUTO_INCREMENT NOT NULL,
	`kind` varchar(20) NOT NULL,
	`lang` varchar(10) NOT NULL,
	`vendor` varchar(20),
	`period_start` date NOT NULL,
	`period_end` date NOT NULL,
	`title` varchar(512) NOT NULL,
	`markdown` longtext NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `trender_reports_id` PRIMARY KEY(`id`)
);
CREATE TABLE `trender_sources` (
	`id` bigint AUTO_INCREMENT NOT NULL,
	`provider_key` varchar(64),
	`value` varchar(512) NOT NULL,
	`vendor` varchar(20),
	`last_received_at` timestamp(3),
	CONSTRAINT `trender_sources_id` PRIMARY KEY(`id`),
	CONSTRAINT `trender_sources_provider_key_unique` UNIQUE(`provider_key`)
);
CREATE TABLE `user` (
	`id` varchar(36) NOT NULL,
	`name` text NOT NULL,
	`email` varchar(255) NOT NULL,
	`email_verified` boolean NOT NULL DEFAULT false,
	`image` text,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	`role` text,
	`banned` boolean DEFAULT false,
	`ban_reason` text,
	`ban_expires` timestamp(3),
	`timezone` varchar(64) NOT NULL DEFAULT 'Asia/Seoul',
	`storage_quota_bytes` bigint NOT NULL DEFAULT 10485760,
	CONSTRAINT `user_id` PRIMARY KEY(`id`),
	CONSTRAINT `user_email_unique` UNIQUE(`email`)
);
CREATE TABLE `verification` (
	`id` varchar(36) NOT NULL,
	`identifier` text NOT NULL,
	`value` text NOT NULL,
	`expires_at` timestamp(3) NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `verification_id` PRIMARY KEY(`id`)
);
CREATE TABLE `weather_api_key` (
	`id` int AUTO_INCREMENT NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`token` varchar(64) NOT NULL,
	`name` varchar(100),
	`daily_limit` int NOT NULL DEFAULT 100,
	`expires_at` timestamp(3),
	`last_used_at` timestamp(3),
	`created_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `weather_api_key_id` PRIMARY KEY(`id`),
	CONSTRAINT `weather_api_key_token_unique` UNIQUE(`token`)
);
CREATE TABLE `weather_api_log` (
	`id` int AUTO_INCREMENT NOT NULL,
	`key_id` int,
	`user_id` varchar(36),
	`endpoint` varchar(50) NOT NULL,
	`nx` int,
	`ny` int,
	`status_code` int NOT NULL,
	`ip` varchar(45),
	`user_agent` text,
	`duration_ms` int,
	`error_code` varchar(50),
	`created_at` timestamp NOT NULL DEFAULT (now()),
	CONSTRAINT `weather_api_log_id` PRIMARY KEY(`id`)
);
CREATE TABLE `weather_current` (
	`id` int AUTO_INCREMENT NOT NULL,
	`nx` int NOT NULL,
	`ny` int NOT NULL,
	`base_date` varchar(8) NOT NULL,
	`base_time` varchar(4) NOT NULL,
	`category` varchar(10) NOT NULL,
	`obsr_value` varchar(20) NOT NULL,
	`created_at` timestamp NOT NULL DEFAULT (now()),
	CONSTRAINT `weather_current_id` PRIMARY KEY(`id`)
);
CREATE TABLE `weather_short` (
	`id` int AUTO_INCREMENT NOT NULL,
	`nx` int NOT NULL,
	`ny` int NOT NULL,
	`base_date` varchar(8) NOT NULL,
	`base_time` varchar(4) NOT NULL,
	`fcst_date` varchar(8) NOT NULL,
	`fcst_time` varchar(4) NOT NULL,
	`category` varchar(10) NOT NULL,
	`fcst_value` varchar(20) NOT NULL,
	`created_at` timestamp NOT NULL DEFAULT (now()),
	CONSTRAINT `weather_short_id` PRIMARY KEY(`id`)
);
CREATE TABLE `weather_ultra` (
	`id` int AUTO_INCREMENT NOT NULL,
	`nx` int NOT NULL,
	`ny` int NOT NULL,
	`base_date` varchar(8) NOT NULL,
	`base_time` varchar(4) NOT NULL,
	`fcst_date` varchar(8) NOT NULL,
	`fcst_time` varchar(4) NOT NULL,
	`category` varchar(10) NOT NULL,
	`fcst_value` varchar(20) NOT NULL,
	`created_at` timestamp NOT NULL DEFAULT (now()),
	CONSTRAINT `weather_ultra_id` PRIMARY KEY(`id`)
);
ALTER TABLE `account` ADD CONSTRAINT `account_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `ai_attachments` ADD CONSTRAINT `ai_attachments_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `ai_messages` ADD CONSTRAINT `ai_messages_session_id_ai_sessions_id_fk` FOREIGN KEY (`session_id`) REFERENCES `ai_sessions`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `ai_models` ADD CONSTRAINT `ai_models_provider_id_ai_providers_id_fk` FOREIGN KEY (`provider_id`) REFERENCES `ai_providers`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `ai_prompts` ADD CONSTRAINT `ai_prompts_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `ai_providers` ADD CONSTRAINT `ai_providers_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `ai_sessions` ADD CONSTRAINT `ai_sessions_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `ai_sessions` ADD CONSTRAINT `ai_sessions_provider_id_ai_providers_id_fk` FOREIGN KEY (`provider_id`) REFERENCES `ai_providers`(`id`) ON DELETE set null ON UPDATE no action;ALTER TABLE `api_token` ADD CONSTRAINT `api_token_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `calendar_event` ADD CONSTRAINT `calendar_event_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `calendar_event` ADD CONSTRAINT `calendar_event_group_id_calendar_group_id_fk` FOREIGN KEY (`group_id`) REFERENCES `calendar_group`(`id`) ON DELETE set null ON UPDATE no action;ALTER TABLE `calendar_group` ADD CONSTRAINT `calendar_group_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `calendar_subscription` ADD CONSTRAINT `calendar_subscription_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `cloud_assets` ADD CONSTRAINT `cloud_assets_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `comments` ADD CONSTRAINT `comments_postId_posts_postId_fk` FOREIGN KEY (`postId`) REFERENCES `posts`(`postId`) ON DELETE no action ON UPDATE no action;ALTER TABLE `comments` ADD CONSTRAINT `comments_userId_user_id_fk` FOREIGN KEY (`userId`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `deleted_calendar_event` ADD CONSTRAINT `deleted_calendar_event_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `drive_folders` ADD CONSTRAINT `drive_folders_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `follows` ADD CONSTRAINT `follows_followerId_user_id_fk` FOREIGN KEY (`followerId`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `follows` ADD CONSTRAINT `follows_followingId_user_id_fk` FOREIGN KEY (`followingId`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `image_assets` ADD CONSTRAINT `image_assets_uploaded_by_user_id_fk` FOREIGN KEY (`uploaded_by`) REFERENCES `user`(`id`) ON DELETE set null ON UPDATE no action;ALTER TABLE `images` ADD CONSTRAINT `images_userId_user_id_fk` FOREIGN KEY (`userId`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `mail_accounts` ADD CONSTRAINT `mail_accounts_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `mail_attachments` ADD CONSTRAINT `mail_attachments_message_id_mail_messages_id_fk` FOREIGN KEY (`message_id`) REFERENCES `mail_messages`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `mail_folders` ADD CONSTRAINT `mail_folders_account_id_mail_accounts_id_fk` FOREIGN KEY (`account_id`) REFERENCES `mail_accounts`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `mail_messages` ADD CONSTRAINT `mail_messages_account_id_mail_accounts_id_fk` FOREIGN KEY (`account_id`) REFERENCES `mail_accounts`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `mail_messages` ADD CONSTRAINT `mail_messages_folder_id_mail_folders_id_fk` FOREIGN KEY (`folder_id`) REFERENCES `mail_folders`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `mail_sync_logs` ADD CONSTRAINT `mail_sync_logs_account_id_mail_accounts_id_fk` FOREIGN KEY (`account_id`) REFERENCES `mail_accounts`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `mail_sync_sessions` ADD CONSTRAINT `mail_sync_sessions_account_id_mail_accounts_id_fk` FOREIGN KEY (`account_id`) REFERENCES `mail_accounts`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `mail_uploads` ADD CONSTRAINT `mail_uploads_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `message_bookmarks` ADD CONSTRAINT `message_bookmarks_messageId_messages_id_fk` FOREIGN KEY (`messageId`) REFERENCES `messages`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `message_bookmarks` ADD CONSTRAINT `message_bookmarks_userId_user_id_fk` FOREIGN KEY (`userId`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `message_images` ADD CONSTRAINT `message_images_messageId_messages_id_fk` FOREIGN KEY (`messageId`) REFERENCES `messages`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `message_images` ADD CONSTRAINT `message_images_imageId_image_assets_id_fk` FOREIGN KEY (`imageId`) REFERENCES `image_assets`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `message_likes` ADD CONSTRAINT `message_likes_messageId_messages_id_fk` FOREIGN KEY (`messageId`) REFERENCES `messages`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `message_likes` ADD CONSTRAINT `message_likes_userId_user_id_fk` FOREIGN KEY (`userId`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `messages` ADD CONSTRAINT `messages_userId_user_id_fk` FOREIGN KEY (`userId`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `post_drafts` ADD CONSTRAINT `post_drafts_post_id_posts_postId_fk` FOREIGN KEY (`post_id`) REFERENCES `posts`(`postId`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `post_drafts` ADD CONSTRAINT `post_drafts_category_id_categories_categoryId_fk` FOREIGN KEY (`category_id`) REFERENCES `categories`(`categoryId`) ON DELETE set null ON UPDATE no action;ALTER TABLE `post_tags` ADD CONSTRAINT `post_tags_postId_posts_postId_fk` FOREIGN KEY (`postId`) REFERENCES `posts`(`postId`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `post_tags` ADD CONSTRAINT `post_tags_tagId_tags_tagId_fk` FOREIGN KEY (`tagId`) REFERENCES `tags`(`tagId`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `posts` ADD CONSTRAINT `posts_categoryId_categories_categoryId_fk` FOREIGN KEY (`categoryId`) REFERENCES `categories`(`categoryId`) ON DELETE no action ON UPDATE no action;ALTER TABLE `resumes` ADD CONSTRAINT `resumes_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `session` ADD CONSTRAINT `session_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `spotify_accounts` ADD CONSTRAINT `spotify_accounts_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `spotify_api_keys` ADD CONSTRAINT `spotify_api_keys_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `spotify_api_keys` ADD CONSTRAINT `spotify_api_keys_spotify_account_id_spotify_accounts_id_fk` FOREIGN KEY (`spotify_account_id`) REFERENCES `spotify_accounts`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `spotify_widget_tokens` ADD CONSTRAINT `spotify_widget_tokens_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `spotify_widget_tokens` ADD CONSTRAINT `spotify_widget_tokens_spotify_account_id_spotify_accounts_id_fk` FOREIGN KEY (`spotify_account_id`) REFERENCES `spotify_accounts`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `storage_lifecycle_logs` ADD CONSTRAINT `storage_lifecycle_logs_asset_id_cloud_assets_id_fk` FOREIGN KEY (`asset_id`) REFERENCES `cloud_assets`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `weather_api_key` ADD CONSTRAINT `weather_api_key_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;ALTER TABLE `weather_api_log` ADD CONSTRAINT `weather_api_log_key_id_weather_api_key_id_fk` FOREIGN KEY (`key_id`) REFERENCES `weather_api_key`(`id`) ON DELETE set null ON UPDATE no action;ALTER TABLE `weather_api_log` ADD CONSTRAINT `weather_api_log_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE set null ON UPDATE no action;CREATE INDEX `idx_ai_attachments_user` ON `ai_attachments` (`user_id`);CREATE INDEX `idx_ai_attachments_message` ON `ai_attachments` (`message_id`);CREATE INDEX `idx_ai_messages_session_created` ON `ai_messages` (`session_id`,`created_at`);CREATE INDEX `idx_ai_models_provider` ON `ai_models` (`provider_id`);CREATE INDEX `idx_ai_prompts_user` ON `ai_prompts` (`user_id`);CREATE INDEX `idx_ai_prompts_user_feature` ON `ai_prompts` (`user_id`,`feature_key`);CREATE INDEX `idx_ai_providers_user` ON `ai_providers` (`user_id`);CREATE INDEX `idx_ai_sessions_user` ON `ai_sessions` (`user_id`);CREATE INDEX `idx_ai_sessions_user_last` ON `ai_sessions` (`user_id`,`last_message_at`);CREATE INDEX `idx_request_log_user` ON `api_request_log` (`user_id`);CREATE INDEX `idx_request_log_created` ON `api_request_log` (`created_at`);CREATE INDEX `idx_api_token_user` ON `api_token` (`user_id`);CREATE INDEX `idx_calendar_event_user` ON `calendar_event` (`user_id`);CREATE INDEX `idx_calendar_event_user_dtstart` ON `calendar_event` (`user_id`,`dtstart`);CREATE INDEX `idx_calendar_event_group` ON `calendar_event` (`group_id`);CREATE INDEX `idx_calendar_group_user` ON `calendar_group` (`user_id`);CREATE INDEX `idx_subscription_user` ON `calendar_subscription` (`user_id`);CREATE INDEX `idx_cloud_assets_user` ON `cloud_assets` (`user_id`);CREATE INDEX `idx_cloud_assets_user_created` ON `cloud_assets` (`user_id`,`created_at`);CREATE INDEX `idx_cloud_assets_folder` ON `cloud_assets` (`folder_id`);CREATE INDEX `idx_cloud_assets_storage_tiers` ON `cloud_assets` (`storage_tiers`);CREATE INDEX `idx_cloud_assets_access_count` ON `cloud_assets` (`access_count`);CREATE INDEX `idx_comments_post_created` ON `comments` (`postId`,`created_at`);CREATE INDEX `idx_deleted_event_user_sync` ON `deleted_calendar_event` (`user_id`,`sync_token`);CREATE INDEX `idx_device_key_device` ON `device_key` (`device_id`);CREATE INDEX `idx_drive_folders_user` ON `drive_folders` (`user_id`);CREATE INDEX `idx_drive_folders_user_parent` ON `drive_folders` (`user_id`,`parent_id`);CREATE INDEX `idx_image_assets_created` ON `image_assets` (`created_at`);CREATE INDEX `idx_log_events_service_created` ON `log_events` (`service`,`created_at`);CREATE INDEX `idx_log_events_device_created` ON `log_events` (`device_id`,`created_at`);CREATE INDEX `idx_log_events_code_resolved` ON `log_events` (`error_code`,`resolved_at`);CREATE INDEX `idx_log_events_severity_created` ON `log_events` (`severity`,`created_at`);CREATE INDEX `idx_log_events_created` ON `log_events` (`created_at`);CREATE INDEX `idx_mail_accounts_user` ON `mail_accounts` (`user_id`);CREATE INDEX `idx_mail_attachments_message` ON `mail_attachments` (`message_id`);CREATE INDEX `idx_mail_folders_account` ON `mail_folders` (`account_id`);CREATE INDEX `idx_mail_messages_account_remote` ON `mail_messages` (`account_id`,`remote_message_id`);CREATE INDEX `idx_mail_messages_folder` ON `mail_messages` (`folder_id`);CREATE INDEX `idx_mail_messages_sent_at` ON `mail_messages` (`sent_at`);CREATE INDEX `idx_mail_messages_thread` ON `mail_messages` (`thread_id`);CREATE INDEX `idx_mail_messages_account_read` ON `mail_messages` (`account_id`,`is_read`);CREATE INDEX `idx_mail_messages_account_starred_received` ON `mail_messages` (`account_id`,`is_starred`,`received_at`);CREATE INDEX `idx_mail_messages_account_folder_received` ON `mail_messages` (`account_id`,`folder_id`,`received_at`);CREATE INDEX `idx_mail_messages_account_received` ON `mail_messages` (`account_id`,`received_at`);CREATE INDEX `idx_mail_sync_logs_account` ON `mail_sync_logs` (`account_id`);CREATE INDEX `idx_mail_sync_logs_account_created` ON `mail_sync_logs` (`account_id`,`created_at`);CREATE INDEX `idx_mail_sync_sessions_account_status` ON `mail_sync_sessions` (`account_id`,`status`);CREATE INDEX `idx_mail_uploads_user` ON `mail_uploads` (`user_id`);CREATE INDEX `idx_messages_user_deleted_created` ON `messages` (`userId`,`deleted_at`,`created_at`);CREATE INDEX `idx_metrics_token_scope` ON `metrics_token` (`scope`);CREATE INDEX `idx_posts_published_hide_created` ON `posts` (`isPublished`,`isHide`,`created_at`);CREATE INDEX `idx_posts_public_published` ON `posts` (`isPublished`,`isHide`,`published_at`);CREATE INDEX `idx_resumes_user` ON `resumes` (`user_id`);CREATE INDEX `idx_resumes_type_updated` ON `resumes` (`type`,`updated_at`);CREATE INDEX `idx_site_tools_hide_sort` ON `site_tools` (`is_hide`,`sort_order`);CREATE INDEX `idx_spotify_accounts_user` ON `spotify_accounts` (`user_id`);CREATE INDEX `idx_spotify_api_keys_user` ON `spotify_api_keys` (`user_id`);CREATE INDEX `idx_spotify_api_keys_account` ON `spotify_api_keys` (`spotify_account_id`);CREATE INDEX `idx_spotify_widget_tokens_user` ON `spotify_widget_tokens` (`user_id`);CREATE INDEX `idx_spotify_widget_tokens_account` ON `spotify_widget_tokens` (`spotify_account_id`);CREATE INDEX `idx_storage_lifecycle_logs_asset` ON `storage_lifecycle_logs` (`asset_id`);CREATE INDEX `idx_weather_api_key_user` ON `weather_api_key` (`user_id`);CREATE INDEX `idx_weather_api_log_user` ON `weather_api_log` (`user_id`);CREATE INDEX `idx_weather_api_log_key_created` ON `weather_api_log` (`key_id`,`created_at`);CREATE INDEX `idx_weather_api_log_created` ON `weather_api_log` (`created_at`);CREATE INDEX `idx_weather_current_grid` ON `weather_current` (`nx`,`ny`,`base_date`,`base_time`);CREATE INDEX `idx_weather_short_grid` ON `weather_short` (`nx`,`ny`,`base_date`,`base_time`);CREATE INDEX `idx_weather_ultra_grid` ON `weather_ultra` (`nx`,`ny`,`base_date`,`base_time`);
ALTER TABLE `trender_article_bookmarks` ADD CONSTRAINT `trender_article_bookmarks_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `trender_article_bookmarks` ADD CONSTRAINT `trender_article_bookmarks_article_id_trender_articles_id_fk` FOREIGN KEY (`article_id`) REFERENCES `trender_articles`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `trender_article_keywords` ADD CONSTRAINT `trender_article_keywords_article_id_trender_articles_id_fk` FOREIGN KEY (`article_id`) REFERENCES `trender_articles`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `trender_article_views` ADD CONSTRAINT `trender_article_views_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `trender_article_views` ADD CONSTRAINT `trender_article_views_article_id_trender_articles_id_fk` FOREIGN KEY (`article_id`) REFERENCES `trender_articles`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `trender_articles` ADD CONSTRAINT `trender_articles_source_id_trender_sources_id_fk` FOREIGN KEY (`source_id`) REFERENCES `trender_sources`(`id`) ON DELETE no action ON UPDATE no action;
ALTER TABLE `trender_legacy_marks` ADD CONSTRAINT `trender_legacy_marks_legacy_user_id_trender_legacy_users_id_fk` FOREIGN KEY (`legacy_user_id`) REFERENCES `trender_legacy_users`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `trender_legacy_users` ADD CONSTRAINT `trender_legacy_users_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE set null ON UPDATE no action;
ALTER TABLE `trender_report_bookmarks` ADD CONSTRAINT `trender_report_bookmarks_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `trender_report_bookmarks` ADD CONSTRAINT `trender_report_bookmarks_report_id_trender_reports_id_fk` FOREIGN KEY (`report_id`) REFERENCES `trender_reports`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `trender_report_items` ADD CONSTRAINT `trender_report_items_report_id_trender_reports_id_fk` FOREIGN KEY (`report_id`) REFERENCES `trender_reports`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `trender_report_items` ADD CONSTRAINT `trender_report_items_article_id_trender_articles_id_fk` FOREIGN KEY (`article_id`) REFERENCES `trender_articles`(`id`) ON DELETE no action ON UPDATE no action;
CREATE INDEX `idx_trender_article_bookmarks_article` ON `trender_article_bookmarks` (`article_id`);
CREATE INDEX `idx_trender_article_keywords_article` ON `trender_article_keywords` (`article_id`);
CREATE INDEX `idx_trender_article_views_article` ON `trender_article_views` (`article_id`);
CREATE INDEX `idx_trender_articles_lang_sort` ON `trender_articles` (`lang`,`sort_at`);
CREATE INDEX `idx_trender_articles_source_sort` ON `trender_articles` (`source_id`,`sort_at`);
CREATE INDEX `idx_trender_articles_source_lang_sort` ON `trender_articles` (`source_id`,`lang`,`sort_at`);
CREATE INDEX `idx_trender_articles_fetched_source` ON `trender_articles` (`fetched_at`,`source_id`);
CREATE INDEX `idx_trender_legacy_users_user` ON `trender_legacy_users` (`user_id`);
CREATE INDEX `idx_trender_report_bookmarks_report` ON `trender_report_bookmarks` (`report_id`);
CREATE INDEX `idx_trender_report_items_article` ON `trender_report_items` (`article_id`);
CREATE INDEX `idx_trender_reports_vendor_lang_created` ON `trender_reports` (`vendor`,`lang`,`created_at`);
CREATE INDEX `idx_trender_reports_kind_created` ON `trender_reports` (`kind`,`created_at`);
ALTER TABLE `mail_messages` ADD FULLTEXT INDEX `ft_mail_messages_subject_body` (`subject`, `body_text`) WITH PARSER ngram;
