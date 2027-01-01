SELECT CONCAT('local_path 가 있는 파일: ', COUNT(*), '개')
FROM `cloud_assets` WHERE `local_path` <> '' HAVING COUNT(*) > 0;
