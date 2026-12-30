-- These rows hold tokens for Spotify, which were never for signing in to the hub.
DELETE FROM `account` WHERE `provider_id` = 'spotify';
