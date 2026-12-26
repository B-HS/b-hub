CREATE TABLE `lazy_environments` (
    `user_id` varchar(36) NOT NULL,
    `recipe_id` varchar(255) COLLATE utf8mb4_0900_bin NOT NULL,
    `pinned_version` text,
    `custom_path` text,
    `enabled` boolean NOT NULL DEFAULT true,
    `updated_at` timestamp(3) NOT NULL,
    CONSTRAINT `lazy_environments_pk` PRIMARY KEY(`user_id`,`recipe_id`),
    CONSTRAINT `lazy_environments_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade
);
CREATE TABLE `lazy_custom_recipes` (
    `user_id` varchar(36) NOT NULL,
    `recipe_id` varchar(255) COLLATE utf8mb4_0900_bin NOT NULL,
    `recipe_json` longtext NOT NULL,
    `updated_at` timestamp(3) NOT NULL,
    CONSTRAINT `lazy_custom_recipes_pk` PRIMARY KEY(`user_id`,`recipe_id`),
    CONSTRAINT `lazy_custom_recipes_user_id_user_id_fk` FOREIGN KEY (`user_id`) REFERENCES `user`(`id`) ON DELETE cascade
);
