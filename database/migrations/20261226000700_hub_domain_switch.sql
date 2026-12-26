CREATE TABLE `domain_switch` (
	`domain` varchar(32) NOT NULL,
	`mode` varchar(16) NOT NULL,
	`note` varchar(255),
	`changed_by` varchar(36),
	`changed_at` timestamp(3) NOT NULL DEFAULT (now()),
	CONSTRAINT `domain_switch_domain` PRIMARY KEY(`domain`)
);

INSERT INTO `domain_switch` (`domain`, `mode`) VALUES
	('luck', 'off'),
	('lazy', 'off'),
	('iidx', 'off'),
	('trip', 'off'),
	('rbms', 'off');
