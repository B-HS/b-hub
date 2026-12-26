CREATE TABLE `iidx_account` (
    `id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `user_id` varchar(36),
    `email` varchar(255) COLLATE utf8mb4_0900_bin,
    `password` text,
    `name` varchar(255) NOT NULL,
    `linked_at` datetime(3),
    `created_at` datetime(3) NOT NULL,
    `updated_at` datetime(3) NOT NULL,
    CONSTRAINT `iidx_account_id` PRIMARY KEY(`id`),
    CONSTRAINT `uq_iidx_account_user` UNIQUE(`user_id`),
    CONSTRAINT `uq_iidx_account_email` UNIQUE(`email`)
);
CREATE TABLE `iidx_profile` (
    `account_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `handle` varchar(20) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `bio` varchar(300) NOT NULL DEFAULT '',
    `avatar_key` varchar(64) CHARACTER SET ascii COLLATE ascii_bin,
    `is_public` boolean NOT NULL DEFAULT false,
    `created_at` datetime(3) NOT NULL,
    `updated_at` datetime(3) NOT NULL,
    CONSTRAINT `iidx_profile_account_id` PRIMARY KEY(`account_id`),
    CONSTRAINT `uq_iidx_profile_handle` UNIQUE(`handle`)
);
CREATE TABLE `iidx_follow` (
    `follower_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `followee_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `created_at` datetime(3) NOT NULL,
    CONSTRAINT `iidx_follow_pk` PRIMARY KEY(`follower_id`,`followee_id`)
);
CREATE TABLE `iidx_block` (
    `blocker_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `blocked_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `created_at` datetime(3) NOT NULL,
    CONSTRAINT `iidx_block_pk` PRIMARY KEY(`blocker_id`,`blocked_id`)
);
CREATE TABLE `iidx_post` (
    `id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `author_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `kind` varchar(10) NOT NULL,
    `title` varchar(100) NOT NULL,
    `content` longtext NOT NULL,
    `comment_count` int NOT NULL DEFAULT 0,
    `created_at` datetime(3) NOT NULL,
    `updated_at` datetime(3) NOT NULL,
    CONSTRAINT `iidx_post_id` PRIMARY KEY(`id`)
);
CREATE TABLE `iidx_comment` (
    `id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `post_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `author_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `content` varchar(1000) NOT NULL,
    `created_at` datetime(3) NOT NULL,
    CONSTRAINT `iidx_comment_id` PRIMARY KEY(`id`)
);
CREATE TABLE `iidx_file` (
    `key` varchar(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `owner_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `purpose` varchar(10) NOT NULL,
    `content_type` varchar(20) NOT NULL,
    `size` int NOT NULL,
    `created_at` datetime(3) NOT NULL,
    CONSTRAINT `iidx_file_key` PRIMARY KEY(`key`)
);
CREATE TABLE `iidx_chart` (
    `id` char(38) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `title` varchar(255) COLLATE utf8mb4_0900_bin NOT NULL,
    `difficulty` char(1) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `version` varchar(64) NOT NULL,
    `normal_rank` varchar(2),
    `hard_rank` varchar(2),
    `normal_personal` boolean NOT NULL,
    `hard_personal` boolean NOT NULL,
    `is_active` boolean NOT NULL DEFAULT true,
    CONSTRAINT `iidx_chart_id` PRIMARY KEY(`id`)
);
CREATE TABLE `iidx_catalog_source` (
    `id` varchar(20) NOT NULL,
    `updated_on` date,
    `fetched_at` datetime(3),
    `chart_count` int NOT NULL DEFAULT 0,
    `url` varchar(500) NOT NULL,
    `revision` int NOT NULL DEFAULT 0,
    `last_attempt_at` datetime(3),
    CONSTRAINT `iidx_catalog_source_id` PRIMARY KEY(`id`)
);
CREATE TABLE `iidx_import` (
    `id` bigint AUTO_INCREMENT NOT NULL,
    `account_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `channel` varchar(10) NOT NULL,
    `game_version` bigint NOT NULL,
    `style` tinyint NOT NULL,
    `generated_at` datetime(3) NOT NULL,
    `dj_name` varchar(64),
    `iidx_id` varchar(64),
    `dan_rank` varchar(64),
    `dj_point` double,
    `play_count_sp` bigint,
    `play_count_dp` bigint,
    `radar_notes` double,
    `radar_chord` double,
    `radar_peak` double,
    `radar_charge` double,
    `radar_scratch` double,
    `radar_soflan` double,
    `received_count` int NOT NULL,
    `matched_count` int NOT NULL,
    `changed_count` int NOT NULL,
    `created_at` datetime(3) NOT NULL,
    CONSTRAINT `iidx_import_id` PRIMARY KEY(`id`)
);
CREATE TABLE `iidx_record` (
    `account_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `chart_id` char(38) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `lamp` varchar(10) NOT NULL,
    `score_grade` varchar(3),
    `ex_score` bigint,
    `miss_count` bigint,
    `source` varchar(10) NOT NULL DEFAULT 'manual',
    `memo` varchar(500) NOT NULL DEFAULT '',
    `updated_at` datetime(3) NOT NULL,
    CONSTRAINT `iidx_record_pk` PRIMARY KEY(`account_id`,`chart_id`)
);
CREATE TABLE `iidx_record_history` (
    `id` bigint AUTO_INCREMENT NOT NULL,
    `account_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `chart_id` char(38) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `lamp` varchar(10) NOT NULL,
    `score_grade` varchar(3),
    `ex_score` bigint,
    `miss_count` bigint,
    `source` varchar(10) NOT NULL,
    `import_id` bigint,
    `recorded_at` datetime(3) NOT NULL,
    CONSTRAINT `iidx_record_history_id` PRIMARY KEY(`id`)
);
CREATE TABLE `iidx_record_revision` (
    `account_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `revision` int NOT NULL DEFAULT 0,
    `updated_at` datetime(3),
    CONSTRAINT `iidx_record_revision_account_id` PRIMARY KEY(`account_id`)
);
CREATE TABLE `iidx_display_preference` (
    `account_id` char(36) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    `version_display` varchar(10) NOT NULL DEFAULT 'logo',
    `logo_opacity` tinyint unsigned NOT NULL DEFAULT 10,
    `updated_at` datetime(3) NOT NULL,
    CONSTRAINT `iidx_display_preference_account_id` PRIMARY KEY(`account_id`)
);
ALTER TABLE `iidx_account` ADD CONSTRAINT `iidx_account_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE set null ON UPDATE no action;
ALTER TABLE `iidx_profile` ADD CONSTRAINT `iidx_profile_account_id_iidx_account_fk` FOREIGN KEY (`account_id`) REFERENCES `iidx_account`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `iidx_follow` ADD CONSTRAINT `iidx_follow_follower_id_iidx_account_fk` FOREIGN KEY (`follower_id`) REFERENCES `iidx_account`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `iidx_follow` ADD CONSTRAINT `iidx_follow_followee_id_iidx_account_fk` FOREIGN KEY (`followee_id`) REFERENCES `iidx_account`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `iidx_block` ADD CONSTRAINT `iidx_block_blocker_id_iidx_account_fk` FOREIGN KEY (`blocker_id`) REFERENCES `iidx_account`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `iidx_block` ADD CONSTRAINT `iidx_block_blocked_id_iidx_account_fk` FOREIGN KEY (`blocked_id`) REFERENCES `iidx_account`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `iidx_post` ADD CONSTRAINT `iidx_post_author_id_iidx_account_fk` FOREIGN KEY (`author_id`) REFERENCES `iidx_account`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `iidx_comment` ADD CONSTRAINT `iidx_comment_post_id_iidx_post_id_fk` FOREIGN KEY (`post_id`) REFERENCES `iidx_post`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `iidx_comment` ADD CONSTRAINT `iidx_comment_author_id_iidx_account_fk` FOREIGN KEY (`author_id`) REFERENCES `iidx_account`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `iidx_file` ADD CONSTRAINT `iidx_file_owner_id_iidx_account_fk` FOREIGN KEY (`owner_id`) REFERENCES `iidx_account`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `iidx_import` ADD CONSTRAINT `iidx_import_account_id_iidx_account_fk` FOREIGN KEY (`account_id`) REFERENCES `iidx_account`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `iidx_record` ADD CONSTRAINT `iidx_record_account_id_iidx_account_fk` FOREIGN KEY (`account_id`) REFERENCES `iidx_account`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `iidx_record_history` ADD CONSTRAINT `iidx_record_history_account_id_iidx_account_fk` FOREIGN KEY (`account_id`) REFERENCES `iidx_account`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `iidx_record_history` ADD CONSTRAINT `iidx_record_history_import_id_iidx_import_id_fk` FOREIGN KEY (`import_id`) REFERENCES `iidx_import`(`id`) ON DELETE set null ON UPDATE no action;
ALTER TABLE `iidx_record_revision` ADD CONSTRAINT `iidx_record_revision_account_id_iidx_account_fk` FOREIGN KEY (`account_id`) REFERENCES `iidx_account`(`id`) ON DELETE cascade ON UPDATE no action;
ALTER TABLE `iidx_display_preference` ADD CONSTRAINT `iidx_display_preference_account_id_iidx_account_fk` FOREIGN KEY (`account_id`) REFERENCES `iidx_account`(`id`) ON DELETE cascade ON UPDATE no action;
CREATE INDEX `idx_iidx_follow_followee` ON `iidx_follow` (`followee_id`);
CREATE INDEX `idx_iidx_block_blocked` ON `iidx_block` (`blocked_id`);
CREATE INDEX `idx_iidx_post_kind_created` ON `iidx_post` (`kind`,`created_at`);
CREATE INDEX `idx_iidx_post_author_created` ON `iidx_post` (`author_id`,`created_at`);
CREATE INDEX `idx_iidx_comment_post_created` ON `iidx_comment` (`post_id`,`created_at`);
CREATE INDEX `idx_iidx_comment_author_created` ON `iidx_comment` (`author_id`,`created_at`);
CREATE INDEX `idx_iidx_file_owner_created` ON `iidx_file` (`owner_id`,`created_at`);
CREATE INDEX `idx_iidx_import_user` ON `iidx_import` (`account_id`,`id`);
CREATE INDEX `idx_iidx_record_history_user_chart` ON `iidx_record_history` (`account_id`,`chart_id`,`id`);
CREATE INDEX `idx_iidx_record_history_import` ON `iidx_record_history` (`import_id`);
CREATE INDEX `idx_iidx_record_revision_updated` ON `iidx_record_revision` (`updated_at`);
