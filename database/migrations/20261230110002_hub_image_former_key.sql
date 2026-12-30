-- Where a picture was before it moved. Posts and mails may still show it there.
ALTER TABLE `image_assets`
	ADD COLUMN `former_key` varchar(255),
	ADD CONSTRAINT `uq_image_assets_former_key` UNIQUE (`former_key`);
