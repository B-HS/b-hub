-- The limits of this month go on counting what was used before. The old rows stay.
INSERT INTO `ai_usage` (`user_id`, `day`, `consumer`, `calls`, `input_tokens`, `output_tokens`, `cached_input_tokens`)
SELECT `account`.`user_id`, `used`.`day`, 'rbms', `used`.`calls`, `used`.`input_tokens`, `used`.`output_tokens`, `used`.`cached_input_tokens`
FROM `rbms_ai_usage` `used`
JOIN `rbms_account` `account` ON `account`.`id` = `used`.`account_id`
WHERE `account`.`user_id` IS NOT NULL;
