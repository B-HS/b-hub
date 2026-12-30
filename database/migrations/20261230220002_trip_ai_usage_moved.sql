-- Adds up what was stored for each answer. The old rows stay.
INSERT INTO `ai_usage` (`user_id`, `day`, `consumer`, `calls`, `input_tokens`, `output_tokens`)
SELECT `user_id`, DATE_FORMAT(`created_at`, '%Y-%m-%d'), 'trip', COUNT(*), SUM(`input_tokens`), SUM(`output_tokens`)
FROM `trip_ai_usage`
GROUP BY `user_id`, DATE_FORMAT(`created_at`, '%Y-%m-%d');
