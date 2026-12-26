SELECT CONCAT('identifier 가 255자를 넘는 verification 행: ', `id`)
FROM `verification` WHERE CHAR_LENGTH(`identifier`) > 255;
