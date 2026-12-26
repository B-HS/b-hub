-- The same players and tables in the new hub, two of whom are linked to users of the hub who are signed in to the pages.
INSERT INTO rbms_account (id, user_id, login_id, name, email, linked_at, created_at, updated_at) VALUES
    ('rbms-user-owner', 'compare-user-normal', 'owner', '주인', 'owner@example.test', '2026-01-01', '2026-01-01', '2026-01-01'),
    ('rbms-user-admin', 'compare-user-admin', 'admin', '관리자', 'admin@example.test', '2026-01-01', '2026-01-02', '2026-01-02'),
    ('rbms-user-p1', NULL, 'p1', '플레이어', 'p1@example.test', NULL, '2026-01-03', '2026-01-03');
INSERT INTO rbms_api_token (id, account_id, token_hash, label, created_at)
    SELECT CONCAT('rbms-token-', login_id), id, SHA2(CONCAT('rbms_compare-token-of-the-', login_id), 256), '게임', '2026-01-01' FROM rbms_account;
INSERT INTO session (id, token, user_id, expires_at, created_at, updated_at) VALUES
    ('hub-owner', 'hub-session-owner', 'compare-user-normal', '2036-01-01', NOW(), NOW()),
    ('hub-admin', 'hub-session-admin', 'compare-user-admin', '2036-01-01', NOW(), NOW());
INSERT INTO site_session (token_hash, site, user_id, hub_session_id, expires_at)
    SELECT SHA2(id, 256), 'rbms', user_id, id, expires_at FROM session WHERE id IN ('hub-owner', 'hub-admin');

-- Tables that lie beside the bundled one, and results on their charts. The copies are compressed like a server stores them.
INSERT INTO rbms_table_snapshot (table_id, header_url, data_url, header_sha256, data_sha256, header_gz, data_gz, entry_count, level_count, fetched_at, checked_at, last_outcome) VALUES
    ('stella-sl', 'https://stellabms.xyz/x/header.json', 'https://stellabms.xyz/x/score.json', '1e4aee97b7e9b0325cbf316fd3d5409e92fe4ac16f4ea48a4f2f6fb5be34d454', '2eeef4ec8b4c1fdfbf71d76115bed4e8b2fcf4e48eb137dc71cda6cb09ba4ee9', 0x1f8b0800000000000213ab56ca4bcc4d55b2520a4e2c49cdc9c92c4955d2512aaecc4dcacf010a16e7007929892589f1a545607e727e51aa5e56717e9e522d00b4b2bca03a000000, 0x1f8b08000000000002139dd84f8ad4401886f1ab0c590fd3f57e49aa5283087a0d11c99f0a0e74eb301d65403c8c6770e9c2fbb8f10a6618c121127df87a956e92e65934fd7b939fdfbebffa54dd4cd5759d2fabd3d456d755f8e7cbbaeab23abfedad8debb9ebf1b17c2cc787cbd6e3e5663996f5f8c7d72f1775be78363c5f3fecef969bf3b27efae2f0727dfbe1eee1ecb7cb727bbe3e1cfaab72df9f6e8fe56a29e7e550e7c733de4c37f3fcf8fde3fbd3a9bc7bb8febefa7cf93bb683b1692756b6aded3cb51dab4db036eed56a5b9b3cb589d54658dbeed5fef54b889edac86a5b58dbecd4e66d6ceb896d596c0363eb9dd86e1bdb78621b165bc358db894ddbd8da135bb35883b1da898ddb58f3c41a8b158c0d3bb1ed36569e58b1d8c06235efc436dbd8e0890d28d620622a3bb1f526d63c881943cc20629a7662b78699c730638619344ce39e0adb580f61c60833489806b865cc239831c10c0aa69e6e19f310668c30838429d32d631ec38c1966d0307574cb980731638819444c096e19f320660c31838829c22d631ec48c216614b1166e19f320660c3151c41ab865e4414c0c3151c46ab865e4414c0c3151c40c6e19791013434c1431c12d230f626288892216e09691c73031c3040d0b33dc32f2102646982061a1c02d238f606282090a1626ba65e4214c8c3041c2c248b78c3c86891926685818e89691073131c4a061a18753c64318130c021632dc311ebf185f50afd0c111e3c18bd905e90a092e188f5c0c2ee8568870be78d8626a51b45ab85d3c66c12787b0b481c3c5f5dc90dd17fc291dd2946c4e659ceaa999433f376598c6504acc73147d02e3b92b60fffe4f4a9b3e8dfd38c4665c638758ea9462ce635613524b278be7af1f953e612aa5b928cd31f7791aba6c362af6e3aaff9ce3eeb8da2ae541ea3f46bdfe05d1c912daf71a0000, 40, 13, 1767225600000, 1767312000000, 'saved'),
    ('stella-st', 'https://stellabms.xyz/x/header.json', 'https://stellabms.xyz/x/score.json', 'c7903f80c5a74edee9bbc5c6b07a2269069551cea1f657f7fc2990294313c33b', '5e31d44877fde6842bb415e637e04e6d3671739bd310eeb9a1fe29efeee8622d', 0x1f8b08000000000002137d8eb10ec2300c447fa5f25c5559c2c06f64ac2264da4a049c04d9ee5055fd771c3ab1e0ed9deeceb743c1bcc015822e44083dc896ef954c11359a51f1b6f297a7cacbf0945a4c9feaca62b971dc7f1bbaf04a445d487925d4ca9da8337f9ebd99c1fd3f0fb1551751c654b425a8344db9be1f9bf10e398930aa7df4fdb9e9a48b1bfc118f188f0f91de8ebbd4000000, 0x1f8b0800000000000213a5d95f6adb4010c7f1779f42e839c43b33ab5d6d2885f61aa514fdd92506bb0db15a02a587e9197aab9ea2718cd3a632727e337e92a595c417b4e8c3eac3aafabeaaaa7a33d63795bb3a6ceec6e671bb762ec692299690ba34f66d621e287483736349c195fa69f0feb6e3261cc61fff6ff3b7bc7dbed4b499b6f970f0f7af9f95abdef46f8fa3bafb69b39f0e07deaddf1f777dbd3f9c56df4ed3ddfe66bdeeaef343b7bbdbe6eb29efa7b57b1ef469dc94f2f77ec397dd2e7f7ebad443bdaa7e5cfddb432f7b7adfc5a11bfae08761943e648931a43424f22e36cb3d34ef21430fa97af8bf9e38462e313fc68cbeb8aef8dc8f83cb39a41268b987e73d6ce861558fbcec59fcf9e51e99f788a147543d1ee8b9f0bcf9798f37f478554f03f484e59e66ded3187a1a554f007ae2724f98f704434f50f544a0a75dee89f39e68e889aa9e16e849cb3dedbca735f4b4aa9e04f474cb3d69de930c3d49f73e7540507fe1857a4608642102298d4040d370a1e99c124c4cd0398118681a2f349d910259a8403a2b1082850ce3942c5a201d1708f142c17d6a0103e9c44000194e1316202a59cc403a3410a0062258a9646103e9dc40001c4ed315802a59e4403a3a106087d37405ac4a163c904e0f04f0813ccc55b2f8817480600010d4c062658b1f58e70706fc4001462b5bf8c0ca6506800f1461b7b269a141a70706f4402d2e57b6f081757c60800f9470b9b2c50facf303237ee870b9b20510ac03042380e861b9b20510ac030423801860b9b20510ac0304238018f1c5550b2058070846009161b9b20510ac0384208028b05cc50208d101420040b083e52a1640880e100200820996ab580021ca4f1500209861b98ae96385ce0f02f8810596ab58f8203a3e08c007f6b05cc5a207d1e941003d7083cb552c7c101d1f04e003075cae62f183e8fc20801f38e272150b204407080100c12d2c57b100425e0d88d5c73f02fb8b5be5200000, 40, 13, 1767225600001, 1767312000000, 'saved'),
    ('unknown', 'https://stellabms.xyz/x/header.json', 'https://stellabms.xyz/x/score.json', 'c53167c7a84336b17015cce9a4a83a5135c9b61636ad4595e46fa9e4c25994bb', '4f53cda18c2baa0c0354bb5f9a3ecbe5ed12ab4d8e11ba873c2f11161202b945', 0x1f8b0800000000000213ab56ca4bcc4d55b252f22fc9482d52d2512aaecc4dcacf010a54003929892589f1a545206e71727e51aa5e56717e9e522d00fc6018d835000000, 0x1f8b08000000000002138b8e050029bb4c0d02000000, 40, 13, 1767225600002, 1767312000000, 'saved');

INSERT INTO rbms_chart_blocklist (sha256, md5, source_id, source_label, path, added_by_account_id, created_at) VALUES
    ('1111111111111111111111111111111111111111111111111111111111111111', '8c32cc79d4e5d238b1d41513dab395b8', 'iidx-10-style', '열째', 'IIDX10/나 [SPA].bme', NULL, '2026-01-01'),
    ('2222222222222222222222222222222222222222222222222222222222222222', '22222222222222222222222222222222', 'iidx-9-style', '아홉째', 'IIDX9/가 v1.0 [DPA].bme', NULL, '2026-01-02 12:00:00'),
    ('3333333333333333333333333333333333333333333333333333333333333333', '33333333333333333333333333333333', 'iidx-9-style', '아홉째', 'IIDX9/a10', NULL, '2026-01-01'),
    ('4444444444444444444444444444444444444444444444444444444444444444', '44444444444444444444444444444444', 'iidx-9-style', '아홉째', 'IIDX9/a9.bms', NULL, '2026-01-01');

INSERT INTO rbms_chart (sha256, md5, title, artist, mode, notes) VALUES
    ('0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b', '0ff509c4af2533d1e7e458c8d5985c0b', '곡 0', '작곡가', 'BEAT_7K', 900),
    ('017903115130e5317148d594293c921e017903115130e5317148d594293c921e', '017903115130e5317148d594293c921e', '곡 1', '작곡가', 'BEAT_7K', 900),
    ('00f1ab5a4e5af6ea457bb2435eb5a01f00f1ab5a4e5af6ea457bb2435eb5a01f', '00f1ab5a4e5af6ea457bb2435eb5a01f', '곡 2', '작곡가', 'BEAT_7K', 900),
    ('3a503fb4e6605b82ed3ceafe760b5c853a503fb4e6605b82ed3ceafe760b5c85', '3a503fb4e6605b82ed3ceafe760b5c85', '곡 3', '작곡가', 'BEAT_7K', 900),
    ('0108ff92119d48e0ca0e2eae1f3dffbf0108ff92119d48e0ca0e2eae1f3dffbf', '0108ff92119d48e0ca0e2eae1f3dffbf', '곡 4', '작곡가', 'BEAT_7K', 900),
    ('0297acfbb8be061caef1f327c0ea43160297acfbb8be061caef1f327c0ea4316', '0297acfbb8be061caef1f327c0ea4316', '곡 5', '작곡가', 'BEAT_7K', 900),
    ('0000000000000000000000000000000500000000000000000000000000000005', '00000000000000000000000000000005', '곡 6', '작곡가', 'BEAT_7K', 900),
    ('0000000000000000000000000000000600000000000000000000000000000006', '00000000000000000000000000000006', '곡 7', '작곡가', 'BEAT_7K', 900);

INSERT INTO rbms_score (id, account_id, chart_sha256, chart_md5, mode, clear, ex_score, max_ex_score, notes, minbp, max_combo, scratch_auto, ranked, played_at, created_at) VALUES
    ('sc_table-0', 'rbms-user-owner', '0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b', '0ff509c4af2533d1e7e458c8d5985c0b', 'BEAT_7K', 6, 1600, 1800, 900, 10, 500, 0, 1, 1767225600000, '2026-01-01 00:00:00'),
    ('sc_table-1', 'rbms-user-owner', '0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b', '0ff509c4af2533d1e7e458c8d5985c0b', 'BEAT_7K', 4, 1700, 1800, 900, 30, 501, 0, 1, 1767225601000, '2026-01-01 00:00:01'),
    ('sc_table-2', 'rbms-user-owner', '0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b', '0ff509c4af2533d1e7e458c8d5985c0b', 'BEAT_7K', 3, 1500, 1800, 900, 2, 502, 1, 1, 1767225602000, '2026-01-01 00:00:02'),
    ('sc_table-3', 'rbms-user-owner', '017903115130e5317148d594293c921e017903115130e5317148d594293c921e', '017903115130e5317148d594293c921e', 'BEAT_7K', 4, 1400, 1800, 900, 10, 503, 0, 1, 1767225603000, '2026-01-01 00:00:03'),
    ('sc_table-4', 'rbms-user-owner', '00f1ab5a4e5af6ea457bb2435eb5a01f00f1ab5a4e5af6ea457bb2435eb5a01f', '00f1ab5a4e5af6ea457bb2435eb5a01f', 'BEAT_7K', 3, 1234, 1800, 900, 0, 504, 1, 1, 1767225604000, '2026-01-01 00:00:04'),
    ('sc_table-5', 'rbms-user-owner', '3a503fb4e6605b82ed3ceafe760b5c853a503fb4e6605b82ed3ceafe760b5c85', '3a503fb4e6605b82ed3ceafe760b5c85', 'BEAT_7K', 1, 300, 1800, 900, 400, 505, 0, 1, 1767225605000, '2026-01-01 00:00:05'),
    ('sc_table-6', 'rbms-user-owner', '0108ff92119d48e0ca0e2eae1f3dffbf0108ff92119d48e0ca0e2eae1f3dffbf', '0108ff92119d48e0ca0e2eae1f3dffbf', 'BEAT_7K', 10, 1800, 1800, 900, 0, 506, 0, 1, 1767225606000, '2026-01-01 00:00:06'),
    ('sc_table-7', 'rbms-user-owner', '0297acfbb8be061caef1f327c0ea43160297acfbb8be061caef1f327c0ea4316', '0297acfbb8be061caef1f327c0ea4316', 'BEAT_7K', 4, 1400, 1800, 900, 5, 507, 0, 1, 1767225607000, '2026-01-01 00:00:07'),
    ('sc_table-8', 'rbms-user-owner', '0000000000000000000000000000000500000000000000000000000000000005', '00000000000000000000000000000005', 'BEAT_7K', 7, 1555, 1800, 900, 8, 508, 0, 1, 1767225608000, '2026-01-01 00:00:08'),
    ('sc_table-9', 'rbms-user-owner', '0000000000000000000000000000000600000000000000000000000000000006', '00000000000000000000000000000006', 'BEAT_7K', 3, 1333, 1800, 900, 8, 509, 1, 1, 1767225609000, '2026-01-01 00:00:09'),
    ('sc_table-10', 'rbms-user-p1', '0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b', '0ff509c4af2533d1e7e458c8d5985c0b', 'BEAT_7K', 3, 1400, 1800, 900, 10, 510, 1, 1, 1767225610000, '2026-01-01 00:00:10'),
    ('sc_table-11', 'rbms-user-p1', '00f1ab5a4e5af6ea457bb2435eb5a01f00f1ab5a4e5af6ea457bb2435eb5a01f', '00f1ab5a4e5af6ea457bb2435eb5a01f', 'BEAT_7K', 5, 1111, 1800, 900, 40, 511, 0, 1, 1767225611000, '2026-01-01 00:00:11'),
    ('sc_table-12', 'rbms-user-p1', '0108ff92119d48e0ca0e2eae1f3dffbf0108ff92119d48e0ca0e2eae1f3dffbf', '0108ff92119d48e0ca0e2eae1f3dffbf', 'BEAT_7K', 2, 100, 1800, 900, 40, 512, 0, 1, 1767225612000, '2026-01-01 00:00:12'),
    ('sc_table-unranked', 'rbms-user-owner', '017903115130e5317148d594293c921e017903115130e5317148d594293c921e', '017903115130e5317148d594293c921e', 'BEAT_7K', 10, 1800, 1800, 900, 0, 900, 0, 0, 1767229200000, '2026-01-02');

INSERT INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, assist_grade, ex_score, minbp, max_combo, scratch_auto, updated_at) VALUES
    ('0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b', 'rbms-user-owner', 'sc_table-0', 6, 0, 1600, 10, 500, 0, '2026-01-01 00:00:00'),
    ('0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b', 'rbms-user-owner', 'sc_table-2', 3, 3, 1500, 2, 502, 1, '2026-01-01 00:00:02'),
    ('017903115130e5317148d594293c921e017903115130e5317148d594293c921e', 'rbms-user-owner', 'sc_table-3', 4, 0, 1400, 10, 503, 0, '2026-01-01 00:00:03'),
    ('00f1ab5a4e5af6ea457bb2435eb5a01f00f1ab5a4e5af6ea457bb2435eb5a01f', 'rbms-user-owner', 'sc_table-4', 3, 0, 1234, 0, 504, 1, '2026-01-01 00:00:04'),
    ('3a503fb4e6605b82ed3ceafe760b5c853a503fb4e6605b82ed3ceafe760b5c85', 'rbms-user-owner', 'sc_table-5', 1, 0, 300, 400, 505, 0, '2026-01-01 00:00:05'),
    ('0108ff92119d48e0ca0e2eae1f3dffbf0108ff92119d48e0ca0e2eae1f3dffbf', 'rbms-user-owner', 'sc_table-6', 10, 0, 1800, 0, 506, 0, '2026-01-01 00:00:06'),
    ('0297acfbb8be061caef1f327c0ea43160297acfbb8be061caef1f327c0ea4316', 'rbms-user-owner', 'sc_table-7', 4, 0, 1400, 5, 507, 0, '2026-01-01 00:00:07'),
    ('0000000000000000000000000000000500000000000000000000000000000005', 'rbms-user-owner', 'sc_table-8', 7, 0, 1555, 8, 508, 0, '2026-01-01 00:00:08'),
    ('0000000000000000000000000000000600000000000000000000000000000006', 'rbms-user-owner', 'sc_table-9', 3, 4, 1333, 8, 509, 1, '2026-01-01 00:00:09'),
    ('0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b', 'rbms-user-p1', 'sc_table-10', 3, 1, 1400, 10, 510, 1, '2026-01-01 00:00:10'),
    ('00f1ab5a4e5af6ea457bb2435eb5a01f00f1ab5a4e5af6ea457bb2435eb5a01f', 'rbms-user-p1', 'sc_table-11', 5, 0, 1111, 40, 511, 0, '2026-01-01 00:00:11'),
    ('0108ff92119d48e0ca0e2eae1f3dffbf0108ff92119d48e0ca0e2eae1f3dffbf', 'rbms-user-p1', 'sc_table-12', 2, 0, 100, 40, 512, 0, '2026-01-01 00:00:12');

INSERT INTO rbms_course (course_hash, name, lntype, `constraint`, trophy, extra) VALUES
    ('course-a', '코스', 1, '["grade"]', '[{"name": "gold", "scorerate": 80.0, "smissrate": 1.5}]', '{"zeta": 1.0, "a": null}'),
    ('course-b', '빈 코스', 0, NULL, NULL, NULL);
INSERT INTO rbms_course_chart (course_hash, position, chart_sha256, md5) VALUES
    ('course-a', 1, '0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b', ''),
    ('course-a', 0, '', 'cccccccccccccccccccccccccccccccc'),
    ('course-a', 2, 'dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd', '');

INSERT INTO rbms_difficulty_table (id, name, url, extra) VALUES
    ('registered', '등록한 표', 'https://a.example.test', '{"bb": 2.0, "a": [1, 1.5]}'),
    ('other', '', NULL, NULL);
INSERT INTO rbms_table_folder (id, table_id, name, position) VALUES
    ('registered#1', 'registered', '둘째', 1),
    ('registered#0', 'registered', '첫째', 0);
INSERT INTO rbms_table_chart (folder_id, chart_sha256) VALUES
    ('registered#0', '017903115130e5317148d594293c921e017903115130e5317148d594293c921e'),
    ('registered#0', '0ff509c4af2533d1e7e458c8d5985c0b0ff509c4af2533d1e7e458c8d5985c0b'),
    ('registered#0', 'eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee');
INSERT INTO rbms_table_course (table_id, course_hash) VALUES
    ('registered', 'course-b'), ('registered', 'course-a'), ('registered', 'course-unknown'), ('other', 'course-b');
