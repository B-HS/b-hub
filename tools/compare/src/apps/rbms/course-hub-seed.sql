-- Courses, dans and builds for the cases about courses, in those of the new hub. The players are those of `play-seed.sql`.
INSERT INTO rbms_course_source (`id`, `kind`, `name`, `maker`, `page_url`, `file_url`, `retrieved_at`, `file_sha256`, `detail`) VALUES
    ('genoside-2018', 'bundled', 'GENOSIDE 2018 段位認定', 'GENOCIDE', 'https://nekokan.dyndns.info/~lobsak/genocide/grade.html', 'http://nekokan.dyndns.info/~lobsak/genoside/2018_course.zip', 1792713600000, 'c426719dcf13c279fe003fcd80258fd625c3b796e7c5adda21abec1655df65ca', '{"file_bytes":4084,"entry_name":"test.lr2crs","entry_sha256":"9d7981aeab8259d96349cc32237164ba1798344e6372cb6c7ee3bb83b417ffb7","entry_hash_prefix":"00000000002000000000000000005190","entry_type":2,"constraint_sources":[{"url":"https://miraiscarlet.github.io/bms/table/genocide_normal/header_normal.json","sha256":"0206d0358854f5133ec52720efa54824e55167db492f933c5483f4c0933096fd","retrieved_on":"2026-10-23"},{"url":"https://miraiscarlet.github.io/bms/table/genocide_insane/header_insane.json","sha256":"0b98df7687b1d64f07f8282ee3f02bbe43dfa235c6be2126581d3807fd27adaf","retrieved_on":"2026-10-23"}],"title_source":"https://www.bms-ir.org/new/course?hash= (chart titles only, for display)"}'),
    ('stella-st', 'table', 'Stella', 'maker', 'https://example.test/st', 'https://example.test/st/header.json', 1760000000000, 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', '{"data_url":"https://example.test/st/score.json","data_sha256":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}'),
    ('newer-source', 'newer', '새 종류', '', '', '', 0, '', NULL);

INSERT INTO rbms_course_group (`id`, `source_id`, `name`, `keys`, `position`) VALUES
    ('genoside-2018-sp', 'genoside-2018', 'GENOSIDE 2018 段位認定', 7, 0),
    ('genoside-2018-dp', 'genoside-2018', 'GENOSIDE 2018 DP段位認定', 14, 1),
    ('stella-st', 'stella-st', 'Stella', 7, 2),
    ('newer-group', 'newer-source', '새 묶음', 7, 9);

INSERT INTO rbms_course (`course_hash`, `name`, `lntype`, `constraint`, `trophy`, `extra`) VALUES
    ('ae8ddca1ddec7737a393eddbd3862d2be2e42bb7184365fbc4664efe280ed0d1', 'GENOSIDE 2018 段位認定 初段', 0, '["grade_mirror","gauge_lr2","ln"]', '[{"name":"bronzemedal","scorerate":0,"smissrate":7.5},{"name":"silvermedal","scorerate":70,"smissrate":5},{"name":"goldmedal","scorerate":85,"smissrate":2.5}]', NULL),
    ('34023a5a5e997d0ef2877fd7080992832fa0cd0eb86e266e9a6dfb3bf9bf41d1', 'GENOSIDE 2018 段位認定 二段', 0, '["grade_mirror","gauge_lr2","ln"]', '[{"name":"bronzemedal","scorerate":0,"smissrate":7.5},{"name":"silvermedal","scorerate":70,"smissrate":5},{"name":"goldmedal","scorerate":85,"smissrate":2.5}]', NULL),
    ('a6de020b904510596dbb78f2c398e2002cfe064a402589d603ae453809cf4ad9', 'GENOSIDE 2018 DP段位認定 初段', 0, '["grade_mirror","gauge_lr2","ln"]', '[{"name":"bronzemedal","scorerate":0,"smissrate":7.5},{"name":"silvermedal","scorerate":70,"smissrate":5},{"name":"goldmedal","scorerate":85,"smissrate":2.5}]', NULL),
    ('compare-stella-0', 'Stella Skill Simulator 4th st0', 0, '[]', '[]', NULL),
    ('compare-stella-hcn', 'Stella Skill Simulator 4th st1', 2, '["grade","hcn"]', '[{"name":"gold","scorerate":90.5,"smissrate":2}]', NULL),
    ('compare-training', 'STELLA技能訓練 test', 0, NULL, NULL, NULL),
    ('compare-unknown-dan', '새 체계', 0, '["LN"]', '[]', NULL),
    ('compare-stella-old', 'Stella Skill Simulator 3rd st0', 0, '[]', '[]', NULL),
    ('compare-newer', '새 출처', 0, '[]', '[]', NULL),
    ('compare-loose', '가져온 코스', 1, '["CLASS","made up"]', '[{"name":"a","scorerate":1,"smissrate":2.5}]', '{"b":1,"a":[1.5,null,{"x":"y"}]}');

INSERT INTO rbms_course_chart (`course_hash`, `position`, `chart_sha256`, `md5`, `title`) VALUES
    ('ae8ddca1ddec7737a393eddbd3862d2be2e42bb7184365fbc4664efe280ed0d1', 0, '', 'ae11930223a8f24e91633f1a7864e1eb', 'Agito'),
    ('ae8ddca1ddec7737a393eddbd3862d2be2e42bb7184365fbc4664efe280ed0d1', 1, '', 'cb661ee05c67990012bfd12703ba656c', 'Beat Cannon (KHTP Remix)'),
    ('ae8ddca1ddec7737a393eddbd3862d2be2e42bb7184365fbc4664efe280ed0d1', 2, '', '328dbf235f3b6cb2791e71bfb62951f8', 'ZetsueN (Radio Edit)'),
    ('ae8ddca1ddec7737a393eddbd3862d2be2e42bb7184365fbc4664efe280ed0d1', 3, '', '7c6ca04aa14d07b2c081f4dd35432844', 'Scaffold'),
    ('34023a5a5e997d0ef2877fd7080992832fa0cd0eb86e266e9a6dfb3bf9bf41d1', 0, '', '56528c5f77d140bebf5c3b7070471808', 'Reach to the sky'),
    ('34023a5a5e997d0ef2877fd7080992832fa0cd0eb86e266e9a6dfb3bf9bf41d1', 1, '', 'd3ed28d0958cd17a93635c6a5604d0aa', 'さいこ゛のたたかい / たひ゛のおわり'),
    ('34023a5a5e997d0ef2877fd7080992832fa0cd0eb86e266e9a6dfb3bf9bf41d1', 2, '', 'daab2e157ac86ff4374ffff00a129f85', 'Arithmetic of Sounds'),
    ('34023a5a5e997d0ef2877fd7080992832fa0cd0eb86e266e9a6dfb3bf9bf41d1', 3, '', 'a0aac381114f31691c16b864a401d926', 'Asteria'),
    ('a6de020b904510596dbb78f2c398e2002cfe064a402589d603ae453809cf4ad9', 0, '', '98fa5d9e8e9ddca1dc78ba15d231bd27', 'f.alive'),
    ('a6de020b904510596dbb78f2c398e2002cfe064a402589d603ae453809cf4ad9', 1, '', '9a25380cede7740b2f61d03dc5480daf', '◇スト'),
    ('a6de020b904510596dbb78f2c398e2002cfe064a402589d603ae453809cf4ad9', 2, '', '50a21694c6d36650104f07e5ecde5a31', 'Love''s Remainder'),
    ('a6de020b904510596dbb78f2c398e2002cfe064a402589d603ae453809cf4ad9', 3, '', '6c77ca5053489a4857ed4f6d53ff0bda', 'Grimheart'),
    ('compare-stella-0', 0, '', '11111111111111111111111111111111', 'St one'),
    ('compare-stella-0', 1, 'abababababababababababababababababababababababababababababababab', '', ''),
    ('compare-stella-hcn', 0, '', '22222222222222222222222222222222', 'St two'),
    ('compare-training', 0, '', '33333333333333333333333333333333', 'Training'),
    ('compare-unknown-dan', 0, '', '44444444444444444444444444444444', 'New'),
    ('compare-loose', 0, 'abababababababababababababababababababababababababababababababab', '', '');

INSERT INTO rbms_course_group_member (`group_id`, `course_hash`, `position`, `active`) VALUES
    ('genoside-2018-sp', 'ae8ddca1ddec7737a393eddbd3862d2be2e42bb7184365fbc4664efe280ed0d1', 0, 1),
    ('genoside-2018-sp', '34023a5a5e997d0ef2877fd7080992832fa0cd0eb86e266e9a6dfb3bf9bf41d1', 1, 1),
    ('genoside-2018-dp', 'a6de020b904510596dbb78f2c398e2002cfe064a402589d603ae453809cf4ad9', 0, 1),
    ('stella-st', 'compare-stella-0', 0, 1),
    ('stella-st', 'compare-stella-hcn', 1, 1),
    ('stella-st', 'compare-training', 2, 1),
    ('stella-st', 'compare-unknown-dan', 3, 1),
    ('stella-st', 'compare-stella-old', 0, 0),
    ('newer-group', 'compare-newer', 0, 1);

INSERT INTO rbms_dan_course (`course_hash`, `system`, `label`, `rank`) VALUES
    ('ae8ddca1ddec7737a393eddbd3862d2be2e42bb7184365fbc4664efe280ed0d1', 'genoside2018_sp', '初段', 1),
    ('34023a5a5e997d0ef2877fd7080992832fa0cd0eb86e266e9a6dfb3bf9bf41d1', 'genoside2018_sp', '二段', 2),
    ('a6de020b904510596dbb78f2c398e2002cfe064a402589d603ae453809cf4ad9', 'genoside2018_dp', '初段', 1),
    ('compare-stella-0', 'stella', 'st0', 0),
    ('compare-stella-hcn', 'stella', 'st1', 1),
    ('compare-unknown-dan', 'newer_system', 'x', 1),
    ('compare-stella-old', 'stella', 'st0', 0);

INSERT INTO rbms_client_build (`sha256`, `version`, `platform`, `trusted`) VALUES
    ('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', '1.0.0', 'macos', 1),
    ('bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', '0.0.1', 'macos', 0);

INSERT INTO rbms_chart (`sha256`, `md5`, `title`) VALUES
    ('abababababababababababababababababababababababababababababababab', 'abababababababababababababababab', '첫 곡');

INSERT INTO rbms_rival (`account_id`, `rival_account_id`) VALUES
    ('rbms-user-p1', 'rbms-user-p3');

INSERT INTO rbms_user_dan (`account_id`, `system`, `label`, `rank`, `course_hash`, `course_score_id`, `course_gauge`, `gauge`, `acquired_at`, `assisted`) VALUES
    ('rbms-user-owner', 'genoside2018_sp', '初段', 1, 'ae8ddca1ddec7737a393eddbd3862d2be2e42bb7184365fbc4664efe280ed0d1', 'cs_seed-1', 'LR2', 6, 1767225600000, 0),
    ('rbms-user-owner', 'genoside2018_sp', '二段', 2, '34023a5a5e997d0ef2877fd7080992832fa0cd0eb86e266e9a6dfb3bf9bf41d1', 'cs_seed-2', 'IIDX', 7, 1767225700000, 1),
    ('rbms-user-owner', 'genoside2018_sp', '二段', 2, '34023a5a5e997d0ef2877fd7080992832fa0cd0eb86e266e9a6dfb3bf9bf41d1', 'cs_seed-3', 'LR2', 6, 1767225800000, 0),
    ('rbms-user-owner', 'genoside2018_sp', '三段', 3, 'a-course-that-is-gone', 'cs_seed-4', 'BEATORAJA', 8, 1767225900000, 1),
    ('rbms-user-owner', 'stella', 'st0', 0, 'compare-stella-0', 'cs_seed-5', 'LR2', 6, 1767226000000, 1),
    ('rbms-user-owner', 'newer_system', 'x', 1, 'compare-unknown-dan', 'cs_seed-6', 'LR2', 6, 1767226100000, 0);

INSERT INTO rbms_user_dan_display (`account_id`, `system`, `label`, `assisted`) VALUES
    ('rbms-user-owner', 'satellite', NULL, 0),
    ('rbms-user-owner', 'genoside2018_dp', '初段', 0);
