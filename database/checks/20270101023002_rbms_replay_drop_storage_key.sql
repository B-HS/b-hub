SELECT CONCAT('storage_key 가 있는 리플레이: ', COUNT(*), '개')
FROM `rbms_replay` WHERE `storage_key` <> '' HAVING COUNT(*) > 0;
