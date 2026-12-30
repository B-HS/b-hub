INSERT INTO `rbms_ai_model` (`account_id`, `provider`, `model`)
SELECT `account_id`, `provider`, `model` FROM `rbms_ai_credential` WHERE `model` IS NOT NULL;
