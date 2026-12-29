ALTER TABLE `memo_page_state` ADD COLUMN `notify` enum('all','replies','mentions','none') DEFAULT NULL;
