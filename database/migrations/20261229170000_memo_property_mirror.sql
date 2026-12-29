ALTER TABLE `memo_property`
	ADD COLUMN `mirror_of` varchar(36) DEFAULT NULL,
	ADD KEY `memo_property_mirror_idx` (`mirror_of`),
	ADD CONSTRAINT `memo_property_mirror_fk` FOREIGN KEY (`mirror_of`) REFERENCES `memo_property` (`id`) ON DELETE CASCADE;
