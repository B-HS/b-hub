-- The owner of the hub asked for this. Everybody else turns it on, because the files take up their space.
UPDATE `mail_accounts`
	JOIN `user` ON `user`.`id` = `mail_accounts`.`user_id`
	SET `mail_accounts`.`attachments_saved_since` = NOW(3)
	WHERE FIND_IN_SET('admin', REPLACE(`user`.`role`, ' ', ''));
