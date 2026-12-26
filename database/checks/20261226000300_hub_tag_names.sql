SELECT CONCAT('같은 이름이 되는 태그: ', GROUP_CONCAT(`tagId`, ' ', `tag` ORDER BY `tagId` SEPARATOR ', '))
FROM `tags` GROUP BY `tag` COLLATE utf8mb4_0900_as_ci HAVING COUNT(*) > 1;
