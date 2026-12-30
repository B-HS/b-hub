-- The server moves these keys into the list of the hub when it starts, because only the server can read them. The rows stay.
ALTER TABLE `trip_ai_key` ADD COLUMN `moved_at` timestamp(3) NULL;
