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
