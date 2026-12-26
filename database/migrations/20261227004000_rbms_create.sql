CREATE TABLE `rbms_account` (
  `id` varchar(36) NOT NULL,
  `user_id` varchar(36) DEFAULT NULL,
  `login_id` varchar(64) NOT NULL,
  `password` text,
  `name` text NOT NULL,
  `email` varchar(255) DEFAULT NULL,
  `rank` varchar(32) NOT NULL DEFAULT '',
  `linked_at` timestamp(3) NULL DEFAULT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
  `updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
  PRIMARY KEY (`id`),
  UNIQUE KEY `rbms_account_user_id_unique` (`user_id`),
  UNIQUE KEY `rbms_account_login_id_unique` (`login_id`),
  UNIQUE KEY `rbms_account_email_unique` (`email`),
  CONSTRAINT `rbms_account_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE SET NULL
);
CREATE TABLE `rbms_chart` (
  `sha256` char(64) NOT NULL,
  `md5` char(32) DEFAULT NULL,
  `title` varchar(255) NOT NULL DEFAULT '',
  `subtitle` varchar(255) NOT NULL DEFAULT '',
  `genre` varchar(255) NOT NULL DEFAULT '',
  `artist` varchar(255) NOT NULL DEFAULT '',
  `subartist` varchar(255) NOT NULL DEFAULT '',
  `level` int DEFAULT NULL,
  `total` double DEFAULT NULL,
  `mode` varchar(16) NOT NULL DEFAULT '',
  `lntype` int NOT NULL DEFAULT '0',
  `judge` int NOT NULL DEFAULT '0',
  `minbpm` int NOT NULL DEFAULT '0',
  `maxbpm` int NOT NULL DEFAULT '0',
  `notes` int NOT NULL DEFAULT '0',
  `has_ln` tinyint(1) NOT NULL DEFAULT '0',
  `has_cn` tinyint(1) NOT NULL DEFAULT '0',
  `has_hcn` tinyint(1) NOT NULL DEFAULT '0',
  `has_mine` tinyint(1) NOT NULL DEFAULT '0',
  `has_random` tinyint(1) NOT NULL DEFAULT '0',
  `has_stop` tinyint(1) NOT NULL DEFAULT '0',
  `url` varchar(512) DEFAULT NULL,
  `appendurl` varchar(512) DEFAULT NULL,
  `extra` json DEFAULT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  `updated_at` timestamp(3) NOT NULL DEFAULT (now()),
  PRIMARY KEY (`sha256`),
  UNIQUE KEY `rbms_chart_md5_uniq` (`md5`),
  KEY `rbms_chart_title_idx` (`title`)
);
CREATE TABLE `rbms_score` (
  `id` varchar(36) NOT NULL,
  `account_id` varchar(36) DEFAULT NULL,
  `guest_name` varchar(64) DEFAULT NULL,
  `chart_sha256` char(64) NOT NULL,
  `chart_md5` char(32) DEFAULT NULL,
  `mode` varchar(16) NOT NULL DEFAULT '',
  `lntype` int NOT NULL DEFAULT '0',
  `clear` tinyint NOT NULL DEFAULT '0',
  `epg` int NOT NULL DEFAULT '0',
  `lpg` int NOT NULL DEFAULT '0',
  `egr` int NOT NULL DEFAULT '0',
  `lgr` int NOT NULL DEFAULT '0',
  `egd` int NOT NULL DEFAULT '0',
  `lgd` int NOT NULL DEFAULT '0',
  `ebd` int NOT NULL DEFAULT '0',
  `lbd` int NOT NULL DEFAULT '0',
  `epr` int NOT NULL DEFAULT '0',
  `lpr` int NOT NULL DEFAULT '0',
  `ems` int NOT NULL DEFAULT '0',
  `lms` int NOT NULL DEFAULT '0',
  `pgreat` int NOT NULL DEFAULT '0',
  `great` int NOT NULL DEFAULT '0',
  `good` int NOT NULL DEFAULT '0',
  `bad` int NOT NULL DEFAULT '0',
  `poor` int NOT NULL DEFAULT '0',
  `miss` int NOT NULL DEFAULT '0',
  `fast` int NOT NULL DEFAULT '0',
  `slow` int NOT NULL DEFAULT '0',
  `combobreak` int NOT NULL DEFAULT '0',
  `empty_poor` int NOT NULL DEFAULT '0',
  `avgjudge` bigint NOT NULL DEFAULT '0',
  `ex_score` int NOT NULL DEFAULT '0',
  `max_ex_score` int NOT NULL DEFAULT '0',
  `max_combo` int NOT NULL DEFAULT '0',
  `notes` int NOT NULL DEFAULT '0',
  `passnotes` int NOT NULL DEFAULT '0',
  `minbp` int NOT NULL DEFAULT '0',
  `gauge_value` float NOT NULL DEFAULT '0',
  `gauge` tinyint NOT NULL DEFAULT '0',
  `option` bigint NOT NULL DEFAULT '0',
  `random` varchar(16) NOT NULL DEFAULT 'Off',
  `random_p2` varchar(16) DEFAULT NULL,
  `scratch_left` tinyint(1) NOT NULL DEFAULT '0',
  `scratch_auto` tinyint(1) NOT NULL DEFAULT '0',
  `seed` bigint NOT NULL DEFAULT '0',
  `hispeed` double NOT NULL DEFAULT '0',
  `constant` tinyint(1) NOT NULL DEFAULT '0',
  `green_number` int DEFAULT NULL,
  `lift` float NOT NULL DEFAULT '0',
  `lane_cover` float NOT NULL DEFAULT '0',
  `assist` int NOT NULL DEFAULT '0',
  `judge_rate` int NOT NULL DEFAULT '100',
  `offset_ms` int NOT NULL DEFAULT '0',
  `auto_offset` tinyint(1) NOT NULL DEFAULT '0',
  `total_override` double NOT NULL DEFAULT '0',
  `autoplay` tinyint(1) NOT NULL DEFAULT '0',
  `input_device` varchar(32) NOT NULL DEFAULT '',
  `judge_algorithm` varchar(16) NOT NULL DEFAULT '',
  `rule` varchar(16) NOT NULL DEFAULT '',
  `skin` varchar(64) NOT NULL DEFAULT '',
  `client` varchar(64) NOT NULL DEFAULT '',
  `client_build_sha256` char(64) DEFAULT NULL,
  `client_platform` varchar(32) DEFAULT NULL,
  `ranked` tinyint(1) NOT NULL DEFAULT '1',
  `flags` json DEFAULT NULL,
  `verified` tinyint(1) NOT NULL DEFAULT '0',
  `replay_id` varchar(36) DEFAULT NULL,
  `played_at` bigint NOT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  `extra` json DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `rbms_score_idempotent_uniq` (`account_id`,`chart_sha256`,`played_at`),
  KEY `rbms_score_ranking_idx` (`chart_sha256`,`ranked`,`clear`,`ex_score`),
  KEY `rbms_score_player_idx` (`account_id`,`played_at`),
  KEY `rbms_score_build_idx` (`client_build_sha256`),
  KEY `rbms_score_recent_idx` (`played_at`),
  CONSTRAINT `rbms_score_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE SET NULL
);
CREATE TABLE `rbms_chart_best` (
  `chart_sha256` char(64) NOT NULL,
  `account_id` varchar(36) NOT NULL,
  `score_id` varchar(36) NOT NULL,
  `clear` tinyint NOT NULL DEFAULT '0',
  `ex_score` int NOT NULL DEFAULT '0',
  `minbp` int NOT NULL DEFAULT '0',
  `max_combo` int NOT NULL DEFAULT '0',
  `updated_at` timestamp(3) NOT NULL DEFAULT (now()),
  `scratch_auto` tinyint(1) NOT NULL DEFAULT '0',
  `assist_grade` tinyint NOT NULL DEFAULT '0',
  PRIMARY KEY (`chart_sha256`,`account_id`,`scratch_auto`),
  KEY `rbms_chart_best_rank_idx` (`chart_sha256`,`scratch_auto`,`clear`,`ex_score`),
  KEY `rbms_chart_best_user_idx` (`account_id`,`scratch_auto`),
  KEY `rbms_chart_best_rank_grade_idx` (`chart_sha256`,`scratch_auto`,`clear`,`assist_grade`,`ex_score`)
);
CREATE TABLE `rbms_replay` (
  `id` varchar(36) NOT NULL,
  `account_id` varchar(36) DEFAULT NULL,
  `chart_sha256` char(64) NOT NULL,
  `score_id` varchar(36) DEFAULT NULL,
  `format` varchar(32) NOT NULL DEFAULT '',
  `mode` varchar(16) NOT NULL DEFAULT '',
  `random` varchar(16) NOT NULL DEFAULT 'Off',
  `random_p2` varchar(16) DEFAULT NULL,
  `seed` bigint NOT NULL DEFAULT '0',
  `lntype` int NOT NULL DEFAULT '0',
  `offset_ms` int NOT NULL DEFAULT '0',
  `judge_rate` int NOT NULL DEFAULT '100',
  `scratch_auto` tinyint(1) NOT NULL DEFAULT '0',
  `constant` tinyint(1) NOT NULL DEFAULT '0',
  `gauge` tinyint NOT NULL DEFAULT '0',
  `client_build_sha256` char(64) DEFAULT NULL,
  `event_count` int NOT NULL DEFAULT '0',
  `duration_us` bigint NOT NULL DEFAULT '0',
  `size` int NOT NULL DEFAULT '0',
  `storage_key` varchar(255) DEFAULT NULL,
  `data` mediumtext,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  PRIMARY KEY (`id`),
  KEY `rbms_replay_chart_idx` (`chart_sha256`),
  KEY `rbms_replay_score_idx` (`score_id`),
  KEY `rbms_replay_user_idx` (`account_id`)
);
CREATE TABLE `rbms_api_token` (
  `id` varchar(36) NOT NULL,
  `account_id` varchar(36) NOT NULL,
  `token_hash` varchar(255) NOT NULL,
  `label` varchar(64) NOT NULL DEFAULT '',
  `last_used_at` bigint DEFAULT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  `revoked` tinyint(1) NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `rbms_api_token_hash_uniq` (`token_hash`),
  KEY `rbms_api_token_user_idx` (`account_id`),
  CONSTRAINT `rbms_api_token_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_rival` (
  `account_id` varchar(36) NOT NULL,
  `rival_account_id` varchar(36) NOT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  PRIMARY KEY (`account_id`,`rival_account_id`)
);
CREATE TABLE `rbms_setting_blob` (
  `account_id` varchar(36) NOT NULL,
  `name` varchar(64) NOT NULL,
  `format` varchar(16) NOT NULL DEFAULT '',
  `content` mediumtext NOT NULL,
  `size` int NOT NULL DEFAULT '0',
  `updated_at` bigint NOT NULL DEFAULT '0',
  PRIMARY KEY (`account_id`,`name`)
);
CREATE TABLE `rbms_course` (
  `course_hash` varchar(128) NOT NULL,
  `name` varchar(255) NOT NULL DEFAULT '',
  `lntype` int NOT NULL DEFAULT '0',
  `constraint` json DEFAULT NULL,
  `trophy` json DEFAULT NULL,
  `extra` json DEFAULT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  PRIMARY KEY (`course_hash`)
);
CREATE TABLE `rbms_course_chart` (
  `course_hash` varchar(128) NOT NULL,
  `position` int NOT NULL,
  `chart_sha256` char(64) NOT NULL,
  `md5` char(32) NOT NULL DEFAULT '',
  `title` varchar(255) NOT NULL DEFAULT '',
  PRIMARY KEY (`course_hash`,`position`)
);
CREATE TABLE `rbms_course_score` (
  `id` varchar(36) NOT NULL,
  `account_id` varchar(36) DEFAULT NULL,
  `course_hash` varchar(128) NOT NULL,
  `clear` tinyint NOT NULL DEFAULT '0',
  `epg` int NOT NULL DEFAULT '0',
  `lpg` int NOT NULL DEFAULT '0',
  `egr` int NOT NULL DEFAULT '0',
  `lgr` int NOT NULL DEFAULT '0',
  `egd` int NOT NULL DEFAULT '0',
  `lgd` int NOT NULL DEFAULT '0',
  `ebd` int NOT NULL DEFAULT '0',
  `lbd` int NOT NULL DEFAULT '0',
  `epr` int NOT NULL DEFAULT '0',
  `lpr` int NOT NULL DEFAULT '0',
  `ems` int NOT NULL DEFAULT '0',
  `lms` int NOT NULL DEFAULT '0',
  `ex_score` int NOT NULL DEFAULT '0',
  `max_combo` int NOT NULL DEFAULT '0',
  `gauge_value` float NOT NULL DEFAULT '0',
  `minbp` int NOT NULL DEFAULT '0',
  `trophy` varchar(32) DEFAULT NULL,
  `ranked` tinyint(1) NOT NULL DEFAULT '1',
  `played_at` bigint NOT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  `extra` json DEFAULT NULL,
  `scratch_auto` tinyint(1) NOT NULL DEFAULT '0',
  `pgreat` int NOT NULL DEFAULT '0',
  `great` int NOT NULL DEFAULT '0',
  `good` int NOT NULL DEFAULT '0',
  `bad` int NOT NULL DEFAULT '0',
  `poor` int NOT NULL DEFAULT '0',
  `miss` int NOT NULL DEFAULT '0',
  `fast` int NOT NULL DEFAULT '0',
  `slow` int NOT NULL DEFAULT '0',
  `combobreak` int NOT NULL DEFAULT '0',
  `empty_poor` int NOT NULL DEFAULT '0',
  `max_ex_score` int NOT NULL DEFAULT '0',
  `gauge` tinyint DEFAULT NULL,
  `course_gauge` varchar(16) DEFAULT NULL,
  `stages` json DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `rbms_course_score_idempotent_uniq` (`account_id`,`course_hash`,`played_at`),
  KEY `rbms_course_score_rank_idx` (`course_hash`,`ranked`,`clear`,`ex_score`)
);
CREATE TABLE `rbms_course_best` (
  `course_hash` varchar(128) NOT NULL,
  `account_id` varchar(36) NOT NULL,
  `course_score_id` varchar(36) NOT NULL,
  `clear` tinyint NOT NULL DEFAULT '0',
  `ex_score` int NOT NULL DEFAULT '0',
  `minbp` int NOT NULL DEFAULT '0',
  `max_combo` int NOT NULL DEFAULT '0',
  `updated_at` timestamp(3) NOT NULL DEFAULT (now()),
  `scratch_auto` tinyint(1) NOT NULL DEFAULT '0',
  `assist_grade` tinyint NOT NULL DEFAULT '0',
  PRIMARY KEY (`course_hash`,`account_id`,`scratch_auto`)
);
CREATE TABLE `rbms_course_source` (
  `id` varchar(64) NOT NULL,
  `kind` varchar(16) NOT NULL,
  `name` varchar(255) NOT NULL DEFAULT '',
  `maker` varchar(255) NOT NULL DEFAULT '',
  `page_url` varchar(512) NOT NULL DEFAULT '',
  `file_url` varchar(512) NOT NULL DEFAULT '',
  `retrieved_at` bigint NOT NULL DEFAULT '0',
  `file_sha256` char(64) NOT NULL DEFAULT '',
  `detail` json DEFAULT NULL,
  `updated_at` timestamp(3) NOT NULL DEFAULT (now()),
  PRIMARY KEY (`id`)
);
CREATE TABLE `rbms_course_group` (
  `id` varchar(64) NOT NULL,
  `source_id` varchar(64) NOT NULL,
  `name` varchar(255) NOT NULL DEFAULT '',
  `keys` int NOT NULL DEFAULT '0',
  `position` int NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`)
);
CREATE TABLE `rbms_course_group_member` (
  `group_id` varchar(64) NOT NULL,
  `course_hash` varchar(128) NOT NULL,
  `position` int NOT NULL,
  `active` tinyint(1) NOT NULL DEFAULT '1',
  PRIMARY KEY (`group_id`,`course_hash`),
  KEY `rbms_course_group_member_course_idx` (`course_hash`)
);
CREATE TABLE `rbms_dan_course` (
  `course_hash` varchar(128) NOT NULL,
  `system` varchar(32) NOT NULL,
  `label` varchar(64) NOT NULL,
  `rank` int NOT NULL,
  PRIMARY KEY (`course_hash`),
  KEY `rbms_dan_course_system_idx` (`system`,`rank`)
);
CREATE TABLE `rbms_user_dan` (
  `account_id` varchar(36) NOT NULL,
  `system` varchar(32) NOT NULL,
  `label` varchar(64) NOT NULL,
  `rank` int NOT NULL,
  `course_hash` varchar(128) NOT NULL,
  `course_score_id` varchar(36) NOT NULL,
  `course_gauge` varchar(16) NOT NULL,
  `gauge` tinyint NOT NULL,
  `acquired_at` bigint NOT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  `assisted` tinyint(1) NOT NULL DEFAULT '0',
  PRIMARY KEY (`account_id`,`system`,`label`,`assisted`),
  CONSTRAINT `rbms_user_dan_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_user_dan_display` (
  `account_id` varchar(36) NOT NULL,
  `system` varchar(32) NOT NULL,
  `label` varchar(64) DEFAULT NULL,
  `updated_at` timestamp(3) NOT NULL DEFAULT (now()),
  `assisted` tinyint(1) NOT NULL DEFAULT '0',
  PRIMARY KEY (`account_id`,`system`),
  CONSTRAINT `rbms_user_dan_display_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_difficulty_table` (
  `id` varchar(64) NOT NULL,
  `name` varchar(255) NOT NULL DEFAULT '',
  `url` varchar(512) DEFAULT NULL,
  `extra` json DEFAULT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  PRIMARY KEY (`id`)
);
CREATE TABLE `rbms_table_folder` (
  `id` varchar(64) NOT NULL,
  `table_id` varchar(64) NOT NULL,
  `name` varchar(255) NOT NULL DEFAULT '',
  `position` int NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  KEY `rbms_table_folder_table_idx` (`table_id`)
);
CREATE TABLE `rbms_table_chart` (
  `folder_id` varchar(64) NOT NULL,
  `chart_sha256` char(64) NOT NULL,
  PRIMARY KEY (`folder_id`,`chart_sha256`)
);
CREATE TABLE `rbms_table_course` (
  `table_id` varchar(64) NOT NULL,
  `course_hash` varchar(128) NOT NULL,
  PRIMARY KEY (`table_id`,`course_hash`)
);
CREATE TABLE `rbms_table_snapshot` (
  `table_id` varchar(64) NOT NULL,
  `header_url` varchar(512) NOT NULL,
  `data_url` varchar(512) NOT NULL,
  `header_sha256` char(64) NOT NULL,
  `data_sha256` char(64) NOT NULL,
  `header_gz` mediumblob NOT NULL,
  `data_gz` mediumblob NOT NULL,
  `entry_count` int NOT NULL,
  `level_count` int NOT NULL,
  `fetched_at` bigint NOT NULL,
  `checked_at` bigint NOT NULL,
  `last_outcome` varchar(64) NOT NULL DEFAULT '',
  PRIMARY KEY (`table_id`)
);
CREATE TABLE `rbms_client_build` (
  `sha256` char(64) NOT NULL,
  `version` varchar(32) NOT NULL DEFAULT '',
  `platform` varchar(32) NOT NULL DEFAULT '',
  `channel` varchar(16) NOT NULL DEFAULT 'stable',
  `released_at` bigint NOT NULL DEFAULT '0',
  `trusted` tinyint(1) NOT NULL DEFAULT '1',
  `note` varchar(255) NOT NULL DEFAULT '',
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  PRIMARY KEY (`sha256`)
);
CREATE TABLE `rbms_submission_audit` (
  `id` varchar(36) NOT NULL,
  `score_id` varchar(36) DEFAULT NULL,
  `account_id` varchar(36) DEFAULT NULL,
  `client_build_sha256` char(64) DEFAULT NULL,
  `client_platform` varchar(32) DEFAULT NULL,
  `ip` varchar(64) DEFAULT NULL,
  `user_agent` varchar(255) DEFAULT NULL,
  `accepted` tinyint(1) NOT NULL DEFAULT '0',
  `ranked` tinyint(1) NOT NULL DEFAULT '0',
  `flags` json DEFAULT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  PRIMARY KEY (`id`),
  KEY `rbms_submission_audit_build_idx` (`client_build_sha256`),
  KEY `rbms_submission_audit_created_idx` (`created_at`)
);
CREATE TABLE `rbms_user_folder` (
  `id` varchar(36) NOT NULL,
  `account_id` varchar(36) NOT NULL,
  `name` varchar(64) NOT NULL,
  `description` varchar(255) NOT NULL DEFAULT '',
  `is_public` tinyint(1) NOT NULL DEFAULT '0',
  `position` int NOT NULL DEFAULT '0',
  `item_count` int NOT NULL DEFAULT '0',
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  `updated_at` bigint NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `rbms_user_folder_owner_name_uniq` (`account_id`,`name`),
  KEY `rbms_user_folder_owner_position_idx` (`account_id`,`position`),
  CONSTRAINT `rbms_user_folder_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_user_folder_item` (
  `folder_id` varchar(36) NOT NULL,
  `md5` char(32) NOT NULL,
  `sha256` char(64) DEFAULT NULL,
  `title` varchar(200) NOT NULL DEFAULT '',
  `artist` varchar(200) NOT NULL DEFAULT '',
  `note` varchar(100) NOT NULL DEFAULT '',
  `position` int NOT NULL DEFAULT '0',
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  PRIMARY KEY (`folder_id`,`md5`),
  KEY `rbms_user_folder_item_position_idx` (`folder_id`,`position`),
  KEY `rbms_user_folder_item_md5_idx` (`md5`),
  CONSTRAINT `rbms_user_folder_item_folder_id_user_folder_id_fk` FOREIGN KEY (`folder_id`) REFERENCES `rbms_user_folder` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_chart_pattern` (
  `md5` char(32) NOT NULL,
  `sha256` char(64) NOT NULL,
  `mode` varchar(16) NOT NULL,
  `format_version` int NOT NULL,
  `parser_version` int NOT NULL,
  `playable_notes` int NOT NULL DEFAULT '0',
  `note_count` int NOT NULL DEFAULT '0',
  `content_hash` char(64) NOT NULL,
  `byte_size` int NOT NULL DEFAULT '0',
  `data` mediumblob NOT NULL,
  `features` json DEFAULT NULL,
  `features_version` int NOT NULL DEFAULT '0',
  `uploaded_by_account_id` varchar(36) DEFAULT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  `updated_at` bigint NOT NULL DEFAULT '0',
  PRIMARY KEY (`md5`),
  KEY `rbms_chart_pattern_sha256_idx` (`sha256`)
);
CREATE TABLE `rbms_chart_blocklist` (
  `sha256` char(64) NOT NULL,
  `md5` char(32) NOT NULL,
  `source_id` varchar(64) NOT NULL,
  `source_label` varchar(200) NOT NULL,
  `path` varchar(512) NOT NULL,
  `added_by_account_id` varchar(36) DEFAULT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  PRIMARY KEY (`sha256`),
  UNIQUE KEY `rbms_chart_blocklist_md5_uniq` (`md5`),
  KEY `rbms_chart_blocklist_source_idx` (`source_id`)
);
CREATE TABLE `rbms_play_trace` (
  `id` varchar(36) NOT NULL,
  `score_id` varchar(36) NOT NULL,
  `account_id` varchar(36) NOT NULL,
  `chart_sha256` char(64) NOT NULL,
  `chart_md5` char(32) DEFAULT NULL,
  `played_at` bigint NOT NULL,
  `format_version` int NOT NULL,
  `note_count` int NOT NULL DEFAULT '0',
  `byte_size` int NOT NULL DEFAULT '0',
  `stored_size` int NOT NULL DEFAULT '0',
  `data` mediumblob NOT NULL,
  `created_at` bigint NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `rbms_play_trace_score_uniq` (`score_id`),
  KEY `rbms_play_trace_user_played_idx` (`account_id`,`played_at`),
  KEY `rbms_play_trace_chart_user_idx` (`chart_sha256`,`account_id`),
  CONSTRAINT `rbms_play_trace_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_play_analysis` (
  `trace_id` varchar(36) NOT NULL,
  `analysis_version` int NOT NULL,
  `summary` json NOT NULL,
  `pattern_join` varchar(16) NOT NULL,
  `pattern_md5` char(32) DEFAULT NULL,
  `computed_at` bigint NOT NULL,
  PRIMARY KEY (`trace_id`),
  KEY `rbms_play_analysis_version_idx` (`analysis_version`),
  CONSTRAINT `rbms_play_analysis_trace_id_play_trace_id_fk` FOREIGN KEY (`trace_id`) REFERENCES `rbms_play_trace` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_play_share_setting` (
  `account_id` varchar(36) NOT NULL,
  `rival_segments` tinyint(1) NOT NULL DEFAULT '0',
  `updated_at` bigint NOT NULL DEFAULT '0',
  PRIMARY KEY (`account_id`),
  CONSTRAINT `rbms_play_share_setting_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_play_profile` (
  `account_id` varchar(36) NOT NULL,
  `window_key` varchar(16) NOT NULL,
  `profile_version` int NOT NULL,
  `fingerprint` char(64) NOT NULL,
  `data` json NOT NULL,
  `computed_at` bigint NOT NULL,
  PRIMARY KEY (`account_id`,`window_key`),
  CONSTRAINT `rbms_play_profile_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_training_chart` (
  `id` varchar(36) NOT NULL,
  `account_id` varchar(36) NOT NULL,
  `md5` char(32) NOT NULL,
  `sha256` char(64) NOT NULL,
  `title` varchar(200) NOT NULL,
  `play_level` int NOT NULL,
  `bpm` int NOT NULL,
  `note_count` int NOT NULL,
  `length_ms` int NOT NULL,
  `generator_version` int NOT NULL,
  `spec` json NOT NULL,
  `request` json NOT NULL,
  `profile_snapshot` json NOT NULL,
  `bms` mediumblob NOT NULL,
  `provider` varchar(16) NOT NULL,
  `model` varchar(128) NOT NULL,
  `created_at` bigint NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `rbms_training_chart_md5_uniq` (`md5`),
  KEY `rbms_training_chart_sha256_idx` (`sha256`),
  KEY `rbms_training_chart_user_created_idx` (`account_id`,`created_at`),
  CONSTRAINT `rbms_training_chart_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_training_folder` (
  `account_id` varchar(36) NOT NULL,
  `folder_id` varchar(36) NOT NULL,
  `created_at` bigint NOT NULL,
  PRIMARY KEY (`account_id`),
  KEY `rbms_training_folder_folder_id_user_folder_id_fk` (`folder_id`),
  CONSTRAINT `rbms_training_folder_folder_id_user_folder_id_fk` FOREIGN KEY (`folder_id`) REFERENCES `rbms_user_folder` (`id`) ON DELETE CASCADE,
  CONSTRAINT `rbms_training_folder_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_ai_credential` (
  `account_id` varchar(36) NOT NULL,
  `provider` varchar(16) NOT NULL,
  `ciphertext` varchar(1024) NOT NULL,
  `iv` varchar(24) NOT NULL,
  `auth_tag` varchar(32) NOT NULL,
  `wrapped_dek` varchar(64) NOT NULL,
  `dek_iv` varchar(24) NOT NULL,
  `dek_tag` varchar(32) NOT NULL,
  `kek_version` varchar(32) NOT NULL,
  `key_hint` varchar(8) NOT NULL,
  `model` varchar(128) DEFAULT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  `updated_at` bigint NOT NULL DEFAULT '0',
  `last_validated_at` bigint DEFAULT NULL,
  `last_error_kind` varchar(32) DEFAULT NULL,
  PRIMARY KEY (`account_id`,`provider`),
  CONSTRAINT `rbms_ai_credential_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_ai_usage` (
  `account_id` varchar(36) NOT NULL,
  `day` char(10) NOT NULL,
  `calls` int NOT NULL DEFAULT '0',
  `input_tokens` bigint NOT NULL DEFAULT '0',
  `output_tokens` bigint NOT NULL DEFAULT '0',
  `cached_input_tokens` bigint NOT NULL DEFAULT '0',
  PRIMARY KEY (`account_id`,`day`),
  CONSTRAINT `rbms_ai_usage_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_ai_inflight` (
  `account_id` varchar(36) NOT NULL,
  `slot` int NOT NULL,
  `run_id` varchar(36) NOT NULL,
  `expires_at` bigint NOT NULL,
  PRIMARY KEY (`account_id`,`slot`),
  CONSTRAINT `rbms_ai_inflight_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_ai_result` (
  `id` varchar(36) NOT NULL,
  `account_id` varchar(36) NOT NULL,
  `feature` varchar(32) NOT NULL,
  `subject_key` varchar(128) NOT NULL,
  `input_hash` char(64) NOT NULL,
  `analysis_version` int NOT NULL DEFAULT '0',
  `prompt_version` int NOT NULL DEFAULT '0',
  `provider` varchar(16) NOT NULL,
  `model` varchar(128) NOT NULL,
  `output` json NOT NULL,
  `usage` json NOT NULL,
  `created_at` timestamp(3) NOT NULL DEFAULT (now()),
  PRIMARY KEY (`id`),
  UNIQUE KEY `rbms_ai_result_input_uniq` (`account_id`,`feature`,`subject_key`,`input_hash`),
  KEY `rbms_ai_result_recent_idx` (`account_id`,`feature`,`created_at`),
  CONSTRAINT `rbms_ai_result_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_ai_setting` (
  `id` varchar(16) NOT NULL,
  `daily_calls` int NOT NULL,
  `concurrent_runs` int NOT NULL,
  `default_monthly_token_limit` bigint DEFAULT NULL,
  `updated_at` bigint NOT NULL DEFAULT '0',
  `updated_by_account_id` varchar(36) DEFAULT NULL,
  PRIMARY KEY (`id`)
);
CREATE TABLE `rbms_ai_user_setting` (
  `account_id` varchar(36) NOT NULL,
  `monthly_token_limit` bigint DEFAULT NULL,
  `default_provider` varchar(16) DEFAULT NULL,
  `updated_at` bigint NOT NULL DEFAULT '0',
  PRIMARY KEY (`account_id`),
  CONSTRAINT `rbms_ai_user_setting_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_ai_goal` (
  `id` varchar(36) NOT NULL,
  `account_id` varchar(36) NOT NULL,
  `kind` varchar(32) NOT NULL,
  `params` json NOT NULL,
  `created_at` bigint NOT NULL,
  `archived_at` bigint DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `rbms_ai_goal_user_idx` (`account_id`,`archived_at`),
  CONSTRAINT `rbms_ai_goal_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
CREATE TABLE `rbms_ai_practice_folder` (
  `account_id` varchar(36) NOT NULL,
  `preview_hash` char(64) NOT NULL,
  `folder_id` varchar(36) NOT NULL,
  `created_at` bigint NOT NULL,
  PRIMARY KEY (`account_id`,`preview_hash`),
  KEY `rbms_ai_practice_folder_folder_id_user_folder_id_fk` (`folder_id`),
  CONSTRAINT `rbms_ai_practice_folder_folder_id_user_folder_id_fk` FOREIGN KEY (`folder_id`) REFERENCES `rbms_user_folder` (`id`) ON DELETE CASCADE,
  CONSTRAINT `rbms_ai_practice_folder_account_id_account_id_fk` FOREIGN KEY (`account_id`) REFERENCES `rbms_account` (`id`) ON DELETE CASCADE
);
