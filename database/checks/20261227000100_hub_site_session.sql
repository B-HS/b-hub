SELECT CONCAT(TABLE_NAME, '.id 의 정렬 규칙(', COLLATION_NAME, ')이 DB 의 기본값(', @@collation_database, ')과 달라 외래 키를 만들 수 없습니다')
FROM information_schema.COLUMNS
WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME IN ('user', 'session') AND COLUMN_NAME = 'id' AND COLLATION_NAME <> @@collation_database;
