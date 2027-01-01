-- Replays are kept in the table itself. No row had a key.
ALTER TABLE `rbms_replay` DROP COLUMN `storage_key`;
