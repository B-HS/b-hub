ALTER TABLE `categories`
	MODIFY COLUMN `category` varchar(255) COLLATE utf8mb4_0900_as_ci NOT NULL,
	ADD CONSTRAINT `uq_categories_category` UNIQUE(`category`);
