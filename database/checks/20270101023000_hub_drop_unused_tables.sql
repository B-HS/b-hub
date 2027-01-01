SELECT CONCAT(`name`, ' 표에 행이 ', `total`, '개 있습니다. 지울지 다시 정합니다')
FROM (
	SELECT 'follows' AS `name`, COUNT(*) AS `total` FROM `follows`
	UNION ALL SELECT 'message_likes', COUNT(*) FROM `message_likes`
	UNION ALL SELECT 'message_bookmarks', COUNT(*) FROM `message_bookmarks`
	UNION ALL SELECT 'ai_prompts', COUNT(*) FROM `ai_prompts`
) AS `counted`
WHERE `total` > 0;
