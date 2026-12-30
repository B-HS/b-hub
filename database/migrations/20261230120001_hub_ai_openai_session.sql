-- A key of OpenAI is not a ChatGPT login. Conversations name what answers in them, so they change first.
UPDATE `ai_sessions` JOIN `ai_providers` ON `ai_providers`.`id` = `ai_sessions`.`provider_id`
SET `ai_sessions`.`provider` = 'openai'
WHERE `ai_providers`.`provider` = 'codex' AND `ai_providers`.`auth_type` = 'apikey';
