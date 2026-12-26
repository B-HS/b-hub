SELECT CONCAT('같은 이름이 되는 카테고리: ', GROUP_CONCAT(`categoryId`, ' ', `category` ORDER BY `categoryId` SEPARATOR ', '))
FROM `categories` GROUP BY `category` COLLATE utf8mb4_0900_as_ci HAVING COUNT(*) > 1;
