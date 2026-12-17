# DB 스키마 전수 레퍼런스

> 기준: 2026-12-16 (feat/blog-redesign-api @ `posts` 발행 시각 · 리비전 · `description` longtext, `post_drafts` · `site_tools` 추가. 이전 2026-12-13 `mail_accounts.sort_order`) 코드 검증. 다루는 코드: `db/schema.ts`, `db/index.ts`, `drizzle.config.ts`, `compose/*`, `service/shared/api-token.ts`, `service/domain/weather/weather-api-key.ts`, `service/domain/logs/device-key.ts`, `middleware/request-logger.ts`, `service/shared/auth-provider.ts`, `page/admin/db.ts`, `.gitignore`

## 개요

- 스키마는 단일 파일 `db/schema.ts`(`drizzle-orm/mysql-core`)에 정의된다. 물리 테이블 **총 53개**. (그 외 metrics 도메인은 MySQL 밖 **MongoDB 컬렉션 2개**를 별도로 쓴다 — 아래 [metrics](#metrics-1) 섹션 하단 참조)
- 클라이언트는 `db/index.ts` 의 `getDb()` 싱글톤 — `mysql2` 풀(`connectionLimit: 20`, `queueLimit: 0`, `uri: DATABASE_URL`) 위에 `drizzle(pool, { schema, mode: 'default' })`. `Database = ReturnType<typeof getDb>`, `closeDb()` 로 풀 종료.
- Drizzle 쿼리는 계층 규칙상 `compose/*`(ServiceDb 인라인 구현)에 둔다. 예외적으로 직접 접근하는 파일: `service/shared/api-token.ts`, `service/domain/weather/weather-api-key.ts`, `service/domain/logs/device-key.ts`, `middleware/request-logger.ts`, 그리고 어드민 읽기 계층 `page/admin/db.ts`. `user`/`session`/`account`/`verification` 은 better-auth(`service/shared/auth-provider.ts` 의 `drizzleAdapter` + `admin` 플러그인)가 관리한다.
- 이 문서는 테이블 인벤토리(물리명·export·컬럼수·인덱스·관계·사용처)만 다룬다. 도메인 로직/엔드포인트는 [../domains/](../domains/), 아키텍처·명령은 [../architecture.md](../architecture.md), 불변 규칙은 [../memory/stack-and-invariants.md](../memory/stack-and-invariants.md) 참조.

## 공통 규칙

### 물리명 ↔ TS 필드 네이밍

- **신규 계열**(better-auth, mail, spotify, calendar, drive, logs, weather, resume, `image_assets`)은 물리 컬럼 **snake_case** ↔ TS 필드 **camelCase**. 예: `r2_key`→`r2Key`, `user_id`→`userId`, `size_bytes`→`sizeBytes`.
- **레거시 블로그 계열**(`posts`, `comments`, `tags`, `categories`, `post_tags`, `images`, `messages`, `message_images`, `message_likes`, `message_bookmarks`, `follows`)은 **물리 컬럼명 자체가 camelCase** 라 TS 필드와 동일하다. 예: `posts.postId`(물리 `postId`), `posts.isPublished`(물리 `isPublished`), `images.fileName`(물리 `fileName`). 단 `created_at`/`updated_at`/`deleted_at` 만 snake_case.
- 같은 블로그 클러스터라도 `image_assets` 는 예외적으로 snake_case(`r2_key`, `mime_type`, `uploaded_by`)를 쓴다.

### 타입 유도

- 셀렉트/인서트 타입은 손으로 적지 않고 `typeof X.$inferSelect` / `$inferInsert` 로 유도한다. 스키마 하단에서 필요분을 export(예: `User`, `Post`, `Comment`, `MailMessage`, `CalendarEvent`, `LogEvent`, `CloudAsset` 등, insert 계열은 `New*`). 전체 목록은 `db/schema.ts` 하단 참조.

### 컬럼 타입·기본값 관례

- **시각 컬럼**: 대부분 `timestamp(col, { fsp: 3 })` + `.defaultNow().notNull()`, `updatedAt` 은 추가로 `.$onUpdate(() => new Date())`. 레거시 블로그 계열과 `calendar_event.dtstart/dtend/dtstamp`·`calendar_subscription.last_accessed_at` 은 `datetime`(기본값 없음 — 앱이 값 설정). `weather_current`/`weather_ultra`/`weather_short`/`weather_api_log` 는 `timestamp`(fsp 없음), `log_events.occurred_at/resolved_at` 과 `metrics_token.expires_at` 은 `datetime({ fsp: 3 })`.
- **PK 타입**: better-auth 4테이블·`image_assets`·`messages`·calendar 4테이블·`drive_folders`·`ai_sessions` 는 `varchar(36)`(UUID). 대부분의 도메인 테이블은 `int().autoincrement()`. `log_events`·`ai_messages` 는 `bigint({ mode: 'number' }).autoincrement()`. 순수 조인 테이블(`post_tags`, `message_images`, `message_likes`, `message_bookmarks`, `follows`)은 PK 없이 조합 unique 만 둔다.
- **특수 타입**: `json().$type<...>()`(mail 주소 4컬럼, `calendar_event.rrule/exdate/categories`, `log_events.details`, `ai_models.metadata`, `ai_sessions.prompt_ids`), 타입 미지정 plain `json()`(`resumes.data`), `mysqlEnum`(`calendar_event.status`/`transp`), `longtext`(`mail_messages.body_html/body_text`, `ai_messages.content`, `posts.description`, `post_drafts.description`), `customType` 정의 `mediumblob`(`cloud_assets.thumbnail_blob`), `bigint({ mode: 'number' })`(`user.storage_quota_bytes`, `cloud_assets.size_bytes`, `log_events.id`, `ai_messages.id`, `ai_attachments.message_id`), `tinyint`(`calendar_event.priority`/`sequence`), `smallint`(`log_events.severity`/`retry_count`).

### 관계(FK) 관례

- FK 는 `.references(() => X.y, { onDelete })` 로 선언. `onDelete` 는 사용자·소유 계층 자식이면 `cascade`(예: `*.user_id → user.id`, `mail_accounts→folders→messages→attachments`), nullable 참조/로그면 `set null`(`weather_api_log.key_id/user_id`, `image_assets.uploaded_by`, `calendar_event.group_id`, `ai_sessions.provider_id`).
- **DB 제약 없는 소프트 참조**(컬럼만 존재, `.references` 없음): `messages.replyToId`/`retweetOfId`(self), `mail_folders.parentId`(self), `mail_sync_logs.folderId`, `mail_sync_sessions.folderId`, `drive_folders.parentId`(self), `cloud_assets.folderId`(→`drive_folders`), `mail_accounts.betterAuthAccountId`·`spotify_accounts.betterAuthAccountId`(→ better-auth `account.id`), `ai_attachments.messageId`(→`ai_messages.id`).

## 마이그레이션 없음 — `db:push` 워크플로

- **마이그레이션 파일이 없다.** 스키마 변경은 `db/schema.ts` 수정 → `bun run db:push`(= `drizzle-kit push`)로 실 DB 에 직접 반영한다.
- `drizzle.config.ts`: `schema: './db/schema.ts'`, `out: './drizzle'`, `dialect: 'mysql'`, `dbCredentials.url: DATABASE_URL`.
- `out` 디렉터리 `drizzle/` 와 `drizzle-kit generate` 산출물은 `.gitignore` 됨(로컬 DDL 확인용). `db:studio`(`drizzle-kit studio`)로 브라우징 가능.
- 절차 상세: [../guidelines/db-schema-change.md](../guidelines/db-schema-change.md). db:push 규칙은 [../memory/stack-and-invariants.md](../memory/stack-and-invariants.md), 명령 표는 [../architecture.md](../architecture.md).

### 2026-09-07 프로덕션 반영 이력 (전수 감사 수정 배치)

전수 감사 수정 배치에서 `db/schema.ts` 에 추가·삭제된 제약·인덱스는 **2026-09-07 에 전부 프로덕션 DB 에 반영됐다**(`bun run db:push` 재실행 시 "No changes detected" 확인). 아래는 그 내역이며, 스키마와 DB 가 어긋나면 [../bug/2026-09-07-mail-sync-account-remote-index.md](../bug/2026-09-07-mail-sync-account-remote-index.md) 의 인덱스 소실 사례처럼 접근 경로가 사라졌는지부터 확인한다.

| 테이블 | 변경 | 도입 배치 | 상태·주의 |
|--------|------|-----------|-----------|
| `mail_messages` | unique(`account_id`, `folder_id`, `remote_message_id`) — 제약명 `uq_mail_messages_account_remote` 유지 | 1차(D-05) | 반영 완료 |
| `mail_messages` | index `idx_mail_messages_account_remote`(`account_id`, `remote_message_id`) | 2026-09-07 배포 후 수정 | 반영 완료. 1차 unique 변경으로 사라진 Gmail 계정 단위 조회·삭제 경로 복원([bug](../bug/2026-09-07-mail-sync-account-remote-index.md)) |
| `calendar_subscription` | unique(`user_id`) — `uq_calendar_subscription_user` | 3차(R-25) | 반영 완료(push 전 중복 검사 0건) |
| 8테이블 | **인덱스 8종 추가 + 중복 인덱스 3종 제거**(아래 표) | 4차(P-02) | 반영 완료. 인덱스만 바뀌므로 응답 계약은 불변이다. `comments`·`messages` 목록의 동점 순서는 `compose/blog.ts` 의 `desc(commentId)`·`desc(id)` 타이브레이크로 고정했다. 첫 push 는 FK 컬럼 인덱스 삭제에서 `ER_DROP_INDEX_FK` 로 중단됐고(drizzle 는 CREATE 전에 DROP 실행), `idx_subscription_user`·`idx_mail_sync_logs_account` 를 유지하도록 되돌린 뒤 완주했다 |

#### 4차 P-02 인덱스 변경 내역

| 테이블 | 추가 | 제거 |
|--------|------|------|
| `posts` | `idx_posts_published_hide_created`(`isPublished`,`isHide`,`created_at`) | — |
| `comments` | `idx_comments_post_created`(`postId`,`created_at`) | — |
| `messages` | `idx_messages_user_deleted_created`(`userId`,`deleted_at`,`created_at`) | — |
| `image_assets` | `idx_image_assets_created`(`created_at`) | — |
| `weather_api_log` | `idx_weather_api_log_created`(`created_at`) | — |
| `mail_sync_logs` | `idx_mail_sync_logs_account_created`(`account_id`,`created_at`) | — (`idx_mail_sync_logs_account` 는 FK 인덱스라 유지) |
| `resumes` | `idx_resumes_type_updated`(`type`,`updated_at`) | — |
| `log_events` | `idx_log_events_created`(`created_at`) | — |
| `calendar_event` | — | `idx_calendar_event_uid`(`uid` 단일 unique 와 중복) |
| `calendar_subscription` | — | `idx_subscription_token`·`idx_subscription_ics_token`(각 컬럼 unique 와 중복). `idx_subscription_user` 는 `uq_calendar_subscription_user` 와 동일 컬럼이지만 FK 인덱스라 유지 |

### 2026-12-16 프로덕션 반영 이력 (블로그 재디자인: 발행 시각 · 작업본 · TOOLS)

계획: bblog 레포 `docs/memory/redesign-v2/15-implementation-plan.md` §3. 스키마는 **2026-12-16 에 프로덕션에 이미 반영됐다**(`db:push` 재실행 시 "No changes detected"). 새 코드를 올릴 때 스키마 작업은 없고, 올리기 직전에 발행 시각 백필을 한 번 더 돌린다([../domains/blog.md](../domains/blog.md) "운영 반영 절차").

| 테이블 | 변경 | 반영 방식 | 상태·주의 |
|--------|------|-----------|-----------|
| `posts` | 컬럼 `published_at`(datetime NULL) · `revision`(int not null default 0) 추가, `categoryId` NULL 허용, 인덱스 `idx_posts_public_published`(`isPublished`,`isHide`,`published_at`) 추가 | `db:push` | 반영 완료. 기존 `idx_posts_published_hide_created` 는 유지. `categoryId` 는 임시저장한 초안이 카테고리 없이 존재할 수 있게 NULL 을 허용한다(공개·예약으로 만들 때는 카테고리가 필수) |
| `post_drafts` | 신규 테이블(작업본). PK = `post_id` → `posts.postId`(cascade), `category_id` → `categories`(set null) | `db:push` | 반영 완료 |
| `site_tools` | 신규 테이블(TOOLS). unique `uq_site_tools_slug`(`slug`), 인덱스 `idx_site_tools_hide_sort`(`is_hide`,`sort_order`) | `db:push` | 반영 완료. 7행 시드는 `scripts/seed-site-tools.ts`(멱등) |
| `site_tools` | (2026-12-17) 컬럼 `section`(varchar 20 not null default `'tools'`) 추가. 값은 `lib/site-link-section.ts` 의 `about` · `tools` | `db:push` | **미반영**. 추가형 변경 하나뿐이라 기존 행은 `tools` 가 된다. 순서 `db:push` → b-hub 배포 → 시드(소개 4행 추가) — [../domains/blog.md](../domains/blog.md) "운영 반영 절차" |
| `site_profile` | (2026-12-17) 신규 테이블(사이트 프로필). 행은 `id = 1` 하나뿐 | `db:push` | **미반영**. 추가형 변경(새 테이블)이다. 순서 `db:push` → 시드(`scripts/seed-site-profile.ts`, 행이 있으면 건드리지 않음) → b-hub 배포 → bblog 배포 — [../domains/blog.md](../domains/blog.md) "운영 반영 절차" |
| `posts` | `description` text → **longtext** | `scripts/widen-post-description.ts`(백업 뒤 `ALTER TABLE posts MODIFY description longtext NOT NULL`) — **`db:push` 로 하지 않았다** | 반영 완료. drizzle-kit push 가 text → longtext 변경을 `truncate table posts` 로 처리하려 했다(적용 전 미리 보기에서 발견하고 중단). 기록: [../bug/2026-12-16-drizzle-push-text-to-longtext-truncate.md](../bug/2026-12-16-drizzle-push-text-to-longtext-truncate.md). 백업 파일은 `drizzle/` 아래(gitignore) |

- **값 백필**: `scripts/backfill-post-published-at.ts` 가 `isPublished = 1 AND published_at IS NULL` 인 글의 `published_at` 을 `created_at` 으로 채운다(2026-12-16 28건 실행, 재실행 대상 0건 확인). 옛 코드는 새 글을 발행해도 `published_at` 을 채우지 않으므로 새 코드를 올리기 직전과 **직후**에 한 번씩 더 돌린다(직후 실행이 백필과 배포 사이에 옛 코드로 발행된 글을 잡는다).
- **`published_at` NULL 의미**: 발행됐는데(`isPublished = 1`) NULL 이면 공개 판정에서 예약(미공개)으로 취급된다(`lib/post-visibility.ts` fail-closed). 상태 필터 · 개수의 `scheduled` 도 이 행을 넣어 표시와 같다. 백필이 끝나면 이런 행이 없다.
- **`post_drafts` 불변**: 작업본은 공개본(`isPublished = 1`)이 있는 글에만 존재한다. 초안 · 예약 글의 임시저장은 본행을 제자리에서 고친다.

### 2026-12-13 프로덕션 반영 이력 (메일 계정 순서)

| 테이블 | 변경 | 도입 작업 | 상태·주의 |
|--------|------|-----------|-----------|
| `mail_accounts` | 컬럼 `sort_order` int not null default 0 추가(인덱스 없음) | `feat/mail-account-order` | **2026-12-13 프로덕션 반영 완료**(사용자가 `bun run db:push` 실행, "Changes applied"). 새 코드가 계정 목록 정렬 · 새 계정 insert 에서 이 컬럼을 쓰므로 `db:push` → `dev` 병합 순서를 지키기로 했고, 그 첫 단계가 끝났다. 컬럼만 먼저 추가한 상태는 기존 배포 코드와 호환된다 |

## 도메인별 그룹

| 그룹 | 테이블 수 | 물리 테이블 |
|------|:---:|------|
| [auth·공통](#auth공통-6) | 6 | `user`, `session`, `account`, `verification`, `api_token`, `api_request_log` |
| [블로그·마이크로블로그](#블로그마이크로블로그-15) | 15 | `posts`, `post_drafts`, `site_tools`, `site_profile`, `comments`, `tags`, `categories`, `post_tags`, `images`, `image_assets`, `messages`, `message_images`, `message_likes`, `message_bookmarks`, `follows` |
| [weather](#weather-5) | 5 | `weather_current`, `weather_ultra`, `weather_short`, `weather_api_key`, `weather_api_log` |
| [mail](#mail-7) | 7 | `mail_accounts`, `mail_folders`, `mail_messages`, `mail_attachments`, `mail_sync_logs`, `mail_sync_sessions`, `mail_uploads` |
| [spotify](#spotify-3) | 3 | `spotify_accounts`, `spotify_api_keys`, `spotify_widget_tokens` |
| [resume](#resume-1) | 1 | `resumes` |
| [calendar](#calendar-4) | 4 | `calendar_group`, `calendar_event`, `deleted_calendar_event`, `calendar_subscription` |
| [drive](#drive-3) | 3 | `drive_folders`, `cloud_assets`, `storage_lifecycle_logs` |
| [logs](#logs-2) | 2 | `log_events`, `device_key` |
| [ai](#ai-6) | 6 | `ai_providers`, `ai_models`, `ai_prompts`, `ai_sessions`, `ai_messages`, `ai_attachments` |
| [metrics](#metrics-1) | 1 | `metrics_token` (+ MongoDB `metrics_logs`·`metrics_devices` 비-Drizzle) |
| **합계** | **53** | |

각 인벤토리 표의 컬럼: 물리 테이블 / TS export / 핵심 컬럼(총 컬럼 수) / 인덱스·유니크 / FK·관계(onDelete) / Drizzle 소유·사용 파일.

## auth·공통 (6)

| 물리 테이블 | TS export | 핵심 컬럼 (총) | 인덱스·유니크 | FK·관계 | Drizzle 소유·사용 |
|------|------|------|------|------|------|
| `user` | `user` | `id`(PK varchar36), `email`, `role`·`banned`·`ban_reason`·`ban_expires`(admin 플러그인), `timezone`(기본 `Asia/Seoul`), `storage_quota_bytes`(bigint, 기본 10 MiB) (13) | `email` unique | 다수 자식이 `user.id` 참조 | better-auth (`service/shared/auth-provider.ts`); 읽기 광범위 |
| `session` | `session` | `id`(PK), `token`, `user_id`, `expires_at`, `impersonated_by`(admin) (9) | `token` unique | `user_id → user.id` (cascade) | better-auth |
| `account` | `account` | `id`(PK), `account_id`, `provider_id`, `user_id`, `access_token`/`refresh_token`/`id_token`, `scope`, `password` (13) | — | `user_id → user.id` (cascade) | better-auth; OAuth 토큰 재사용 읽기: `compose/mail.ts`·`compose/spotify.ts`·`compose/shared.ts`(gdrive refresh) |
| `verification` | `verification` | `id`(PK), `identifier`, `value`, `expires_at` (6) | — | — | better-auth 전용(앱 코드 미참조) |
| `api_token` | `apiToken` | `id`(PK int), `user_id`, `token`(64), `name`, `expires_at`, `last_used_at` (7) | `token` unique; `idx_api_token_user`(user_id) | `user_id → user.id` (cascade) | `service/shared/api-token.ts` |
| `api_request_log` | `apiRequestLog` | `id`(PK int), `method`, `path`, `status_code`, `user_id`(제약 없음), `ip`, `duration_ms`, `error_code` (10) | `idx_request_log_user`(user_id), `idx_request_log_created`(created_at) | `user_id` 컬럼만(FK 없음) | write: `middleware/request-logger.ts`; read: `page/admin/db.ts` |

## 블로그·마이크로블로그 (15)

> 이 클러스터의 물리 컬럼명은 대체로 camelCase(위 [공통 규칙](#물리명--ts-필드-네이밍)). `image_assets` 만 snake_case.

| 물리 테이블 | TS export | 핵심 컬럼 (총) | 인덱스·유니크 | FK·관계 | Drizzle 소유·사용 |
|------|------|------|------|------|------|
| `posts` | `posts` | `postId`(PK int), `categoryId`(**NULL 허용**), `title`, `description`(**longtext**), `published_at`(datetime NULL), `revision`(int, 기본 0), `views`, `isPublished`/`isHide`/`isNotice`/`isComment`, `created_at`/`updated_at` (13) | `idx_posts_published_hide_created`(isPublished,isHide,created_at) — 4차 추가, 2026-09-07 반영; `idx_posts_public_published`(isPublished,isHide,published_at) — 2026-12-16 반영 | `categoryId → categories.categoryId` (onDelete 미지정) | `compose/blog.ts`, `page/admin/db.ts` |
| `post_drafts` | `postDrafts` | `post_id`(PK int), `title`, `description`(longtext), `category_id`(NULL 허용), `tag_ids`(json `number[]`, NULL 허용), `is_notice`/`is_hide`/`is_comment`, `revision`(기본 1), `base_revision`, `saved_at`, `created_at` (12) | — (PK 가 `post_id`) | `post_id → posts.postId` (cascade), `category_id → categories.categoryId` (set null) | `compose/blog.ts`(쓰기 트랜잭션 · 편집 조회), `page/admin/db.ts`(목록 left join · 발행 토글 합치기) |
| `site_tools` | `siteTools` | `id`(PK int), `slug`(50), `section`(20, 기본 `'tools'`, `about` · `tools`), `label`(100), `href`(500), `icon`(50), `sort_order`(기본 0), `is_hide`(기본 false), `created_at`, `updated_at` (10) | unique `uq_site_tools_slug`(`slug`); `idx_site_tools_hide_sort`(`is_hide`,`sort_order`) | — | `compose/blog.ts`(공개 조회 · 사이트 링크 · 사이트 설정 잠금 저장), `page/admin/db.ts`(관리) |
| `site_profile` | `siteProfile` | `id`(PK int, **자동 증가 아님**, 항상 1), `name`(100), `handle`(50), `role_label`(100), `tagline`(200), `log_bio`(200), `started_on`(date NULL, 문자열 모드 `YYYY-MM-DD`), `location`(100), `created_at`, `updated_at` (10) | — (PK 만) | — | `compose/blog.ts`(공개 조회 · 사이트 설정 잠금 저장), `scripts/seed-site-profile.ts`(시드) |
| `comments` | `comments` | `commentId`(PK), `postId`, `userId`, `comment`, `isHide` (7) | `idx_comments_post_created`(postId,created_at) — 4차 추가, 2026-09-07 반영 | `postId → posts.postId`; `userId → user.id` (cascade) | `compose/blog.ts` |
| `tags` | `tags` | `tagId`(PK), `tag` (2) | — | — | `compose/blog.ts` |
| `categories` | `categories` | `categoryId`(PK), `category`, `isHide` (3) | — | — | `compose/blog.ts` |
| `post_tags` | `postTags` | `postId`, `tagId` (PK 없음) (2) | unique(`postId`,`tagId`) | `postId → posts.postId` (cascade), `tagId → tags.tagId` (cascade) | `compose/blog.ts` |
| `images` | `images` | `imageId`(PK), `userId`, `fileName`, `url`, `mimeType`, `fileSize`, `width`/`height` (11) | — | `userId → user.id` (cascade) | **쿼리 경로 없음(레거시)** — `schema.images` 참조처 0. 이미지 저장은 `image_assets` 사용 |
| `image_assets` | `imageAssets` | `id`(PK varchar36), `r2_key`, `bucket`, `mime_type`, `size_bytes`, `checksum`, `uploaded_by` (11) | `r2_key` unique; `idx_image_assets_created`(created_at) — 4차 추가, 2026-09-07 반영 | `uploaded_by → user.id` (set null) | `compose/blog.ts`(메시지 첨부 이미지) |
| `messages` | `messages` | `id`(PK varchar36), `userId`, `body`, `replyToId`·`retweetOfId`(소프트 self-ref), `deletedAt`(소프트 삭제) (8) | `idx_messages_user_deleted_created`(userId,deleted_at,created_at) — 4차 추가, 2026-09-07 반영 | `userId → user.id` (cascade) | `compose/blog.ts`(마이크로블로그) |
| `message_images` | `messageImages` | `messageId`, `imageId`, `order` (PK 없음) (4) | unique(`messageId`,`imageId`) | `messageId → messages.id` (cascade), `imageId → image_assets.id` (cascade) | `compose/blog.ts` |
| `message_likes` | `messageLikes` | `messageId`, `userId` (PK 없음) (3) | unique(`messageId`,`userId`) | 둘 다 cascade(→`messages.id`, `user.id`) | **정의·어드민 조회만**(`page/admin/db.ts`), CRUD 경로 없음 |
| `message_bookmarks` | `messageBookmarks` | `messageId`, `userId` (PK 없음) (3) | unique(`messageId`,`userId`) | 둘 다 cascade | **정의·어드민 조회만**, CRUD 경로 없음 |
| `follows` | `follows` | `followerId`, `followingId` (PK 없음) (3) | unique(`followerId`,`followingId`) | 둘 다 `user.id` (cascade) | `compose/blog.ts` |

## weather (5)

| 물리 테이블 | TS export | 핵심 컬럼 (총) | 인덱스·유니크 | FK·관계 | Drizzle 소유·사용 |
|------|------|------|------|------|------|
| `weather_current` | `weatherCurrent` | `id`(PK), `nx`/`ny`/`base_date`/`base_time`(격자·시각), `category`, `obsr_value` (8) | `idx_weather_current_grid`(nx,ny,base_date,base_time) | — | **정의·런타임 적재 없음** — 실경로는 Redis 캐싱, `page/admin/db.ts` 카운트/조회·그리드 삭제만 |
| `weather_ultra` | `weatherUltra` | `id`(PK), 격자·시각 + `fcst_date`/`fcst_time`/`fcst_value`, `category` (10) | `idx_weather_ultra_grid` | — | 동상(정의·미기록) |
| `weather_short` | `weatherShort` | `weather_ultra` 와 동일 컬럼 구성 (10) | `idx_weather_short_grid` | — | 동상(정의·미기록) |
| `weather_api_key` | `weatherApiKey` | `id`(PK), `user_id`, `token`(64), `daily_limit`(기본 100), `expires_at`, `last_used_at` (8) | `token` unique; `idx_weather_api_key_user` | `user_id → user.id` (cascade) | `service/domain/weather/weather-api-key.ts` |
| `weather_api_log` | `weatherApiLog` | `id`(PK), `key_id`, `user_id`, `endpoint`, `nx`/`ny`(항상 null 기록), `status_code` (12) | `idx_weather_api_log_user`(user_id), `idx_weather_api_log_key_created`(key_id,created_at), `idx_weather_api_log_created`(created_at) — 마지막 1종은 4차 추가, 2026-09-07 반영 | `key_id → weather_api_key.id` (set null), `user_id → user.id` (set null) | `service/domain/weather/weather-api-key.ts` |

## mail (7)

> IMAP threadId 규칙은 [../bug/mail-imap-thread-id.md](../bug/mail-imap-thread-id.md) 참조.

| 물리 테이블 | TS export | 핵심 컬럼 (총) | 인덱스·유니크 | FK·관계 | Drizzle 소유·사용 |
|------|------|------|------|------|------|
| `mail_accounts` | `mailAccounts` | `id`(PK), `user_id`, `provider`, `email`, `display_name`, `signature`(text, nullable — 계정별 서명), `credentials`, `imap_*`/`smtp_*`, `is_active`, `last_sync_at`, `sync_cursor`, `better_auth_account_id`(소프트), `sort_order`(int not null default 0 — 사용자별 계정 표시 순서, 2026-12-13 추가·2026-12-13 프로덕션 반영 완료) (21) | uq(`user_id`,`email`); `idx_mail_accounts_user`(`sort_order` 전용 인덱스 없음 — 사용자당 최대 10행) | `user_id → user.id` (cascade) | `compose/mail.ts` (+ `scripts/backfill-thread-id.ts`) |
| `mail_folders` | `mailFolders` | `id`(PK), `account_id`, `remote_folder_id`, `name`, `type`(기본 `custom`), `parent_id`(소프트 self), `uid_validity`, `sync_cursor` (12) | uq(`account_id`,`remote_folder_id`); `idx_mail_folders_account` | `account_id → mail_accounts.id` (cascade) | `compose/mail.ts` |
| `mail_messages` | `mailMessages` | `id`(PK), `account_id`, `folder_id`, `remote_message_id`, `message_id_header`, `thread_id`, `in_reply_to`, `references_header`, `from/to/cc/bcc`(json), `body_html`/`body_text`(longtext), `is_read`/`is_starred`/`is_draft`/`has_attachments`, `uid` (25) | uq(`account_id`,`folder_id`,`remote_message_id`)(제약명 `uq_mail_messages_account_remote` 유지, 2026-09-07 반영); 인덱스 7개(`account_remote`(`account_id`,`remote_message_id` — Gmail 계정 단위 경로, 2026-09-07 복원·반영 완료), `folder`, `sent_at`, `thread`, `account_read`, `account_folder_received`, `account_received`) + **스키마 밖 FULLTEXT** `ft_mail_messages_subject_body`(`subject`,`body_text`) `WITH PARSER ngram` — drizzle 0.45.2 미표현이라 `db/schema.ts` 에 없고 `scripts/mail-fulltext-index.ts`(raw DDL, 멱등)로 적용, `db:push` 미관리 | `account_id`·`folder_id` cascade | `compose/mail.ts` |
| `mail_attachments` | `mailAttachments` | `id`(PK), `message_id`, `remote_attachment_id`, `filename`, `mime_type`, `size_bytes`, `content_id`, `is_inline`, `r2_key` (10) | uq(`message_id`,`remote_attachment_id`); `idx_mail_attachments_message` | `message_id → mail_messages.id` (cascade) | `compose/mail.ts` |
| `mail_sync_logs` | `mailSyncLogs` | `id`(PK), `account_id`, `sync_type`, `status`, `folder_id`(제약 없음), `messages_added`/`updated`/`deleted`, `duration_ms`, `error_message` (13) | `idx_mail_sync_logs_account`(account_id, FK 인덱스) + `idx_mail_sync_logs_account_created`(account_id,created_at) — 4차 추가, 2026-09-07 반영 | `account_id → mail_accounts.id` (cascade) | `compose/mail.ts` |
| `mail_sync_sessions` | `mailSyncSessions` | `id`(PK), `account_id`, `folder_id`(제약 없음), `sync_type`, `status`, `total_estimate`, `synced_count`, `cursor` (12) | `idx_mail_sync_sessions_account_status`(account_id,status) | `account_id → mail_accounts.id` (cascade) | `compose/mail.ts` |
| `mail_uploads` | `mailUploads` | `id`(PK), `user_id`, `filename`, `mime_type`, `size_bytes`, `r2_key`, `is_inline` (8) | `r2_key` unique; `idx_mail_uploads_user` | `user_id → user.id` (cascade) | `compose/mail.ts` |

## spotify (3)

| 물리 테이블 | TS export | 핵심 컬럼 (총) | 인덱스·유니크 | FK·관계 | Drizzle 소유·사용 |
|------|------|------|------|------|------|
| `spotify_accounts` | `spotifyAccounts` | `id`(PK), `user_id`, `spotify_user_id`, `display_name`, `email`, `better_auth_account_id`(소프트), `is_active` (9) | uq(`user_id`,`spotify_user_id`); `idx_spotify_accounts_user` | `user_id → user.id` (cascade) | `compose/spotify.ts` |
| `spotify_api_keys` | `spotifyApiKeys` | `id`(PK), `user_id`, `spotify_account_id`, `token`(64), `name`, `expires_at`, `last_used_at` (8) | `token` unique; `idx`(user), `idx`(account) | `user_id → user.id` (cascade), `spotify_account_id → spotify_accounts.id` (cascade) | `compose/spotify.ts` |
| `spotify_widget_tokens` | `spotifyWidgetTokens` | `id`(PK), `user_id`, `spotify_account_id`, `token`(64), `name`, `is_active` (8) | `token` unique; `idx`(user), `idx`(account) | `user_id → user.id` (cascade), `spotify_account_id → spotify_accounts.id` (cascade) | `compose/spotify.ts` |

## resume (1)

| 물리 테이블 | TS export | 핵심 컬럼 (총) | 인덱스·유니크 | FK·관계 | Drizzle 소유·사용 |
|------|------|------|------|------|------|
| `resumes` | `resumes` | `id`(PK), `user_id`, `type`, `title`, `data`(json), `is_public` (8) | `idx_resumes_user`, `idx_resumes_type_updated`(type,updated_at) — 뒤 1종은 4차 추가, 2026-09-07 반영 | `user_id → user.id` (cascade) | `compose/resume.ts` |

## calendar (4)

> 데이터 모델 요약과 사용 맥락은 [../domains/calendar.md](../domains/calendar.md) 참조.

| 물리 테이블 | TS export | 핵심 컬럼 (총) | 인덱스·유니크 | FK·관계 | Drizzle 소유·사용 |
|------|------|------|------|------|------|
| `calendar_group` | `calendarGroup` | `id`(PK varchar36), `user_id`, `name`, `color`, `sort_order`(기본 0), `is_visible`(기본 true) (8) | `idx_calendar_group_user` | `user_id → user.id` (cascade) | `compose/calendar.ts` |
| `calendar_event` | `calendarEvent` | `id`(PK varchar36), `user_id`, `uid`, `summary`, `dtstart`/`dtend`(datetime), `is_all_day`, `rrule`(json `RRuleType`), `exdate`(json), `status`(enum 기본 `CONFIRMED`), `transp`(enum 기본 `OPAQUE`), `priority`(tinyint), `categories`(json), `group_id`, `sequence`, `dtstamp` (21) | `uid` unique; 인덱스 3개(`user`, `user_dtstart`, `group`) — 4차에서 `uid` 단일 인덱스를 제거(같은 컬럼 unique 와 중복), 2026-09-07 반영 | `user_id → user.id` (cascade), `group_id → calendar_group.id` (set null) | `compose/calendar.ts` |
| `deleted_calendar_event` | `deletedCalendarEvent` | `id`(PK), `user_id`, `uid`, `deleted_at`, `sync_token` (5) | `idx_deleted_event_user_sync`(user_id,sync_token) | `user_id → user.id` (cascade) | `compose/calendar.ts` (CalDAV sync-collection tombstone) |
| `calendar_subscription` | `calendarSubscription` | `id`(PK), `user_id`, `token`(64), `ics_token`(64), `name`, `is_active`, `ctag`(기본 `'0'`), `last_accessed_at` (10) | `token`·`ics_token` unique; **`user_id` unique(`uq_calendar_subscription_user`, 3차 추가·2026-09-07 반영)**. `idx_subscription_user`(FK 인덱스, 유지) — 4차에서 `idx_subscription_token`·`idx_subscription_ics_token`(각 unique 와 중복) 2종을 제거했다(2026-09-07 반영) | `user_id → user.id` (cascade) | `compose/calendar.ts` |

## drive (3)

| 물리 테이블 | TS export | 핵심 컬럼 (총) | 인덱스·유니크 | FK·관계 | Drizzle 소유·사용 |
|------|------|------|------|------|------|
| `drive_folders` | `driveFolders` | `id`(PK varchar36), `user_id`, `parent_id`(소프트 self), `name` (6) | `idx`(user), `idx`(user_parent) | `user_id → user.id` (cascade) | `compose/drive.ts` |
| `cloud_assets` | `cloudAssets` | `id`(PK int), `user_id`, `s3_key`, `original_name`, `mime_type`, `size_bytes`(bigint), `file_hash`, `folder_id`(소프트), `thumbnail_blob`(mediumblob), `is_public`, `upload_status`(기본 `ready`), `upload_token`, `local_path`, `gdrive_file_id`, `storage_tiers`(기본 `L1`), `access_count`, `last_viewed_at` (19) | `s3_key` unique; uq(`user_id`,`file_hash`)(중복 업로드 방지); 인덱스 5개(`user`, `user_created`, `folder`, `storage_tiers`, `access_count`) | `user_id → user.id` (cascade) | `compose/drive.ts` |
| `storage_lifecycle_logs` | `storageLifecycleLogs` | `id`(PK), `asset_id`, `action`, `from_tier`, `to_tier`, `reason` (7) | `idx_storage_lifecycle_logs_asset` | `asset_id → cloud_assets.id` (cascade) | `compose/drive.ts` (write 트리거: `service/shared/storage-lifecycle.ts` via ServiceDb) |

## logs (2)

> 로깅 계약·수집 흐름은 [../logging.md](../logging.md), [../firmware-logging-contract.md](../firmware-logging-contract.md), 도입 이력은 [../history/2026-06-logging-system.md](../history/2026-06-logging-system.md) 참조.

| 물리 테이블 | TS export | 핵심 컬럼 (총) | 인덱스·유니크 | FK·관계 | Drizzle 소유·사용 |
|------|------|------|------|------|------|
| `log_events` | `logEvents` | `id`(PK bigint), `service`, `error_code`, `severity`(smallint 기본 20), `category`, `device_id`, `firmware_version`, `source`, `correlation_id`, `session_id`, `occurred_at`/`resolved_at`(datetime fsp3), `details`(json), `ingest_ip` (17) | 인덱스 5개(`service_created`, `device_created`, `code_resolved`, `severity_created`, `created`) — `idx_log_events_created` 는 4차 추가분, 2026-09-07 반영 | 없음(user FK 없음) | `compose/logs.ts`; rate-limit 카운트 읽기: `service/domain/logs/device-key.ts` |
| `device_key` | `deviceKey` | `id`(PK), `token`(64), `device_id`, `label`, `daily_limit`(기본 2000), `last_used_at`, `revoked_at` (8) | `token` unique; `idx_device_key_device`(device_id) | 없음 | `service/domain/logs/device-key.ts` |

## ai (6)

> 데이터 모델·흐름·함정은 [../domains/ai.md](../domains/ai.md). 자격증명은 `ai_providers.credentials` 한 컬럼에 AES-256-GCM 암호화 JSON 으로만 저장(평문·해시 별도 컬럼 없음).

| 물리 테이블 | TS export | 핵심 컬럼 (총) | 인덱스·유니크 | FK·관계 | Drizzle 소유·사용 |
|------|------|------|------|------|------|
| `ai_providers` | `aiProviders` | `id`(PK int), `user_id`, `provider`, `auth_type`, `credentials`(암호화 text), `status`(기본 active), `status_detail`, `display_name`, `last_used_at`, `last_refreshed_at`, `models_fetched_at` (13) | uq(`user_id`,`provider`); `idx_ai_providers_user` | `user_id → user.id` (cascade) | `compose/ai.ts` |
| `ai_models` | `aiModels` | `id`(PK int), `provider_id`, `model_id`, `display_name`, `metadata`(json), `fetched_at` (7) | uq(`provider_id`,`model_id`); `idx_ai_models_provider` | `provider_id → ai_providers.id` (cascade) | `compose/ai.ts` |
| `ai_prompts` | `aiPrompts` | `id`(PK int), `user_id`, `name`, `description`, `stage`(기본 system), `content`(text), `feature_key`, `sort_order`, `is_active` (11) | `idx_ai_prompts_user`, `idx_ai_prompts_user_feature`(user_id,feature_key) | `user_id → user.id` (cascade) | `compose/ai.ts` |
| `ai_sessions` | `aiSessions` | `id`(PK varchar36), `user_id`, `provider_id`(nullable), `provider`, `model_id`, `title`, `feature_key`, `prompt_ids`(json), `last_message_at` (11) | `idx_ai_sessions_user`, `idx_ai_sessions_user_last`(user_id,last_message_at) | `user_id → user.id` (cascade); `provider_id → ai_providers.id` (set null) | `compose/ai.ts` |
| `ai_messages` | `aiMessages` | `id`(PK bigint), `session_id`, `role`, `content`(longtext), `model_id`, `input_tokens`, `output_tokens`, `duration_ms` (9) | `idx_ai_messages_session_created`(session_id,created_at) | `session_id → ai_sessions.id` (cascade) | `compose/ai.ts` |
| `ai_attachments` | `aiAttachments` | `id`(PK int), `user_id`, `message_id`(bigint 소프트), `filename`, `mime_type`, `size_bytes`, `r2_key` (8) | `r2_key` unique; `idx_ai_attachments_user`, `idx_ai_attachments_message` | `user_id → user.id` (cascade) | `compose/ai.ts` |

## metrics (1)

> 도메인 개요·흐름·함정은 [../domains/metrics.md](../domains/metrics.md), 클라이언트 계약은 [../metrics-client-contract.md](../metrics-client-contract.md). 이 도메인은 토큰 메타만 MySQL 에 두고 **로그 본문·디바이스는 MongoDB**(비-Drizzle, 아래)에 둔다.

| 물리 테이블 | TS export | 핵심 컬럼 (총) | 인덱스·유니크 | FK·관계 | Drizzle 소유·사용 |
|------|------|------|------|------|------|
| `metrics_token` | `metricsToken` | `id`(PK int), `token`(64, sha256 해시), `alias`(100), `scope`(16, 기본 `client`), `daily_limit`(기본 20000), `expires_at`(datetime fsp3, nullable), `last_used_at`, `revoked_at`, `created_at` (9) | `token` unique; `idx_metrics_token_scope`(scope) | 없음(user FK 없음) | `compose/metrics.ts`(단 `countEventsSince` 는 Mongo 카운트) |

### MongoDB 컬렉션 (비-Drizzle, `db/mongo.ts`)

Drizzle/`db:push` 관리 밖. `mongodb` v7 싱글턴 `getMongo(uri)`(DB 명 코드 상수 `metrics` 고정, URI path 무시)가 컬렉션·인덱스를 최초 접속 시 fire-and-forget 으로 보장한다.

| 컬렉션 | TS type | 핵심 필드 | 인덱스 |
|------|------|------|------|
| `metrics_logs` | `MetricsLogDoc` | `tokenId`, `tokenAlias`, `deviceId`, `hostname`/`os`/`arch`/`agentVersion`(nullable), `payload`(자유 JSON), `receivedAt` | `{receivedAt:1}` **TTL 90일** + `{tokenId,receivedAt}` + `{deviceId,receivedAt}` |
| `metrics_devices` | `MetricsDeviceDoc` | `deviceId`, `tokenId`, `tokenAlias`, 메타(nullable), `intervalSec`(nullable), `firstSeenAt`, `lastSeenAt` | `{deviceId}` unique |

> `mongodb` 는 **^7.10.1**(SRV 검증 취약점 GHSA-qmhq-mh7j-xr7c 패치 7.8.0 이상)이다. 예전 v6 고정 사유였던 bson 의 `node:v8` 호출 크래시는 bson 7.4.0 이 `try` 로 감싸 Bun 1.3.0 에서도 로드된다(2026-12-17 실검증, [../domains/metrics.md](../domains/metrics.md) 함정 참조).

## 정의됐으나 런타임 쓰기/CRUD 경로 없는 테이블

- `images` — `schema.images` 참조처 0. 블로그 이미지 저장은 `image_assets` 로 대체됨(레거시 잔존).
- `weather_current`·`weather_ultra`·`weather_short` — KMA 응답은 Redis 로 캐싱(`service/domain/weather/kma-api.ts`)하고 이 세 테이블엔 **INSERT(적재) 경로가 없다**. `page/admin/db.ts` 가 카운트·조회(`weatherCacheSummary`/`weatherCacheGrids`)와 그리드 삭제(`deleteWeatherCacheGrid`)만 수행([../domains/weather.md](../domains/weather.md)).
- `message_likes`·`message_bookmarks` — 스키마·어드민 조회(`page/admin/db.ts`)에만 존재. 좋아요/북마크 CRUD 경로가 `compose/blog.ts` 에 없음.
- `verification` — better-auth 가 내부적으로 관리, 앱 코드 참조 없음.
