SELECT CONCAT('같은 로그인 수단이 겹친 account 행: ', GROUP_CONCAT(`id` ORDER BY `created_at`, `id` SEPARATOR ', '))
FROM `account` GROUP BY `provider_id`, `account_id` HAVING COUNT(*) > 1
UNION ALL
SELECT CONCAT('provider_id 가 32자, account_id 가 255자를 넘는 account 행: ', `id`)
FROM `account` WHERE CHAR_LENGTH(`provider_id`) > 32 OR CHAR_LENGTH(`account_id`) > 255;
