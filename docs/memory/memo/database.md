# 메모의 표

작성: 2026-12-29. 상태: 설계안. 표 40개의 SQL 을 로컬의 MySQL 9.7.4 에서, 지금 hub 의 스키마를 복사한 DB 에 만들어 확인했다. 앞뒤 맥락은 [design.md](./design.md) 에 있다.

## 1. 공통

- 표는 만드는 PR 마다 나눠 넣는다. PR 의 번호는 `design.md` 15절이다. 첫 파일은 `<시각>_memo_create.sql` 이고, 나중 파일은 저장소의 규칙대로 문장 하나씩이다.
- `user.id` 를 가리키는 열은 `varchar(36)` 이고 콜레이션을 적지 않는다. 메모의 id 도 같은 모양이다.
- `user` 를 가리키는 외래 키마다 `database/checks/<시각>_memo_*.sql` 을 둔다.
- 시각은 모두 UTC 의 `timestamp(3)` 이다. 속성의 날짜만 `datetime(3)` 이다. 1970년 이전과 2038년 이후도 넣을 수 있어야 한다.
- 사용자가 지워지면 공간과 그 아래가 모두 지워진다. 저장된 파일은 남으므로 메모의 `UserCleanup` 을 만들어 R2 와 Google Drive 에서 지운다(H4). 지금 `UserCleanup` 이 있는 것은 iidx, trip, rbms 이고 드라이브에는 없다.

이름 앞의 `memo_` 는 trender 의 표와 같은 방식이다. 그래야 이관 도구와 시험이 앱을 이름으로 가른다.

## 2. 공간과 나무 (H1)

```sql
CREATE TABLE `memo_space` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`seq` bigint unsigned NOT NULL DEFAULT 0,
	`forgotten_seq` bigint unsigned NOT NULL DEFAULT 0,
	`settings` json NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_space_user_unique` (`user_id`),
	CONSTRAINT `memo_space_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_page` (
	`id` varchar(36) NOT NULL,
	`space_id` varchar(36) NOT NULL,
	`parent_id` varchar(36) DEFAULT NULL,
	`kind` enum('page','folder','smart_folder','database') NOT NULL,
	`system_name` enum('notes','quick_notes','math_notes','call_recordings','imported') DEFAULT NULL,
	`source_id` varchar(36) DEFAULT NULL,
	`item_number` int unsigned DEFAULT NULL,
	`is_template` boolean NOT NULL DEFAULT false,
	`position` varchar(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`title` varchar(1000) NOT NULL DEFAULT '',
	`icon` json DEFAULT NULL,
	`cover` json DEFAULT NULL,
	`style` json DEFAULT NULL,
	`filter` json DEFAULT NULL,
	`inherits_access` boolean NOT NULL DEFAULT true,
	`is_pinned` boolean NOT NULL DEFAULT false,
	`is_read_only` boolean NOT NULL DEFAULT false,
	`encryption` json DEFAULT NULL,
	`owner_id` varchar(36) DEFAULT NULL,
	`verification` json DEFAULT NULL,
	`origin` json DEFAULT NULL,
	`archived_at` timestamp(3) NULL DEFAULT NULL,
	`trashed_at` timestamp(3) NULL DEFAULT NULL,
	`trashed_by` varchar(36) DEFAULT NULL,
	`trash_root_id` varchar(36) DEFAULT NULL,
	`revision` int unsigned NOT NULL DEFAULT 1,
	`created_by` varchar(36) DEFAULT NULL,
	`updated_by` varchar(36) DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_page_system_unique` (`space_id`,`system_name`),
	UNIQUE KEY `memo_page_number_unique` (`source_id`,`item_number`),
	KEY `memo_page_tree_idx` (`space_id`,`parent_id`,`position`),
	KEY `memo_page_parent_idx` (`parent_id`),
	KEY `memo_page_source_idx` (`source_id`,`trashed_at`,`position`),
	KEY `memo_page_updated_idx` (`space_id`,`trashed_at`,`updated_at`),
	KEY `memo_page_trash_idx` (`trash_root_id`),
	CONSTRAINT `memo_page_space_fk` FOREIGN KEY (`space_id`) REFERENCES `memo_space` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_page_created_by_fk` FOREIGN KEY (`created_by`) REFERENCES `user` (`id`) ON DELETE SET NULL,
	CONSTRAINT `memo_page_updated_by_fk` FOREIGN KEY (`updated_by`) REFERENCES `user` (`id`) ON DELETE SET NULL,
	CONSTRAINT `memo_page_owner_fk` FOREIGN KEY (`owner_id`) REFERENCES `user` (`id`) ON DELETE SET NULL
);

CREATE TABLE `memo_change` (
	`space_id` varchar(36) NOT NULL,
	`entity` enum('page','document','tag','file','source','property','view','schedule','grant','thread','settings') NOT NULL,
	`entity_id` varchar(36) NOT NULL,
	`seq` bigint unsigned NOT NULL,
	`page_id` varchar(36) DEFAULT NULL,
	`is_deleted` boolean NOT NULL DEFAULT false,
	`changed_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`space_id`,`entity`,`entity_id`),
	UNIQUE KEY `memo_change_seq_unique` (`space_id`,`seq`),
	KEY `memo_change_deleted_idx` (`is_deleted`,`changed_at`),
	CONSTRAINT `memo_change_space_fk` FOREIGN KEY (`space_id`) REFERENCES `memo_space` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_mutation` (
	`user_id` varchar(36) NOT NULL,
	`id` varchar(36) NOT NULL,
	`response` json NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`user_id`,`id`),
	KEY `memo_mutation_created_idx` (`created_at`),
	CONSTRAINT `memo_mutation_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
```

- `memo_space.seq` 는 이 공간에서 바뀐 순서의 번호다. 바꾸는 트랜잭션이 이 행을 잠그고 올린다. 그래서 번호의 순서와 커밋의 순서가 같고, 커서로 받는 기기가 하나도 놓치지 않는다. 한 공간의 저장이 줄을 서지만 한 번에 몇 ms 다.
- `memo_space.forgotten_seq` 는 다른 사람이 볼 수 있는 것이 마지막으로 바뀐 번호다(H15). 이보다 앞을 본 공유받은 사람은 그 공간을 처음부터 다시 받는다. 주인의 동기화에는 쓰지 않는다.
- `memo_page.verification` 은 확인한 사람, 시각, 기한이다(`{ "until", "by", "at" }`). 찾는 데 쓰지 않아 열을 나누지 않는다.
- `memo_page.origin` 은 쓴 곳과 시각이다(`{ "at", "latitude", "longitude" }` 나 `{ "at", "placeId" }`). Apple 의 날씨와 주소는 저장하지 않는다. 공간의 주인에게만 보이고, 메모를 잠그면 비운다. 찾는 데 쓰지 않는다. 모양은 `api.md` 의 "쓴 곳과 시각" 에 있다.
- `memo_page.parent_id` 에는 외래 키가 없다. InnoDB 는 자기를 가리키는 연쇄 삭제를 15단에서 멈춘다. 하위까지 지우는 일은 hub 가 `trash_root_id` 로 한다.
- `memo_page.source_id` 에도 외래 키가 없다. 소스가 페이지에 딸리고 행이 소스에 딸려 서로를 가리키기 때문이다. 소스를 완전히 지울 때 hub 가 행을 먼저 지운다.
- `kind = 'database'` 인 페이지의 행은 `parent_id` 가 그 페이지이고 `source_id` 가 소스다. 사이드바의 나무는 `source_id IS NULL` 인 것만 읽는다.
- `system_name` 은 지우거나 이름을 바꿀 수 없는 폴더다. `NULL` 은 유일 제약에 걸리지 않으므로 공간마다 이름별로 하나만 생긴다.
- `position` 은 ASCII 이진 순서로 견준다. 라이브러리가 만드는 글자의 순서와 같아야 하기 때문이다.
- `icon`, `cover`, `style`, `filter`, `encryption` 은 화면이 통째로 읽고 쓰는 값이라 JSON 이다. 들어올 때 `garde` 로 모양을 검사한다. 그림 아이콘은 8 KiB 까지이고 `icon` 안에 내용째로 있다.
- `memo_change` 는 항목마다 한 행이다. 같은 페이지를 백 번 고쳐도 한 행의 `seq` 만 바뀐다.
- `memo_mutation` 은 같은 요청이 다시 왔을 때 줄 답이다. 30일이 지난 것은 새 버전을 남길 때 지운다.

## 3. 본문 (H2)

```sql
CREATE TABLE `memo_document` (
	`page_id` varchar(36) NOT NULL,
	`state` longblob NOT NULL,
	`schema_version` smallint unsigned NOT NULL,
	`revision` int unsigned NOT NULL DEFAULT 1,
	`size` int unsigned NOT NULL,
	`snippet` varchar(300) NOT NULL DEFAULT '',
	`projected_update_id` bigint unsigned NOT NULL DEFAULT 0,
	`projection_version` smallint unsigned NOT NULL DEFAULT 0,
	`digest` json DEFAULT NULL,
	PRIMARY KEY (`page_id`),
	CONSTRAINT `memo_document_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_document_update` (
	`id` bigint unsigned NOT NULL AUTO_INCREMENT,
	`page_id` varchar(36) NOT NULL,
	`mutation_id` varchar(36) NOT NULL,
	`content` mediumblob NOT NULL,
	`created_by` varchar(36) DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_document_update_mutation_unique` (`page_id`,`mutation_id`),
	CONSTRAINT `memo_document_update_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_document_update_user_fk` FOREIGN KEY (`created_by`) REFERENCES `user` (`id`) ON DELETE SET NULL
);

CREATE TABLE `memo_block` (
	`page_id` varchar(36) NOT NULL,
	`id` varchar(36) COLLATE utf8mb4_0900_bin NOT NULL,
	`parent_id` varchar(36) COLLATE utf8mb4_0900_bin DEFAULT NULL,
	`position` int unsigned NOT NULL,
	`type` varchar(40) NOT NULL,
	`text` mediumtext NOT NULL,
	`is_checked` boolean DEFAULT NULL,
	`props` json DEFAULT NULL,
	PRIMARY KEY (`page_id`,`id`),
	KEY `memo_block_order_idx` (`page_id`,`position`),
	KEY `memo_block_type_idx` (`type`,`is_checked`),
	CONSTRAINT `memo_block_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_link` (
	`id` bigint unsigned NOT NULL AUTO_INCREMENT,
	`page_id` varchar(36) NOT NULL,
	`block_id` varchar(36) COLLATE utf8mb4_0900_bin DEFAULT NULL,
	`kind` enum('page','block','synced','user','url') NOT NULL,
	`target_page_id` varchar(36) DEFAULT NULL,
	`target_block_id` varchar(36) DEFAULT NULL,
	`target_user_id` varchar(36) DEFAULT NULL,
	`url` text,
	`url_hash` char(64) CHARACTER SET ascii COLLATE ascii_bin DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `memo_link_page_idx` (`page_id`),
	KEY `memo_link_target_idx` (`target_page_id`,`kind`),
	KEY `memo_link_url_idx` (`url_hash`),
	KEY `memo_link_user_idx` (`target_user_id`),
	CONSTRAINT `memo_link_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_link_user_fk` FOREIGN KEY (`target_user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
```

- `memo_document.state` 는 합친 Yjs 상태, 잠긴 페이지에서는 암호문이다. 어느 쪽인지는 `memo_page.encryption` 이 정한다.
- `size` 는 상태와 아직 합치지 않은 조각을 더한 바이트다. 상태를 읽지 않고 한도를 견준다.
- `projected_update_id` 는 읽기용 블록이 어느 조각까지 담았는지다. 서버가 도중에 끝나도 이 값으로 이어 만든다. `projection_version` 은 읽는 방법의 버전이다. 새 표를 채우게 되면 올리고, 낮은 문서를 다시 읽는다.
- `snippet` 은 목록에 보일 글의 앞부분이다. 목록을 그릴 때 본문을 읽지 않게 한다.
- `digest` 는 할 일과 첨부의 수, 첫 그림이다. 글을 읽기용으로 풀 때 함께 세어 두므로 목록이 블록이나 첨부의 표를 읽지 않는다.
- `memo_document_update` 의 유일 제약이 두 번 보낸 조각을 막는다.
- `memo_block`, `memo_link` 는 원본에서 다시 만들 수 있다. 백업에서 빼도 된다.
- 블록의 id 는 문서에서 온 글자라 바이트로 견준다. 대소문자만 다른 두 id 가 한 행이 되지 않는다.
- `memo_link.target_page_id` 에는 외래 키가 없다. 링크의 대상이 지워져도 본문에는 링크가 남아 있고, 대상을 되살리면 다시 이어져야 한다.
- H2 는 `memo_block` 의 기본 키와 `memo_link` 의 페이지 링크만 만든다. 할 일을 찾는 열과 색인, `memo_link` 의 사용자와 주소는 쓰는 단계(H5, H16)에서 더한다.
- `url_hash` 는 "이 주소를 담은 빠른 메모" 를 찾는 색인이다. 주소에서 조각(`#`)과 추적용 값을 뺀 뒤 SHA-256 을 낸다.

## 4. 첨부 (H4)

```sql
CREATE TABLE `memo_file` (
	`id` varchar(36) NOT NULL,
	`space_id` varchar(36) NOT NULL,
	`asset_id` int NOT NULL,
	`file_hash` char(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`kind` enum('image','video','audio','pdf','scan','drawing','file') NOT NULL,
	`name` varchar(255) NOT NULL,
	`width` int unsigned DEFAULT NULL,
	`height` int unsigned DEFAULT NULL,
	`duration_ms` int unsigned DEFAULT NULL,
	`text` longtext,
	`transcript` json DEFAULT NULL,
	`detached_at` timestamp(3) NULL DEFAULT (now(3)),
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_file_asset_idx` (`asset_id`),
	KEY `memo_file_hash_idx` (`space_id`,`file_hash`),
	KEY `memo_file_created_idx` (`space_id`,`created_at`),
	KEY `memo_file_detached_idx` (`detached_at`),
	CONSTRAINT `memo_file_space_fk` FOREIGN KEY (`space_id`) REFERENCES `memo_space` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_file_page` (
	`file_id` varchar(36) NOT NULL,
	`page_id` varchar(36) NOT NULL,
	PRIMARY KEY (`file_id`,`page_id`),
	KEY `memo_file_page_page_idx` (`page_id`),
	CONSTRAINT `memo_file_page_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
```

- 파일의 실체는 `cloud_assets` 다. 다른 도메인의 표라 외래 키를 두지 않는다. 같은 내용은 `file_hash` 로 알아보고 한 번만 저장한다. 그 내용을 쓰는 마지막 `memo_file` 이 지워질 때 드라이브의 삭제를 부른다.
- `memo_file_page` 는 어느 본문이 그 파일을 쓰는지다. 본문에서 다시 만들 수 있다. 페이지를 복제하거나 그림을 다른 메모에 붙여 넣어도 `memo_file` 은 그대로고 이 표의 행만 늘어난다. 본문에는 다른 기기가 아직 준비하지 않은 첨부나 지운 첨부의 id 도 있을 수 있어서 `file_id` 에는 외래 키가 없다.
- `detached_at` 은 어느 본문에도 없게 된 시각이다. 올리기만 하고 쓰지 않은 파일은 만든 시각이다. 30일이 지난 것은 파일을 올리거나 휴지통을 비울 때 지운다.
- `transcript` 는 `[{ "startMs": 0, "endMs": 1200, "text": "..." }]` 다. 소리의 그 자리로 옮겨 가려면 시각이 있어야 한다.

## 5. 태그, 검색, 사용자마다의 상태 (H5)

```sql
CREATE TABLE `memo_tag` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`name` varchar(100) COLLATE utf8mb4_0900_as_ci NOT NULL,
	`color` varchar(20) DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_tag_name_unique` (`user_id`,`name`),
	CONSTRAINT `memo_tag_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_page_tag` (
	`page_id` varchar(36) NOT NULL,
	`tag_id` varchar(36) NOT NULL,
	PRIMARY KEY (`page_id`,`tag_id`),
	KEY `memo_page_tag_tag_idx` (`tag_id`),
	CONSTRAINT `memo_page_tag_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_page_tag_tag_fk` FOREIGN KEY (`tag_id`) REFERENCES `memo_tag` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_search` (
	`page_id` varchar(36) NOT NULL,
	`title` varchar(1000) NOT NULL,
	`body` longtext NOT NULL,
	`file_text` longtext NOT NULL,
	PRIMARY KEY (`page_id`),
	FULLTEXT KEY `memo_search_text_idx` (`title`,`body`,`file_text`) WITH PARSER ngram,
	CONSTRAINT `memo_search_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_page_state` (
	`user_id` varchar(36) NOT NULL,
	`page_id` varchar(36) NOT NULL,
	`favorite_position` varchar(64) CHARACTER SET ascii COLLATE ascii_bin DEFAULT NULL,
	`visited_at` timestamp(3) NULL DEFAULT NULL,
	`read_seq` bigint unsigned NOT NULL DEFAULT 0,
	`notify` enum('all','mentions','none') NOT NULL DEFAULT 'mentions',
	PRIMARY KEY (`user_id`,`page_id`),
	KEY `memo_page_state_visited_idx` (`user_id`,`visited_at`),
	KEY `memo_page_state_page_idx` (`page_id`),
	CONSTRAINT `memo_page_state_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_page_state_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
```

- 태그는 공간이 아니라 사용자의 것이다. 공유한 메모에서도 태그가 사람마다 따로인 macOS 메모와 같다.
- 태그의 이름은 `utf8mb4_0900_as_ci` 로 견준다. 대소문자는 같게, 악센트는 다르게 본다. 블로그의 태그(`20261226000300_hub_tag_names`)와 같은 규칙이다.
- 본문에서 태그가 빠지면 쓰는 메모가 없고 색도 없는 태그를 바로 지운다. 태그를 치는 동안 앞부분이 태그로 남지 않게 한다. 색을 정한 태그는 남아 다시 쓸 때 색이 그대로다.
- `memo_search` 는 잠긴 페이지에서 `body` 와 `file_text` 가 빈 글자다.
- `memo_page_state` 는 즐겨찾기, 마지막 방문, 읽은 곳, 알림의 정도다. 사람마다 다르고 페이지의 `revision` 을 바꾸지 않는다.

## 6. 편집 이력 (H6)

```sql
CREATE TABLE `memo_version` (
	`id` varchar(36) NOT NULL,
	`page_id` varchar(36) NOT NULL,
	`reason` enum('auto','manual','restore','import') NOT NULL,
	`name` varchar(100) DEFAULT NULL,
	`title` varchar(1000) NOT NULL,
	`state` longblob NOT NULL,
	`schema_version` smallint unsigned NOT NULL,
	`revision` int unsigned NOT NULL,
	`file_ids` json NOT NULL,
	`created_by` varchar(36) DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_version_page_idx` (`page_id`,`created_at`),
	KEY `memo_version_created_idx` (`created_at`),
	CONSTRAINT `memo_version_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_version_user_fk` FOREIGN KEY (`created_by`) REFERENCES `user` (`id`) ON DELETE SET NULL
);

CREATE TABLE `memo_activity` (
	`id` bigint unsigned NOT NULL AUTO_INCREMENT,
	`page_id` varchar(36) NOT NULL,
	`user_id` varchar(36) DEFAULT NULL,
	`source` enum('app','token','automation','restore','import') NOT NULL,
	`token_name` varchar(100) DEFAULT NULL,
	`kind` enum('created','edited','renamed','moved','values_changed','trashed','restored','archived','unarchived','locked','unlocked','version_restored','shared','published','unpublished') NOT NULL,
	`details` json DEFAULT NULL,
	`started_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`ended_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_activity_page_idx` (`page_id`,`id`),
	KEY `memo_activity_ended_idx` (`ended_at`),
	CONSTRAINT `memo_activity_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_activity_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE SET NULL
);
```

- `state` 는 그때의 문서 전체다. 조각으로 나누지 않아서 하나를 지워도 다른 버전에 영향이 없다. 대신 크기를 차지하므로 `design.md` 11절의 규칙으로 줄인다.
- `revision` 은 그때의 본문 번호다. 글과 제목이 마지막 버전과 같으면 새로 만들지 않는다. `schema_version` 은 그때 쓴 블록의 버전이다.
- `file_ids` 는 그때의 본문에 있던 첨부다. 여기에 있는 첨부는 본문에서 빠졌어도 정리하지 않는다.
- `property_values`(H7)는 데이터베이스의 행일 때 그때의 값이다. 값만 바뀌어도 새 버전이 된다. 되돌릴 때 그 사이에 없어진 속성과 선택지는 건너뛴다.
- `memo_activity` 는 누가, 언제, 무엇으로(앱, 토큰, 자동화), 무엇을 했는지다. 같은 사람이 같은 일을 10분 안에 다시 하면 새 행을 만들지 않고 `ended_at` 만 고친다. 글자마다 한 행이 생기지 않는다.
- `token_name` 은 그때의 토큰 이름을 베껴 둔 것이다. 토큰을 지워도 기록에 남는다. CLI 와 AI 에이전트가 고친 것을 사람이 고친 것과 가릴 수 있다.
- 웹훅은 이 표에 적힐 때 함께 만들어진다. 이력에 있는 것과 웹훅으로 나간 것이 어긋나지 않는다.

## 7. 데이터베이스 (H7)

```sql
CREATE TABLE `memo_source` (
	`id` varchar(36) NOT NULL,
	`database_id` varchar(36) NOT NULL,
	`title` varchar(255) NOT NULL DEFAULT '',
	`icon` json DEFAULT NULL,
	`description` text,
	`position` varchar(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`last_item_number` int unsigned NOT NULL DEFAULT 0,
	`settings` json DEFAULT NULL,
	`trashed_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_source_database_idx` (`database_id`,`position`),
	CONSTRAINT `memo_source_database_fk` FOREIGN KEY (`database_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_property` (
	`id` varchar(36) NOT NULL,
	`source_id` varchar(36) NOT NULL,
	`name` varchar(100) COLLATE utf8mb4_0900_as_ci NOT NULL,
	`type` enum('title','text','number','select','multi_select','status','date','person','files','checkbox','url','email','phone','relation','rollup','formula','unique_id','created_time','created_by','edited_time','edited_by','place','button','verification') NOT NULL,
	`config` json DEFAULT NULL,
	`description` varchar(500) DEFAULT NULL,
	`position` varchar(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`deleted_at` timestamp(3) NULL DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `memo_property_source_idx` (`source_id`,`deleted_at`,`position`),
	CONSTRAINT `memo_property_source_fk` FOREIGN KEY (`source_id`) REFERENCES `memo_source` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_option` (
	`id` varchar(36) NOT NULL,
	`property_id` varchar(36) NOT NULL,
	`name` varchar(100) COLLATE utf8mb4_0900_as_ci NOT NULL,
	`color` varchar(20) DEFAULT NULL,
	`description` varchar(255) DEFAULT NULL,
	`status_group` enum('todo','in_progress','complete') DEFAULT NULL,
	`position` varchar(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_option_name_unique` (`property_id`,`name`),
	CONSTRAINT `memo_option_property_fk` FOREIGN KEY (`property_id`) REFERENCES `memo_property` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_value` (
	`page_id` varchar(36) NOT NULL,
	`property_id` varchar(36) NOT NULL,
	`position` smallint unsigned NOT NULL DEFAULT 0,
	`text` mediumtext,
	`number` double DEFAULT NULL,
	`date_from` datetime(3) DEFAULT NULL,
	`date_to` datetime(3) DEFAULT NULL,
	`has_time` boolean NOT NULL DEFAULT false,
	`time_zone` varchar(64) DEFAULT NULL,
	`option_id` varchar(36) DEFAULT NULL,
	`target_page_id` varchar(36) DEFAULT NULL,
	`target_user_id` varchar(36) DEFAULT NULL,
	`file_id` varchar(36) DEFAULT NULL,
	`content` json DEFAULT NULL,
	PRIMARY KEY (`page_id`,`property_id`,`position`),
	KEY `memo_value_number_idx` (`property_id`,`number`),
	KEY `memo_value_date_idx` (`property_id`,`date_from`),
	KEY `memo_value_text_idx` (`property_id`,`text`(64)),
	KEY `memo_value_option_idx` (`option_id`),
	KEY `memo_value_target_idx` (`target_page_id`),
	KEY `memo_value_user_idx` (`target_user_id`),
	KEY `memo_value_file_idx` (`file_id`),
	CONSTRAINT `memo_value_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_value_property_fk` FOREIGN KEY (`property_id`) REFERENCES `memo_property` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_value_option_fk` FOREIGN KEY (`option_id`) REFERENCES `memo_option` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_value_target_fk` FOREIGN KEY (`target_page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_value_user_fk` FOREIGN KEY (`target_user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_value_file_fk` FOREIGN KEY (`file_id`) REFERENCES `memo_file` (`id`) ON DELETE CASCADE
);
```

- 속성의 이름을 유일하게 막지 않는다. 지운 속성(`deleted_at`)이 이름을 쥐고 있으면 같은 이름을 다시 만들 수 없다. 살아 있는 것끼리의 중복은 hub 가 소스의 행을 잠그고 확인한다.
- `memo_value` 의 열이 여럿인 것은 종류마다 색인으로 거르고 정렬하기 위해서다. 한 행은 자기 종류의 열만 채운다.

| 속성의 종류 | 쓰는 열 |
| --- | --- |
| 글자, URL, 이메일, 전화 | `text`. 꾸밈은 저장하지 않는다 |
| 숫자, 체크박스 | `number` (체크박스는 0과 1) |
| 날짜 | `date_from`, `date_to`, `has_time`, `time_zone`. 시각이 있으면 UTC, 없으면 그날의 0시다 |
| 선택, 다중 선택, 상태 | `option_id`. 여러 개면 `position` 마다 한 행 |
| 관계 | `target_page_id`. 여러 개면 `position` 마다 한 행. 거꾸로 보이는 속성은 저장하지 않는다 |
| 사람 | `target_user_id` |
| 파일 | `file_id`. 여러 개면 `position` 마다 한 행. 첨부가 쓰이는지 이 열로 안다 |
| 장소, 확인 | `content` |
| 날짜의 리마인더 | `content` |
| 수식, 롤업, 만든 시각, 만든 사람, 고친 시각, 고친 사람, 일련번호 | 저장하지 않는다. 읽을 때 계산하거나 `memo_page` 에서 읽는다 |

- 거꾸로 보이는 관계는 `memo_property.mirror_of` 에 원래 관계의 id 가 있다(H9). 원래 관계를 완전히 지우면 함께 없어진다.
- 제목은 `memo_page.title` 이다. `memo_value` 에 두지 않는다.
- `position` 은 여러 개인 값의 순서다. 0부터 채운다.
- 행이 소스를 떠나도 `memo_value` 는 지우지 않는다. 읽을 때 지금의 소스에 있는 속성의 값만 고른다. 그래서 잘못 옮긴 행을 되돌리면 값이 돌아온다.
- 소스를 지우면 행의 `trash_root_id` 에 소스의 id 를 적는다. 소스를 되살리면 그 행만 함께 돌아오고, 앞서 하나씩 지운 행은 휴지통에 남는다.
- `file_id`, `target_page_id` 는 외래 키로 이어져서 첨부나 페이지를 완전히 지우면 값도 없어진다.

## 8. 보기 (H8)

```sql
CREATE TABLE `memo_view` (
	`id` varchar(36) NOT NULL,
	`page_id` varchar(36) NOT NULL,
	`source_id` varchar(36) DEFAULT NULL,
	`block_id` varchar(36) DEFAULT NULL,
	`name` varchar(100) NOT NULL DEFAULT '',
	`icon` json DEFAULT NULL,
	`type` enum('table','board','list','gallery','calendar','timeline','feed','chart','map','form','dashboard') NOT NULL,
	`config` json NOT NULL,
	`position` varchar(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`revision` int unsigned NOT NULL DEFAULT 1,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_view_page_idx` (`page_id`,`block_id`,`position`),
	KEY `memo_view_source_idx` (`source_id`),
	CONSTRAINT `memo_view_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_view_source_fk` FOREIGN KEY (`source_id`) REFERENCES `memo_source` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_view_preference` (
	`user_id` varchar(36) NOT NULL,
	`view_id` varchar(36) NOT NULL,
	`config` json NOT NULL,
	PRIMARY KEY (`user_id`,`view_id`),
	KEY `memo_view_preference_view_idx` (`view_id`),
	CONSTRAINT `memo_view_preference_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_view_preference_view_fk` FOREIGN KEY (`view_id`) REFERENCES `memo_view` (`id`) ON DELETE CASCADE
);
```

- `page_id` 는 보기가 놓인 페이지, `block_id` 는 본문 안에 끼운 보기일 때의 블록이다. 데이터베이스 페이지의 보기는 `block_id` 가 없다.
- `source_id` 가 없는 것은 여러 소스를 담는 대시보드뿐이다. 대시보드 위의 보기는 `block_id` 에 대시보드의 `id` 를 가진다. 같은 페이지의 보기라서 따로 표를 두지 않는다.
- 차트, 지도, 양식, 대시보드는 `config` 의 `chart`, `map`, `form`, `dashboard` 에 있다. 표와 열을 새로 만들지 않는다.
- `place` 값은 `text` 에 이름을 두고 나머지를 `content` 에 둔다. `verification` 은 `target_user_id` 가 확인한 사람, `date_from` 이 확인한 때, `date_to` 가 기한이다.

## 9. 예약 (H12)

```sql
CREATE TABLE `memo_schedule` (
	`id` varchar(36) NOT NULL,
	`page_id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`kind` enum('reminder','template') NOT NULL,
	`alert` enum('notification','alarm') NOT NULL DEFAULT 'notification',
	`block_id` varchar(36) DEFAULT NULL,
	`property_id` varchar(36) DEFAULT NULL,
	`starts_at` timestamp(3) NOT NULL,
	`time_zone` varchar(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`is_local` boolean NOT NULL DEFAULT false,
	`rule` json DEFAULT NULL,
	`next_at` timestamp(3) NULL DEFAULT NULL,
	`last_run_at` timestamp(3) NULL DEFAULT NULL,
	PRIMARY KEY (`id`),
	KEY `memo_schedule_next_idx` (`next_at`),
	KEY `memo_schedule_page_idx` (`page_id`),
	KEY `memo_schedule_property_idx` (`property_id`),
	KEY `memo_schedule_user_idx` (`user_id`,`next_at`),
	CONSTRAINT `memo_schedule_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_schedule_property_fk` FOREIGN KEY (`property_id`) REFERENCES `memo_property` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_schedule_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
```

- 리마인더와 반복 템플릿이 함께 쓴다. 리마인더는 본문과 날짜 값에서 만들어지는 표라서 언제든 다시 만들 수 있다. 여기에만 있는 것은 미루거나 끝낸 결과인 `next_at` 이다.
- `starts_at` 은 처음 울리는 시각이고, `rule` 이 있으면 `time_zone` 의 시계로 되풀이한다. `is_local` 은 사용자의 시간대 설정을 따라 옮길 것이다. 시각이 없는 날의 리마인더가 그렇다.
- hub 안에서 도는 일 하나가 가장 가까운 `next_at` 까지 자고, 적어도 30초마다 한 번 본다. crontab 은 쓰지 않는다. 배포하는 동안 서버가 둘이어도 `next_at` 을 먼저 바꾼 쪽만 보낸다.
- 다음 시각과 받은 알림을 한 트랜잭션에서 남긴 뒤에 푸시를 보낸다. 그 사이에 서버가 끝나면 푸시만 놓치고 받은 알림에는 남는다. 반복 템플릿은 예약과 시각으로 행의 id 를 정하므로 다시 해도 하나다.
- `alert` 이 `alarm` 이면 기기가 무음에서도 울린다. 기기마다 되는 것이 달라 [features.md](./features.md) 6절에 적었다.
- 날짜 값의 리마인더는 `memo_value.content` 에 있다.

## 10. 알림 (H12)

```sql
CREATE TABLE `memo_notification` (
	`id` bigint unsigned NOT NULL AUTO_INCREMENT,
	`user_id` varchar(36) NOT NULL,
	`kind` enum('reminder','mention','comment','reply','reaction','invite','access_request','suggestion','assigned','automation','webhook','transfer') NOT NULL,
	`page_id` varchar(36) DEFAULT NULL,
	`schedule_id` varchar(36) DEFAULT NULL,
	`actor_id` varchar(36) DEFAULT NULL,
	`data` json DEFAULT NULL,
	`read_at` timestamp(3) NULL DEFAULT NULL,
	`archived_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_notification_user_idx` (`user_id`,`archived_at`,`id`),
	KEY `memo_notification_page_idx` (`page_id`),
	KEY `memo_notification_schedule_idx` (`schedule_id`),
	CONSTRAINT `memo_notification_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_notification_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_notification_schedule_fk` FOREIGN KEY (`schedule_id`) REFERENCES `memo_schedule` (`id`) ON DELETE SET NULL,
	CONSTRAINT `memo_notification_actor_fk` FOREIGN KEY (`actor_id`) REFERENCES `user` (`id`) ON DELETE SET NULL
);

CREATE TABLE `memo_device` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`platform` enum('web','ios','android','macos','windows') NOT NULL,
	`name` varchar(100) NOT NULL DEFAULT '',
	`endpoint_hash` char(64) CHARACTER SET ascii COLLATE ascii_bin DEFAULT NULL,
	`subscription` json DEFAULT NULL,
	`apns` json DEFAULT NULL,
	`armed_seq` bigint unsigned NOT NULL DEFAULT 0,
	`armed_until` timestamp(3) NULL DEFAULT NULL,
	`last_used_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_device_endpoint_unique` (`endpoint_hash`),
	KEY `memo_device_user_idx` (`user_id`,`last_used_at`),
	CONSTRAINT `memo_device_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
```

- `memo_device.subscription` 은 브라우저로 밀어 주는 알림의 주소와 열쇠, `apns` 는 iPhone 과 Mac 의 앱이 Apple 에서 받은 주소다. 한 기기에는 하나만 있고 어떤 답에도 넣지 않는다. `endpoint_hash` 는 있는 쪽의 해시라서, 같은 주소를 다른 기기가 쥐고 있으면 그 기기를 지운다.
- `armed_seq` 와 `armed_until` 은 기기가 알림을 스스로 걸어 둔 자리다. 이 번호까지의 예약을 이 시각까지 걸었다는 뜻이다. 서버는 그 안에 드는 것을 그 기기로 다시 보내지 않는다. 두 번 울리지 않게 한다.

## 11. 잠금 (H13)

```sql
CREATE TABLE `memo_key` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`derivation` json NOT NULL,
	`wrapped_key` varchar(100) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`recovery_key` varchar(100) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`hint` varchar(200) DEFAULT NULL,
	`revision` int unsigned NOT NULL DEFAULT 1,
	`retired_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_key_user_idx` (`user_id`,`retired_at`),
	CONSTRAINT `memo_key_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
```

- 지금의 열쇠는 `retired_at` 이 비어 있고 사용자마다 하나다. 공간의 행을 잠그고 바꾸므로 둘이 되지 않는다. 재설정하기 전에 잠근 메모는 물러난 열쇠를 쓴다. 여는 메모가 없는 물러난 열쇠는 다음 재설정에서 지운다.
- `wrapped_key` 와 `recovery_key` 는 같은 열쇠를 비밀번호와 복구 키로 감싼 것이다. 비밀번호의 해시도 두지 않는다.
- 잠긴 본문은 `memo_document.state` 에 암호문으로 있고 `schema_version` 과 `projection_version` 이 65535 다. 열쇠를 모르는 옛 서버도 이런 문서에는 조각을 더하지 않고 표를 다시 만들지 않는다. 페이지 열쇠는 `memo_page.encryption` 에 있다.

## 12. 가져오기와 내보내기 (H14)

표가 없다. 묶음 파일을 풀고 만드는 일은 화면이 하고, 어디까지 했는지도 기기가 기억한다. 가져온 페이지의 `created_at` 과 `updated_at` 은 원래의 시각이다.

## 13. 공유 (H15)

```sql
CREATE TABLE `memo_grant` (
	`page_id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`role` enum('none','viewer','commenter','content_editor','editor','manager') NOT NULL,
	`granted_by` varchar(36) DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`page_id`,`user_id`),
	KEY `memo_grant_user_idx` (`user_id`),
	KEY `memo_grant_by_idx` (`granted_by`),
	CONSTRAINT `memo_grant_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_grant_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_grant_by_fk` FOREIGN KEY (`granted_by`) REFERENCES `user` (`id`) ON DELETE SET NULL
);

CREATE TABLE `memo_invite` (
	`id` varchar(36) NOT NULL,
	`page_id` varchar(36) NOT NULL,
	`kind` enum('invite','request') NOT NULL,
	`email` varchar(255) COLLATE utf8mb4_0900_ai_ci DEFAULT NULL,
	`user_id` varchar(36) DEFAULT NULL,
	`role` enum('viewer','commenter','content_editor','editor','manager') NOT NULL,
	`message` varchar(500) DEFAULT NULL,
	`token_hash` char(64) CHARACTER SET ascii COLLATE ascii_bin DEFAULT NULL,
	`created_by` varchar(36) NOT NULL,
	`expires_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_invite_email_unique` (`page_id`,`email`),
	UNIQUE KEY `memo_invite_request_unique` (`page_id`,`user_id`),
	UNIQUE KEY `memo_invite_token_unique` (`token_hash`),
	KEY `memo_invite_email_idx` (`email`),
	KEY `memo_invite_user_idx` (`user_id`),
	KEY `memo_invite_created_by_idx` (`created_by`),
	CONSTRAINT `memo_invite_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_invite_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_invite_created_by_fk` FOREIGN KEY (`created_by`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
```

- `memo_grant` 에 주인은 없다. 공간의 `user_id` 가 주인이다. `none` 은 물려받은 권한을 막는다.
- 물려받기는 `memo_page.inherits_access` 다. 1단계에 만든 열이다.
- `memo_invite` 는 두 가지다. 초대(`invite`)는 `email` 이 있으면 한 사람의 것이고 없으면 링크다. 요청(`request`)은 `user_id` 가 부탁한 사람이고 페이지마다 하나다.
- `email` 은 소문자로 적는다. `user.email` 과 조인하지 않고 서버가 읽은 값을 넣어 견준다. 정렬 규칙이 달라도 되고 악센트만 다른 주소가 같다고 나오지 않는다.
- 초대 링크의 값은 해시만 저장한다. API 토큰과 같다.
- 끝난 초대는 같은 페이지에 다음 초대를 만들 때 지운다. 정기 작업은 없다.

## 14. 댓글 (H16)

```sql
CREATE TABLE `memo_thread` (
	`id` varchar(36) NOT NULL,
	`page_id` varchar(36) NOT NULL,
	`kind` enum('comment','suggestion') NOT NULL DEFAULT 'comment',
	`block_id` varchar(36) DEFAULT NULL,
	`property_id` varchar(36) DEFAULT NULL,
	`anchor` json DEFAULT NULL,
	`suggestion` json DEFAULT NULL,
	`outcome` enum('accepted','rejected') DEFAULT NULL,
	`resolved_at` timestamp(3) NULL DEFAULT NULL,
	`resolved_by` varchar(36) DEFAULT NULL,
	`created_by` varchar(36) DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_thread_page_idx` (`page_id`,`created_at`,`id`),
	KEY `memo_thread_resolved_by_idx` (`resolved_by`),
	KEY `memo_thread_created_by_idx` (`created_by`),
	CONSTRAINT `memo_thread_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_thread_resolved_by_fk` FOREIGN KEY (`resolved_by`) REFERENCES `user` (`id`) ON DELETE SET NULL,
	CONSTRAINT `memo_thread_created_by_fk` FOREIGN KEY (`created_by`) REFERENCES `user` (`id`) ON DELETE SET NULL
);

CREATE TABLE `memo_comment` (
	`id` varchar(36) NOT NULL,
	`thread_id` varchar(36) NOT NULL,
	`author_id` varchar(36) DEFAULT NULL,
	`text` text NOT NULL,
	`edited_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_comment_thread_idx` (`thread_id`,`created_at`,`id`),
	KEY `memo_comment_author_idx` (`author_id`),
	CONSTRAINT `memo_comment_thread_fk` FOREIGN KEY (`thread_id`) REFERENCES `memo_thread` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_comment_author_fk` FOREIGN KEY (`author_id`) REFERENCES `user` (`id`) ON DELETE SET NULL
);

CREATE TABLE `memo_reaction` (
	`comment_id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`emoji` varchar(64) COLLATE utf8mb4_bin NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`comment_id`,`user_id`,`emoji`),
	KEY `memo_reaction_user_idx` (`user_id`),
	CONSTRAINT `memo_reaction_comment_fk` FOREIGN KEY (`comment_id`) REFERENCES `memo_comment` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_reaction_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);

ALTER TABLE `memo_page_state` ADD COLUMN `notify` enum('all','replies','mentions','none') DEFAULT NULL;
```

- `anchor` 는 글자의 자리를 Yjs 의 상대 위치로 저장하고, 그때의 글자(`quote`)를 함께 둔다. 앞에 글이 들어와도 댓글이 제자리에 있다.
- `suggestion` 은 넣기, 지우기, 바꾸기의 내용과 제안할 때의 글(`before`)이다. 받아들이면 hub 가 본문에 적용한다. 대화의 id 를 쓰기의 id 로 써서 두 번 적용되지 않는다.
- `memo_comment.text` 는 마크다운이다. 부른 사람과 첨부는 글에서 읽는다. 첨부는 `memo_file_page` 에 넣어 페이지의 다른 첨부와 똑같이 보이고 지워진다.
- `memo_page_state.notify` 는 고르지 않았으면 `null` 이다. 이 열을 모르는 앞 버전의 서버도 그대로 동작한다.

본문에서 부른 사람은 읽기용 표에 있다(H16-2).

```sql
CREATE TABLE `memo_mention` (
	`page_id` varchar(36) NOT NULL,
	`block_id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	PRIMARY KEY (`page_id`,`block_id`,`user_id`),
	KEY `memo_mention_user_idx` (`user_id`),
	CONSTRAINT `memo_mention_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
```

- 글쓰기가 멈추면 본문에서 다시 만들고, 새로 생긴 줄의 사람에게 알린다. 그래서 같은 사람에게 두 번 알리지 않는다.
- `user_id` 는 `all`(모두)일 수 있어서 외래 키가 없다. 본문이 정본이고 이 표는 언제든 다시 만들 수 있다.

## 15. 페이지 배포 (H17)

```sql
CREATE TABLE `memo_publication` (
	`page_id` varchar(36) NOT NULL,
	`slug` varchar(80) CHARACTER SET ascii COLLATE ascii_general_ci NOT NULL,
	`audience` enum('anyone','signed_in') NOT NULL,
	`options` json NOT NULL,
	`expires_at` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`page_id`),
	UNIQUE KEY `memo_publication_slug_unique` (`slug`),
	CONSTRAINT `memo_publication_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
```

- 배포는 페이지에 한 행이다. 하위 페이지는 따로 적지 않고 읽을 때 나무를 따라간다. 하위를 옮기거나 지우면 바로 빠진다.
- `slug` 는 모든 사용자를 통틀어 하나다. 그만둔 주소는 행이 없어져 다른 사람이 쓸 수 있다.
```sql
CREATE TABLE `memo_page_view` (
	`page_id` varchar(36) NOT NULL,
	`day` date NOT NULL,
	`count` int unsigned NOT NULL,
	PRIMARY KEY (`page_id`,`day`),
	CONSTRAINT `memo_page_view_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);
```

- `memo_page_view` 는 배포한 페이지가 날마다 열린 수다. 열린 날에만 한 행이고, 누가 열었는지는 없다. 배포를 그만두어도 남아서 다시 배포하면 이어 센다.
- `options` 는 `{ "includesChildren", "isIndexed", "allowsDuplicate", "showsPath", "theme", "title", "description", "imageFileId" }` 다.

## 16. 웹훅 (H18)

```sql
CREATE TABLE `memo_webhook` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`name` varchar(100) NOT NULL,
	`url` varchar(2048) NOT NULL,
	`secret` text NOT NULL,
	`previous_secret` text DEFAULT NULL,
	`previous_secret_until` timestamp(3) NULL DEFAULT NULL,
	`events` json NOT NULL,
	`page_id` varchar(36) DEFAULT NULL,
	`is_active` boolean NOT NULL DEFAULT true,
	`failing_since` timestamp(3) NULL DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_webhook_user_idx` (`user_id`,`is_active`),
	KEY `memo_webhook_page_idx` (`page_id`),
	CONSTRAINT `memo_webhook_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_webhook_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_webhook_delivery` (
	`id` varchar(36) NOT NULL,
	`webhook_id` varchar(36) NOT NULL,
	`page_id` varchar(36) DEFAULT NULL,
	`event` varchar(50) NOT NULL,
	`payload` json NOT NULL,
	`status` enum('waiting','sending','delivered','failed') NOT NULL DEFAULT 'waiting',
	`attempts` tinyint unsigned NOT NULL DEFAULT 0,
	`next_at` timestamp(3) NULL DEFAULT (now(3)),
	`response_status` smallint unsigned DEFAULT NULL,
	`failure` varchar(255) DEFAULT NULL,
	`duration_ms` int unsigned DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_webhook_delivery_next_idx` (`next_at`),
	KEY `memo_webhook_delivery_page_idx` (`page_id`,`status`),
	KEY `memo_webhook_delivery_log_idx` (`webhook_id`,`created_at`),
	KEY `memo_webhook_delivery_created_idx` (`created_at`),
	CONSTRAINT `memo_webhook_delivery_webhook_fk` FOREIGN KEY (`webhook_id`) REFERENCES `memo_webhook` (`id`) ON DELETE CASCADE
);
```

- `secret` 은 hub 의 `Cipher` 로 암호화해 둔다. 보낼 때마다 서명해야 하므로 해시로는 안 된다. 만들 때와 바꿀 때 한 번만 보여 준다.
- `previous_secret` 은 비밀을 바꾼 뒤 24시간 동안 함께 서명하는 옛 값이다.
- `page_id` 가 있으면 그 페이지와 하위의 사건만 보낸다. 없으면 공간 전체다.
- `page_id` 는 아직 보내지 않은 `page.updated` 를 찾아 뒤의 변화를 더하는 데 쓴다. 지워진 페이지의 기록도 남아야 해서 외래 키가 없다.
- `next_at` 은 보낼 때다. 보내는 동안에는 2분 뒤로 해 두어, 서버가 도중에 끝나면 다른 서버가 다시 보낸다. 다 끝난 것은 `NULL` 이다.
- `memo_webhook_delivery.id` 가 `webhook-id` 머리글이다. 다시 보내도 같아서 받는 쪽이 두 번 온 것을 가린다. 30일 뒤에 지운다.

## 17. 버튼과 자동화 (H19)

```sql
CREATE TABLE `memo_automation` (
	`id` varchar(36) NOT NULL,
	`page_id` varchar(36) NOT NULL,
	`source_id` varchar(36) DEFAULT NULL,
	`view_id` varchar(36) DEFAULT NULL,
	`name` varchar(100) NOT NULL,
	`kind` enum('button','rows','time') NOT NULL,
	`cause` json NOT NULL,
	`actions` json NOT NULL,
	`is_active` boolean NOT NULL DEFAULT true,
	`failure` json DEFAULT NULL,
	`next_at` timestamp(3) NULL DEFAULT NULL,
	`last_run_at` timestamp(3) NULL DEFAULT NULL,
	`created_by` varchar(36) NOT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_automation_page_idx` (`page_id`),
	KEY `memo_automation_source_idx` (`source_id`,`kind`,`is_active`),
	KEY `memo_automation_view_idx` (`view_id`),
	KEY `memo_automation_next_idx` (`next_at`),
	KEY `memo_automation_user_idx` (`created_by`),
	CONSTRAINT `memo_automation_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_automation_source_fk` FOREIGN KEY (`source_id`) REFERENCES `memo_source` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_automation_view_fk` FOREIGN KEY (`view_id`) REFERENCES `memo_view` (`id`) ON DELETE CASCADE,
	CONSTRAINT `memo_automation_user_fk` FOREIGN KEY (`created_by`) REFERENCES `user` (`id`) ON DELETE CASCADE
);
```

- 버튼과 자동화가 표 하나를 쓴다. `cause` 는 API 의 `trigger` 다. `kind` 는 그 종류이고, 소스가 바뀔 때 볼 것만 빨리 찾게 한다.
- `page_id` 는 버튼이 있는 페이지이거나 데이터베이스다. 볼 수 있는지는 이 페이지로 정한다. 페이지, 소스, 보기를 완전히 지우면 함께 지워진다.
- 자동화는 `created_by` 의 권한으로 돈다. 내용을 고친 사람이 이 칸에 들어간다. 할 수 없는 일이 생기면 `is_active` 를 끄고 `failure` 에 이유를 남긴다.
- `next_at` 은 정한 때에 도는 것에만 있다. 서버 두 대가 함께 떠 있어도 먼저 다음 시각으로 바꾼 쪽만 한다. 새 정기 작업은 없다. 예약(9절)을 기다리는 것이 함께 기다린다.
- 웹훅 동작은 `memo_webhook` 을 고른다. 보내기, 서명, 다시 하기를 두 번 만들지 않는다.

## 18. 연결

```sql
CREATE TABLE memo_connection (
  id varchar(36) PRIMARY KEY,
  space_id varchar(36) NOT NULL,         -- 이은 사람의 공간
  page_id varchar(36) NOT NULL,          -- 남의 공간의 페이지일 수도 있다
  kind enum('event','mail','article','file','post') NOT NULL,
  target varchar(255) COLLATE utf8mb4_bin NOT NULL,
  occurrence_date date NULL,             -- 반복하는 일정의 한 회차
  reference varchar(500) NULL,           -- 원본의 번호가 바뀌어도 다시 찾을 이름. 메일의 Message-ID 다
  title varchar(1000) NOT NULL,          -- 이을 때의 이름
  created_at timestamp(3) NOT NULL
);
```

- 이은 사람의 공간에 둔다. 읽을 때 늘 `space_id` 로 거르므로 함께 보는 사람에게 새지 않는다. 사람이나 페이지를 지우면 함께 지워진다.
- `target` 에는 외래 키가 없다. 다른 도메인의 표를 고치지 않고, 원본이 지워져도 무엇이었는지 보이기 위해서다.
- 캘린더가 일정을 나누거나 날짜를 옮기면 그 일이 끝난 뒤에 연결을 옮긴다. 연결을 옮기지 못해도 일정은 그대로 고쳐진다.
- `target` 은 일정이면 `uid` 이고 나머지는 원본의 번호다.
- `reference` 는 메일이면 `Message-ID` 다. 메일함을 다시 받아 번호가 바뀌면 이것으로 찾아 `target` 을 고친다. 찾지 못하면 비워서 다시 찾지 않는다. 블로그의 글이면 마지막으로 보낸 뒤의 판이다. 그사이 블로그에서 고쳤는지 이것으로 안다.

## 19. 조각과 색인 (H22)

```sql
CREATE TABLE `memo_chunk` (
	`id` bigint unsigned NOT NULL AUTO_INCREMENT,
	`page_id` varchar(36) NOT NULL,
	`position` int unsigned NOT NULL,
	`block_id` varchar(36) DEFAULT NULL,
	`content` text NOT NULL,
	`content_hash` binary(32) NOT NULL,
	PRIMARY KEY (`id`),
	KEY `memo_chunk_page_idx` (`page_id`,`position`),
	FULLTEXT KEY `memo_chunk_content_idx` (`content`) WITH PARSER ngram,
	CONSTRAINT `memo_chunk_page_fk` FOREIGN KEY (`page_id`) REFERENCES `memo_page` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_embedding` (
	`chunk_id` bigint unsigned NOT NULL,
	`model` varchar(100) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`content_hash` binary(32) NOT NULL,
	`vector` varbinary(1024) NOT NULL,
	PRIMARY KEY (`chunk_id`,`model`),
	CONSTRAINT `memo_embedding_chunk_fk` FOREIGN KEY (`chunk_id`) REFERENCES `memo_chunk` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_index` (
	`space_id` varchar(36) NOT NULL,
	`indexer` enum('server','device') NOT NULL,
	`agreed_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`space_id`),
	KEY `memo_index_indexer_idx` (`indexer`),
	CONSTRAINT `memo_index_space_fk` FOREIGN KEY (`space_id`) REFERENCES `memo_space` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_index_model` (
	`role` enum('current','next') NOT NULL,
	`name` varchar(100) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
	`chosen_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`seen_at` timestamp(3) NULL DEFAULT NULL,
	PRIMARY KEY (`role`)
);
```

- `memo_chunk` 는 hub 가 읽기용 블록에서 만든다. 위에 있는 제목들을 앞에 붙이고 1,200자 안팎으로 나눈다. 원본에서 다시 만들 수 있다. 글이 그대로인 조각은 자리가 바뀌어도 행을 남겨 벡터를 다시 만들지 않는다.
- `content_hash` 는 페이지의 제목과 조각을 함께 센 것이다. 제목을 바꾸면 그 페이지의 조각을 모두 다시 색인한다.
- `memo_embedding` 은 RAG 서버나 사용자의 컴퓨터가 만들어 올린 벡터다. 1,024차원이고 차원마다 `int8` 하나라 한 조각에 1,024바이트다. 모델을 바꾸는 동안에는 한 조각에 옛것과 새것이 함께 있다.
- `memo_embedding` 의 `content_hash` 가 조각의 것과 다르면 옛 글의 벡터다. 찾을 때 빼고, 다시 만들라고 준다. 벡터가 비었으면 모델이 받지 못한 조각이다.
- `memo_index` 에 행이 없는 사용자는 색인하지 않는다. 끄면 행과 벡터를 지운다.
- `memo_index_model` 의 `current` 로 찾고, `next` 는 다 만들면 `current` 가 된다. 행이 없으면 `nlpai-lab/KURE-v1` 이다.
- 어느 서버가 어떤 조각을 맡았는지와 기다리는 질문은 메모리에만 둔다. hub 를 다시 켜면 조각을 다시 줄 뿐이다.
- MySQL 의 `VECTOR` 형을 쓰지 않는다. 거리를 재는 `DISTANCE()` 가 Community 판에 없다. hub 가 읽어서 직접 견준다.

## 20. 질문 (H23)

```sql
CREATE TABLE `memo_ask` (
	`id` varchar(36) NOT NULL,
	`user_id` varchar(36) NOT NULL,
	`title` varchar(255) DEFAULT NULL,
	`scope` json DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	`updated_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	KEY `memo_ask_user_idx` (`user_id`,`updated_at`),
	CONSTRAINT `memo_ask_user_fk` FOREIGN KEY (`user_id`) REFERENCES `user` (`id`) ON DELETE CASCADE
);

CREATE TABLE `memo_ask_message` (
	`id` varchar(36) NOT NULL,
	`ask_id` varchar(36) NOT NULL,
	`position` int unsigned NOT NULL,
	`role` enum('user','assistant') NOT NULL,
	`content` mediumtext NOT NULL,
	`sources` json DEFAULT NULL,
	`provider` varchar(20) DEFAULT NULL,
	`model_id` varchar(100) DEFAULT NULL,
	`input_tokens` int unsigned DEFAULT NULL,
	`output_tokens` int unsigned DEFAULT NULL,
	`used_vectors` boolean DEFAULT NULL,
	`coverage` enum('found','whole','cut') DEFAULT NULL,
	`created_at` timestamp(3) NOT NULL DEFAULT (now(3)),
	PRIMARY KEY (`id`),
	UNIQUE KEY `memo_ask_message_position_unique` (`ask_id`,`position`),
	CONSTRAINT `memo_ask_message_ask_fk` FOREIGN KEY (`ask_id`) REFERENCES `memo_ask` (`id`) ON DELETE CASCADE
);
```

- hub 의 `ai_sessions` 를 쓰지 않는다. 그 표의 제목은 관리 화면에 보이고 메일의 대화 목록에도 섞인다. 메모에 관한 질문은 메모의 내용과 같게 다룬다.
- `sources` 는 `[{ "number", "pageId", "blockId", "quote" }]` 다. 답이 번호를 단 것만 남긴다. 읽을 때 지금 볼 수 있는 페이지인지 다시 확인하고, 아니면 인용한 글을 뺀다.

## 21. 있는 표를 고치는 것 (H4)

| 표 | 바꾸는 것 | 이유 |
| --- | --- | --- |
| `cloud_assets` | `purpose enum('drive','memo') NOT NULL DEFAULT 'drive'` 를 더한다 | 드라이브의 화면에서 메모의 첨부를 가리기 위해서다 |
| `cloud_assets` | `uq_cloud_assets_user_hash` 를 `(user_id, purpose, file_hash)` 로 바꾼다 | 드라이브에 있는 사진을 메모에도 넣을 수 있어야 한다 |

- 바로 앞의 이미지로 되돌려도 동작한다. 열은 기본값이 있어 옛 코드가 그대로 쓸 수 있다. 옛 코드는 같은 해시를 찾을 때 메모의 파일을 고를 수 있지만, 메모의 첨부를 쓰는 화면이 아직 없어서 그런 파일이 없다. 화면이 나온 뒤에는 이 앞으로 되돌리지 않는다.
- 드라이브의 목록과 폴더, 종류마다의 크기에는 메모의 파일이 나오지 않는다. 용량의 합에는 넣는다. 관리 화면은 모두 보여 준다.

## 22. 확인한 결과

| 확인한 것 | 결과 |
| --- | --- |
| 표 40개 만들기 | 오류 없음. 외래 키의 형과 콜레이션이 `user`, `cloud_assets` 와 맞는다 |
| 같은 항목을 여러 번 바꾸기 | `memo_change` 는 한 행이고 `seq` 만 새것이다 |
| 사용자 지우기 | 공간, 페이지, 본문, 바뀐 기록이 모두 0 행이 된다 |

행 20,000개, 속성 4개, 값 80,000개, 검색 글 20,000개를 넣고 쟀다. 로컬 컨테이너에서 한 번씩 잰 값이라 운영의 값과 다르다.

| 조회 | 시간 |
| --- | --- |
| 상태와 날짜로 거르고 날짜로 정렬해 100개 | 99ms |
| 상태로 거른 개수 | 59ms |
| 드문 말 검색 | 2ms |
| 모든 메모에 있는 말 검색 | 135ms |
| 한 글자 검색(`LIKE`) | 74ms |

## 23. 앱의 버전 (H1-5)

```sql
CREATE TABLE `memo_app_build` (
	`platform` varchar(10) NOT NULL,
	`build` int unsigned NOT NULL,
	`version` varchar(30) NOT NULL,
	`file_key` varchar(255) NOT NULL,
	`file_name` varchar(100) NOT NULL,
	`size_bytes` bigint NOT NULL,
	`is_ready` boolean NOT NULL DEFAULT false,
	`created_at` datetime(3) NOT NULL,
	PRIMARY KEY (`platform`,`build`)
);
```

- 앱의 새 버전이 어디 있는지 적는다. 플랫폼마다 두 행까지만 남는다.
- `file_key` 는 짐작할 수 없는 키다. R2 는 키를 아는 사람 모두에게 파일을 주므로, 목록을 정해진 키의 파일로 두지 않고 여기에 둔다.
- `is_ready` 는 파일이 다 올라왔는지다. 거짓인 행은 어느 화면에도 나오지 않는다.
