# mail 도메인

> 기준: 2026-12-13 (feat/mail-account-order @ 계정 순서 저장 + 점검 수정 BE-2(동기화·프로바이더·계정) + BE-3(메시지·발송·첨부) + 그 보완 작업 트리, 비교 기준 `a46bd71`) 코드 검증. 다루는 코드: `dto/mail/*`, `route/mail/*`, `service/domain/mail/**`, `compose/mail.ts`, `lib/mail-utils.ts`, `lib/mail-thread.ts`, `lib/credential-crypto.ts`(자격증명 암복호화 공용 구현), `lib/rate-limit.ts`, `scripts/backfill-thread-id.ts`, `db/schema.ts`(mail_* 테이블)

## 개요

- 멀티계정 메일 백엔드. 계정 연결 → 폴더/메시지 동기화 → 조회·검색·스레드 묶기 → 읽음/별표/이동/삭제 → 발송(작성·답장·전달)·첨부 업로드까지 담당한다.
- 프로바이더는 두 갈래다. Gmail 은 Gmail REST API(`https://gmail.googleapis.com/gmail/v1`)를 OAuth 토큰으로 호출하고, 그 외(naver/daum/imap)는 `imapflow`(IMAP) + `nodemailer`(SMTP) + `mailparser`(본문 파싱)로 표준 프로토콜을 쓴다. 두 구현은 `service/domain/mail/mail-provider.ts` 의 `MailProvider` 인터페이스 하나로 추상화된다.
- 외부 의존: Gmail OAuth(`accounts.google.com`, `oauth2.googleapis.com`), Gmail API, 각 메일 서버의 IMAP/SMTP, 그리고 첨부/업로드 저장을 위한 오브젝트 스토리지(`service/shared/storage.ts`, r2/S3 호환). IMAP 계정 자격증명은 AES-256-GCM 으로 암호화해 DB 에 저장한다(`mail-crypto.ts`).

## 파일 맵

| 파일 | 역할 |
|------|------|
| `dto/mail/account.ts` | 계정 생성/수정/순서 저장/응답/파라미터 Zod 스키마. `safeHost`(SSRF 차단 `isBlockedHost`), provider enum(`gmail`/`naver`/`daum`/`imap`), 계정 수 상한 `MAX_ACCOUNTS_PER_USER`(서비스 생성 한도와 순서 저장 배열 상한이 같이 쓴다) |
| `dto/mail/folder.ts` | 폴더 목록 쿼리(`accountId`)·응답 스키마 |
| `dto/mail/message.ts` | 목록/검색/스레드/발신자 쿼리, 읽음·별표·이동·삭제 바디, 작성/답장/전달 바디, 메시지 응답·상세 응답 스키마 |
| `dto/mail/draft.ts` | 임시보관 생성/수정 바디, `id` 파라미터, 임시보관 응답 스키마 |
| `dto/mail/attachment.ts` | 첨부 다운로드 파라미터(`messageId`·`attachmentId`) |
| `dto/mail/sync.ts` | incremental 트리거·historical 배치·상태조회 쿼리 스키마 |
| `route/mail/account.ts` | 계정 CRUD·순서 저장·연결테스트·Gmail OAuth connect/callback |
| `route/mail/folder.ts` | 폴더 목록 조회 |
| `route/mail/message.ts` | 목록·검색·스레드·발신자·상세·플래그·이동·삭제·발송·답장·전달·첨부 다운로드 |
| `route/mail/draft.ts` | 임시보관(Drafts) 생성·수정·삭제 (로컬 전용) |
| `route/mail/sync.ts` | incremental/historical 동기화·상태 |
| `route/mail/upload.ts` | 첨부/인라인 업로드·삭제 |
| `service/domain/mail/mail-provider.ts` | `MailProvider` 인터페이스 + Provider* 타입(메시지·폴더·첨부·동기화 결과·작성 데이터) |
| `service/domain/mail/mail-provider-factory.ts` | `MailAccount` → gmail/imap provider 생성. naver/daum IMAP 프리셋, 자격증명 복호화 |
| `service/domain/mail/providers/gmail-provider.ts` | Gmail API 구현(토큰 리프레시, history/list 동기화, MIME 발송) |
| `service/domain/mail/providers/gmail-helpers.ts` | Gmail payload 파서(주소·헤더·본문·첨부) |
| `service/domain/mail/providers/imap-provider.ts` | IMAP/SMTP 구현(UID 커서, References 헤더 fetch, mailbox lock) |
| `service/domain/mail/mail-account.ts` | 계정 소유권 검증·CRUD·순서 저장(계정 id 집합 검증)·provider 획득·동기화 상태 갱신 |
| `service/domain/mail/mail-oauth-connect.ts` | Gmail OAuth authURL 생성·콜백 처리(토큰 교환·userinfo·better-auth account upsert·mail 계정 연결) |
| `service/domain/mail/mail-crypto.ts` | 공용 `lib/credential-crypto.ts` 를 감싸는 얇은 래퍼(`createMailCrypto = createCredentialCrypto`). 실제 암복호화 구현은 아래 lib 파일 |
| `service/domain/mail/mail-sync.ts` | incremental/historical 동기화 오케스트레이션, sync log/session 관리 |
| `service/domain/mail/mail-message.ts` | 조회·검색·스레드·플래그(별표 thread 전파)·이동·삭제·첨부 다운로드·발송/답장/전달 |
| `service/domain/mail/mail-draft.ts` | 임시보관 생성/수정/삭제(로컬 전용). drafts 폴더 find-or-create, 소유권 검증, 스레딩 헤더 도출 |
| `service/domain/mail/mail-upload.ts` | 업로드 검증(MIME·magic bytes·확장자·크기)·저장·발송용 resolve |
| `compose/mail.ts` | ServiceDb(Drizzle) 구현·의존성 조립. provider factory, OAuth 토큰 getter/refresher, rate limiter, storage adapter |
| `lib/mail-utils.ts` | 헤더 sanitize, MIME encoded-word, 주소 포맷, `isBlockedHost`, `maskProviderError`, `extractMessageIdTokens`, `deriveThreadId`, `sanitizeFilename`, `sanitizeQuotedFilename`(quoted-string 파일 이름의 `"`·`\` → `_`) |
| `lib/mail-thread.ts` | `computeThreadIds`(union-find 스레드 그룹핑, 백필용) |
| `lib/credential-crypto.ts` | 자격증명 암복호화 구현(AES-256-GCM, v2=scrypt / v1=legacy). mail·ai 도메인이 공유(mail=`MAIL_ENCRYPTION_KEY`, ai=`AI_ENCRYPTION_KEY`) |
| `scripts/backfill-thread-id.ts` | 기존 메일 `thread_id` 일괄 백필 CLI |
| `scripts/mail-fulltext-index.ts` | `mail_messages(subject, body_text)` FULLTEXT ngram 인덱스 생성 CLI(멱등). drizzle 0.45.2 가 FULLTEXT/`WITH PARSER` 를 표현 못 해 raw DDL 로 관리 |
| `tests/…/mail*` | dto·route·service·provider·lib 테스트(하단 테스트 섹션) |

## 데이터 모델

`db/schema.ts` 의 mail_* 테이블 7개. 컬럼 상세는 [../reference/db-schema.md](../reference/db-schema.md) 참조.

| 테이블(물리명) | 핵심 컬럼 | 인덱스/제약 | 관계 |
|---|---|---|---|
| `mail_accounts` | `provider`, `email`, `display_name`, `signature`(text, nullable — 계정별 서명), `credentials`(암호화 text), `imap_host/port/tls`, `smtp_host/port/tls`, `last_sync_at/status`, `sync_cursor`, `better_auth_account_id`, `sort_order`(int not null default 0 — 사용자별 계정 표시 순서, 2026-12-13 추가·2026-12-13 프로덕션 반영 완료) | idx(`user_id`), unique(`user_id`,`email`). `sort_order` 용 인덱스는 두지 않는다(사용자당 최대 10행이라 `idx(user_id)` 로 충분) | `user_id`→`user`(cascade) |
| `mail_folders` | `remote_folder_id`, `name`, `type`, `parent_id`, `message_count`, `unread_count`, `uid_validity`, `sync_cursor` | idx(`account_id`), unique(`account_id`,`remote_folder_id`) | `account_id`→`mail_accounts`(cascade) |
| `mail_messages` | `remote_message_id`, `message_id_header`, `thread_id`, `in_reply_to`, `references_header`, `from/to/cc/bcc_address`(json), `subject`, `body_html/text`(longtext), `snippet`, `is_read/starred/draft`, `has_attachments`, `sent_at`, `received_at`, `uid` | **unique(`account_id`,`folder_id`,`remote_message_id`)**(제약명은 `uq_mail_messages_account_remote` 유지); idx(`account_id`,`remote_message_id`) = `idx_mail_messages_account_remote`(Gmail 계정 단위 identity 조회·삭제 경로, 2026-09-07 복원 — [bug](../bug/2026-09-07-mail-sync-account-remote-index.md)),(`folder_id`),(`sent_at`),(`thread_id`),(`account_id`,`is_read`),(`account_id`,`folder_id`,`received_at`),(`account_id`,`received_at`) | `account_id`→`mail_accounts`, `folder_id`→`mail_folders`(cascade) |
| `mail_attachments` | `remote_attachment_id`, `filename`, `mime_type`, `size_bytes`, `content_id`, `is_inline`, `r2_key`(캐시 키) | idx(`message_id`), unique(`message_id`,`remote_attachment_id`) | `message_id`→`mail_messages`(cascade) |
| `mail_sync_logs` | `sync_type`, `status`, `folder_id`, `messages_added/updated/deleted`, `duration_ms`, `error_message`, `started_at`, `completed_at` | idx(`account_id`) = `idx_mail_sync_logs_account`(FK 인덱스, 유지) + idx(`account_id`,`created_at`) = `idx_mail_sync_logs_account_created`(4차 추가) | `account_id`→`mail_accounts`(cascade) |
| `mail_sync_sessions` | `sync_type`, `status`, `total_estimate`, `synced_count`, `cursor`, `started_at`, `last_batch_at`, `completed_at` | idx(`account_id`,`status`) | `account_id`→`mail_accounts`(cascade) |
| `mail_uploads` | `filename`, `mime_type`, `size_bytes`, `r2_key`(unique), `is_inline` | idx(`user_id`) | `user_id`→`user`(cascade) |

- 모든 PK 는 `int autoincrement`. 원격 식별자(`remote_message_id`·`remote_folder_id`·`remote_attachment_id`)는 provider 별 의미가 다르다(Gmail=API id / IMAP=UID·part id).
- **`mail_messages` unique 는 `(account_id, folder_id, remote_message_id)` 3열이다**(`db/schema.ts:465`). IMAP UID 는 mailbox 단위로만 유일해 서로 다른 폴더가 같은 UID 를 갖는 충돌을 계정 단위 unique 가 막지 못했기 때문이다. **2026-09-07 프로덕션 반영 완료**다(`idx_mail_messages_account_remote` 복원 포함, [../reference/db-schema.md](../reference/db-schema.md) 의 "2026-09-07 프로덕션 반영 이력". 마이그레이션 파일 없음, `drizzle/` gitignored).
- **로컬 임시보관(Drafts)**은 새 테이블 없이 기존 스키마를 재사용한다: `mail_folders` 에 `type='drafts'`·`remote_folder_id='__local_drafts__'` 로컬 폴더 1행 + `mail_messages` 에 `is_draft=true`·`remote_message_id='local-draft:{uuid}'` 행. (→ 아래 "핵심 흐름 › 임시보관(Drafts)" 절)

## API 엔드포인트

전체 mount: `route/index.ts` 가 `/mail/*` 에 라우터를 얹고, `index.ts` 가 `app.route('/api', api)` 로 마운트 → 실제 경로는 `/api/mail/*`. 모든 엔드포인트는 better-auth **세션 인증**(`withAuth`, upload 는 `getSession` 직접 확인)을 요구한다.

| Method | Path | 인증 | 설명 |
|---|---|---|---|
| GET | `/api/mail/accounts` | 세션 | 계정 목록(`sort_order asc, id asc`) |
| PUT | `/api/mail/accounts/order` | 세션 | 계정 순서 저장(body=`{ accountIds: number[] }` 1..10개·중복 없음, 사용자 계정 전체를 원하는 순서로). 응답 `{ updated: true }` |
| GET | `/api/mail/accounts/:accountId` | 세션 | 계정 상세 |
| POST | `/api/mail/accounts` | 세션 | 계정 연결(IMAP 수동/프리셋; body=`mailAccountCreateSchema`) |
| PATCH | `/api/mail/accounts/:accountId` | 세션 | 계정 수정(`displayName`/`signature`/`isActive`). `displayName`·`signature` 는 `null` 이면 지운다(생략은 그대로) |
| DELETE | `/api/mail/accounts/:accountId` | 세션 | 계정 삭제 |
| POST | `/api/mail/accounts/:accountId/test` | 세션 | 연결 테스트(`provider.testConnection`) |
| GET | `/api/mail/accounts/connect/google` | 세션 | Gmail OAuth 시작 → Google 로 302 |
| GET | `/api/mail/accounts/connect/google/callback` | 세션 | OAuth 콜백 → 계정 생성/연결 후 redirect |
| GET | `/api/mail/folders?accountId=` | 세션 | 폴더 목록 |
| GET | `/api/mail/messages` | 세션 | 메시지 목록(페이지네이션, `accountId`/`folderId`/`isRead`/`isStarred` 필터) |
| GET | `/api/mail/messages/search` | 세션 | 제목·본문 검색 + 구조화 필터(`q` optional, `accountId`·`folderId`·`fromAddress`·`toAddress`·`hasAttachment`·`isRead`·`isStarred`·`dateFrom`·`dateTo`·`excludeJunk` 기본 true). q 있으면 관련도(FULLTEXT) 정렬, 없으면 `received_at` desc. 마지막 정렬 키는 항상 `id` desc |
| GET | `/api/mail/messages/thread?accountId=&threadId=` | 세션 | 같은 thread 메시지(sent_at 오름차순) |
| GET | `/api/mail/messages/senders` | 세션 | 발신자 목록(주소→이름) |
| GET | `/api/mail/messages/:messageId` | 세션 | 상세 + 첨부(`attachments[].contentId` 포함). 안읽음이면 읽음처리(원격은 백그라운드). `?markRead=false` 면 읽음처리를 건너뛴다(`'true'`·`'false'` 만 허용, 생략=`true`) |
| POST | `/api/mail/messages/mark-read` | 세션 | 읽음 |
| POST | `/api/mail/messages/mark-all-read` | 세션 | 폴더/계정 전체 읽음(`accountId` 또는 `folderId`) |
| POST | `/api/mail/messages/mark-unread` | 세션 | 안읽음 |
| POST | `/api/mail/messages/star` | 세션 | 별표(**같은 thread 전체 전파**) |
| POST | `/api/mail/messages/unstar` | 세션 | 별표 해제(**thread 전체 전파**) |
| POST | `/api/mail/messages/move` | 세션 | 폴더 이동(`targetFolderId`). 찾은 메일이 모두 대상 폴더의 계정 소속이어야 한다(섞이면 404 `MAIL_FOLDER_NOT_FOUND`) |
| POST | `/api/mail/messages/delete` | 세션 | 삭제 |
| POST | `/api/mail/messages/send` | 세션 + rate limit | 신규 발송 |
| POST | `/api/mail/messages/:messageId/reply` | 세션 + rate limit | 답장(In-Reply-To/References 자동) |
| POST | `/api/mail/messages/:messageId/forward` | 세션 + rate limit | 전달. 본문은 `bodyHtml`(내 글) + Forwarded 머리 + 원문, 원문 첨부 동반 |
| GET | `/api/mail/messages/:messageId/attachments/:attachmentId` | 세션 | 첨부 다운로드(바이너리 Response, `filename` ASCII 대체 + `filename*` UTF-8) |
| POST | `/api/mail/drafts` | 세션 | 임시보관 생성(로컬 전용, `isDraft=true`, drafts 폴더 저장) |
| PUT | `/api/mail/drafts/:id` | 세션 | 임시보관 수정(부분 업데이트). 선택 `accountId` 면 그 계정 drafts 폴더로 옮기고 보낸 사람을 바꾼다 |
| DELETE | `/api/mail/drafts/:id` | 세션 | 임시보관 삭제(발송 후 정리 포함) |
| POST | `/api/mail/sync` | 세션 + rate limit | incremental 동기화 |
| POST | `/api/mail/sync/historical` | 세션 | historical 배치 동기화 |
| GET | `/api/mail/sync/status?accountId=` | 세션 | 최신 로그 + 진행 세션 상태 |
| POST | `/api/mail/uploads` | 세션 | 첨부/인라인 업로드(multipart `file`, `inline` 플래그) |
| DELETE | `/api/mail/uploads/:uploadId` | 세션 | 업로드 삭제 |

- rate limit: `compose/mail.ts` 의 `createRateLimiter({ windowMs: 60_000, maxRequests: 20 }, rateLimitStore)`, 키 `mail:{userId}:{path}`. `checkLimit` 이 주입될 때만 적용되며 대상은 `sync` 와 **발송 3종(`send`·`reply`·`forward`)** 이다. 발송 3종은 `pathKey: 'mail:messages:send'` 로 묶여 **하나의 분당 20회 예산을 공유**한다(`route/mail/message.ts` 의 `withSendRateLimit`). 응답에는 `X-RateLimit-Limit`/`-Remaining`/`-Reset` 헤더가 붙고 초과 시 429 `RATE_LIMIT_EXCEEDED`.
- **카운터 저장소**: `REDIS_URL` 이 설정돼 있으면 `compose/index.ts` 가 만든 공유 스토어(`service/shared/rate-limit-store.ts`)가 주입돼 인스턴스 간 카운터를 공유하고, 없으면 프로세스 인메모리다. 어느 쪽이든 헤더·429 계약은 같다(→ [../reference/lib-utilities.md](../reference/lib-utilities.md), [../reference/shared-services.md](../reference/shared-services.md)).

## 핵심 흐름

### 계정 연결 — 2경로

1. **Gmail OAuth(`mail-oauth-connect.ts`)**: `GET connect/google` → `generateAuthUrl`(scope: `openid email profile gmail.modify gmail.send`, `access_type=offline`, `prompt=consent`, `include_granted_scopes=true`, HMAC state=userId+redirect, TTL 10분) → Google 동의 → `callback` 에서 `handleCallback`: state 검증(userId 일치) → code→토큰 교환 → userinfo 조회 → better-auth `account`(providerId=`google`) upsert → 같은 이메일 mail 계정이 있으면 `better_auth_account_id` 링크, 없으면 provider=`gmail` 로 mail 계정 생성. 자격증명(`credentials`)은 저장하지 않고 better-auth account 의 토큰을 재사용한다.
    - **로그인용 Google account 행의 권한을 잃지 않는다**(2026-12-13): 메일 OAuth 는 로그인 때 만든 같은 account 행(`providerId='google'`, `accountId=sub`)을 갱신한다. `include_granted_scopes=true` 로 새 토큰이 이미 받은 권한(로그인의 `drive.file` 등)까지 포함하게 하고, `compose/mail.ts` 의 `upsertAccount` 는 트랜잭션 안에서 기존 `scope` 를 `SELECT … FOR UPDATE` 로 읽어 **기존 값과 응답 값의 합집합**을 저장한다(공백·쉼표 어느 쪽으로 나뉘어 있어도 쪼개서 합치고, better-auth 저장 형식인 쉼표로 이어 쓴다). 이전에는 응답 scope 로 덮어써 `drive.file` 이 빠지면 `getGdriveRefreshToken`(`compose/shared.ts`, `scope LIKE '%drive.file%'`)이 관리자 행을 못 찾았다.
2. **IMAP 수동(`POST /api/mail/accounts`)**: provider=`naver`/`daum`(프리셋) 또는 `imap`(host/port 직접). `credentials.password` 필수. `mail-account.ts create` 가 `crypto.encrypt(JSON.stringify(credentials))` 로 암호화해 `credentials` 컬럼에 저장. 계정 수 상한 `MAX_ACCOUNTS_PER_USER=10`(`dto/mail/account.ts`).

- **중복 계정은 409 `MAIL_ACCOUNT_ALREADY_EXISTS`**: `mail_accounts` 에 `unique(user_id, email)`(`uq_mail_accounts_user_email`, `db/schema.ts:419`)이 걸려 있다. `compose/mail.ts` 의 `insert` 는 INSERT 를 try/catch 로 감싸 `isDuplicateKeyError`(`lib/db-helper.ts`)면 `null` 을 돌려주고, 서비스가 `null` 을 받으면 `MAIL_ACCOUNT_ALREADY_EXISTS`(409)를 던진다(`service/domain/mail/mail-account.ts:90`). 이전에는 드라이버 `ER_DUP_ENTRY` 가 그대로 올라와 `INTERNAL_ERROR`(500)였다. `POST /api/mail/accounts` 의 OpenAPI 응답 선언에도 이 코드가 포함된다(`route/mail/account.ts:128`).
- **계정 이름 지우기**: `mailAccountUpdateSchema.displayName` 은 `string(max 100) | null` 이다(계약 K-6). `null` 을 보내면 `mail_accounts.display_name` 을 `NULL` 로 저장하고, 생략하면 바꾸지 않는다(`signature` 와 같은 규칙). `/manage` 계정 수정 폼은 빈 입력을 종전처럼 "바꾸지 않음" 으로 보낸다.
- **새 계정은 맨 뒤에 붙는다**: 생성 경로(수동 `POST` · `/manage` 폼 · Gmail OAuth 콜백)가 모두 `mailAccountService.create` → `compose/mail.ts` 의 `insert` 를 타므로, insert 가 INSERT 직전에 그 사용자의 `COALESCE(MAX(sort_order) + 1, 0)` 을 읽어 `sort_order` 로 넣는다(계정이 없으면 0). OAuth 콜백에서 같은 이메일 계정이 이미 있으면 새로 만들지 않으므로 순서도 바뀌지 않는다.

### 계정 순서 (`sort_order`)

- **목록 정렬**: `mailAccountDb.list`(`compose/mail.ts`)가 `ORDER BY sort_order asc, id asc` 로 돌려준다. 이 목록을 `GET /api/mail/accounts` 와 `/manage` 의 계정 · 메시지 · 동기화 화면이 함께 쓴다. 어드민 전체 계정 목록(`page/admin/db.ts` 의 `listMailAccounts`, 전 사용자 대상 `created_at desc`)은 사용자별 순서 개념이 없어 바꾸지 않았다. 컬럼 추가 전 기존 행은 전부 0 이라 `id` 순, 즉 종전 순서가 그대로 유지된다.
- **저장(`PUT /api/mail/accounts/order`)**: 바디 `{ accountIds: number[] }` 를 `mailAccountOrderUpdateSchema`(1..10개, 양의 정수, 중복 금지)로 검증한다. 서비스 `reorder` 는 `list(userId)` 로 사용자 계정 id 집합을 얻어 입력 집합과 **정확히 같을 때만** 진행하고, 다른 사용자의 id 가 섞이거나 · 일부가 빠지거나 · 남는 id 가 있으면 `MAIL_ACCOUNT_NOT_FOUND`(404) 를 던진다. 새 에러 코드는 만들지 않았다.
- **DB 반영**: `mailAccountDb.reorder` 가 트랜잭션 하나 안에서 `SELECT id, sort_order … WHERE user_id = ? FOR UPDATE` 로 현재 값을 잠가 읽고, 배열 인덱스와 **값이 다른 행만** `UPDATE … SET sort_order = 인덱스 WHERE id = ? AND user_id = ?` 한다. `updated_at` 의 `$onUpdate` 가 순서가 그대로인 계정까지 갱신하지 않게 하기 위해서이고, 동시에 두 요청이 와도 잠금 때문에 뒤 요청이 앞 요청의 결과를 기준으로 비교한다. 순서가 그대로면 UPDATE 는 0건이다.
- **응답 계약**: 기존 엔드포인트의 요청 · 응답 모양(`formatAccount` 10개 필드)은 그대로다. `sortOrder` 는 응답에 넣지 않으며, 클라이언트는 목록 배열 순서로 순서를 안다. 라우트는 `/:accountId` 계열보다 앞에 등록돼 있다(`PUT` 은 같은 메서드의 `/:accountId` 라우트가 없어 충돌 자체가 없지만, 등록 순서로도 막아 둔다).

### provider 추상화 (`mail-provider-factory.ts`)

- `create(account)`: provider=`gmail` 이면 `betterAuthAccountId` 필수(없으면 `MAIL_CREDENTIALS_INVALID`), OAuth 토큰 getter/refresher 를 넘겨 `createGmailProvider`. 그 외는 `credentials` 복호화 → `IMAP_PRESETS`(naver/daum) 또는 account 의 host/port 로 `createImapProvider`. 두 구현 모두 `MailProvider` 를 만족하므로 상위 서비스는 provider 종류를 모른다.
- Gmail: `gmailFetch` 가 401 시 refresh token 으로 재발급(단일 `refreshPromise` 로 중복 방지), 429 시 점증 대기(1·2·3초, `(4-retries)*1000`) 최대 3회 재시도. 폴더=Gmail label(일부 시스템 label skip), 메시지 id=API message id.
- **Gmail access token 은 만료 5분 전이면 선제 갱신**한다(`gmail-provider.ts` 의 `TOKEN_REFRESH_MARGIN_MS`). `getOAuthToken`(`compose/mail.ts`)이 better-auth `account.access_token_expires_at` 을 함께 돌려주고, provider 의 `getToken()` 이 `refreshToken` 과 만료 시각이 모두 있을 때 남은 시간이 5분 이하면 401 을 기다리지 않고 `refreshAccessToken`(401 경로와 **같은 single-flight `refreshPromise`**)을 부른다. **선제 갱신이 실패하면 오류를 삼키고** 기존 토큰·refresh 토큰을 되돌린 뒤 그대로 호출을 진행한다 — 그 호출이 401 이면 종전의 401 후 갱신 경로로 떨어지므로 최종 오류 매핑은 같다. 만료 시각을 모르는 계정(값 없음)은 종전처럼 401 시에만 갱신한다. `disconnect()` 는 캐시한 만료 시각도 함께 비운다.
- IMAP: 폴더=mailbox path, 메시지 id=UID 문자열. `getMailboxLock` 으로 mailbox 열고 fetch. 본문은 `simpleParser`(mailparser)로 파싱.
- **IMAP 클라이언트는 만들 때 `'error'` 리스너를 단다**(`imap-provider.ts` `createClient`, `captureException` 으로 보고). imapflow 는 연결이 맺어진 뒤의 소켓 오류·명령 타임아웃을 `'error'` 이벤트로 내보내는데, 리스너가 없으면 EventEmitter 가 throw 해 uncaught exception 으로 서버 프로세스가 죽고 동기화 락이 5분간 `running` 으로 남았다. 진행 중이던 명령은 imapflow 가 연결을 닫으며 reject 하므로 기존 try/finally 경로로 오류가 전달된다. `connect`·`testConnection` 이 같은 `createClient` 를 쓴다.
- **IMAP 폴더 목록은 `\Noselect`·`\NonExistent` 메일함을 뺀다**(`fetchFolders`). imapflow `list()` 는 선택할 수 없는 부모 메일함(예: `[Gmail]`)도 돌려주는데, 이것을 폴더로 저장하면 SELECT 가 실패해 매 동기화가 `MAIL_PROVIDER_ERROR` 가 됐다.
- **Gmail 메시지 조회 실패는 다시 시도할 가치가 있는 것만 폴더를 실패시킨다**(`gmail-provider.ts` `fetchMessagesBatch(ids, skipNotFound=true)`, incremental 경로). 오류 종류는 메시지 문자열이 아니라 `gmailFetch` 가 던지는 오류의 `gmailApiStatus`(HTTP 상태, `createGmailApiError` 가 붙인다 — 메시지 `Gmail API error N` 은 그대로)와 "응답 본문을 다 받았는가" 로 가른다.
    - 404(메시지 없음): 건너뛴다(기록 없음).
    - 다시 던져 **그 폴더 동기화를 실패시키는 것**(`sync_cursor` 미전진 → 다음 회차에 다시 조회): 응답 본문을 받기 전의 오류 가운데 401·403(Gmail 사용량 한도는 403 으로도 온다)·429(3회 재시도 후)·5xx, 그리고 HTTP 상태가 없는 오류(네트워크·본문 수신 중단·토큰 갱신 실패 등).
    - `captureException` 으로 남기고 **그 메시지만 건너뛰는 것**(커서 전진): 그 밖의 4xx(400 등)와, 본문을 받은 뒤의 오류(JSON 파싱 실패·`parseMessage` 예외). 같은 메시지에서 매번 같은 결과가 나는 오류라, 다시 던지면 그 폴더가 매 회차 실패해 뒤의 메일까지 영영 못 받는다(2026-12-13 보완. 그 전 BE-2 수정은 404 외 전부를 다시 던졌다).
    - 처음 수정 전에는 모든 오류를 삼키고 커서를 전진시켜 일시 오류 때도 그 메일을 영구히 놓쳤다. history 호출의 404·400(커서 만료) → 전체 목록 폴백은 history 페이지 조회에만 적용하고(같은 `gmailApiStatus` 로 판별), 메시지 조회 오류에는 적용하지 않는다(메시지 400 이 폴백으로 오인되지 않게). 초기·backward 경로의 조회 실패는 종전처럼 바로 던진다.

### 동기화 (`mail-sync.ts`)

- **계정 단위 동기화 락(상호배제)**: `syncAccount` 는 다른 작업보다 먼저 `tryAcquireSyncLock(accountId, 5분)` 으로 락을 잡는다. 구현은 `mail_accounts` 의 조건부 UPDATE 다 — `last_sync_status` 가 `'running'` 이 아니거나(또는 null), `last_sync_at` 이 없거나 5분보다 오래됐을 때만 `last_sync_status='running'`·`last_sync_at=now` 로 갱신하고 `affectedRows > 0` 이면 획득으로 본다(`compose/mail.ts`). **획득에 실패하면 오류가 아니라 `{ added: 0, updated: 0, deleted: 0, durationMs }` 로 즉시 성공 응답**한다(mail 클라이언트가 자동 동기화와 수동 동기화를 겹쳐 호출하므로 toast 를 띄우지 않기 위함 — 409 를 쓰지 않는다). 락은 바깥 `finally` 에서 해제하며, 해제는 `'running'` 인 행만 `'error'` 로 되돌린다(정상 종료 경로는 그 전에 `updateSyncStatus('success'/'error')` 로 이미 상태를 확정한다). 5분이 지난 락은 다음 호출이 탈취할 수 있어 중단된 프로세스가 계정을 영구 잠그지 않는다.
- **incremental(`syncAccount`)**: 락 획득 → 활성 세션이 `running` 이면 error 로 정리 → provider connect → 기존 폴더 중 `sync_cursor` 가 하나라도 있으면 incremental, 아니면 초기 동기화. **폴더 목록은 incremental 에서도 매번 `fetchFolders` 로 갱신**하며, 초기 동기화만 `includeCounts: true`(폴더별 카운트까지 조회)로 부르고 incremental 은 `includeCounts: false` 로 불러 provider 왕복을 줄인다(카운트는 동기화 후 DB 집계로 갱신). incremental 은 폴더 병렬, 초기는 순차. 폴더별 `syncFolder`: `fetchMessages({folderId, cursor, batchSize:100})` → `upsertMessagesFromProvider`(메시지·첨부 배치 upsert, 아래 참조) → 삭제 반영 → (Gmail) 라벨 제거 반영 → `sync_cursor` 갱신 → 폴더 카운트 재계산(라벨 제거로 행이 옮겨 간 폴더 포함). 라벨 제거 반영이 실패하면 커서를 전진시키지 않는다. `mail_sync_logs` 기록, 실패 시 `MAIL_PROVIDER_ERROR`(메시지 마스킹). 성공·실패와 무관하게 `finally` 에서 `provider.disconnect()` 한다(실패는 `captureException`).
- **동기화 대상은 방금 받은 원격 폴더 목록에 있는 폴더뿐이다**(2026-12-13). `syncAccount` 는 `fetchFolders` 결과의 원격 id(255자 절단)를 집합으로 만들고, DB 폴더 중 그 집합에 있고 로컬 폴더가 아닌 것만 `syncableFolders` 로 삼는다. 원격에서 삭제·이름 변경된 폴더(Gmail 라벨 삭제 포함)는 건너뛰므로 SELECT 실패로 매 회차 `MAIL_PROVIDER_ERROR` 가 나거나, 초기(순차) 동기화가 그 폴더에서 멈춰 뒤 폴더를 못 받던 경로가 사라진다. `folderId` 로 원격에 없는 폴더를 지정하면 로컬 폴더와 같이 0 결과로 끝난다. `syncHistorical` 의 대상 자동 선택(folderId 미지정)도 같은 집합 안에서 고른다(folderId 를 직접 주면 원격 목록을 받지 않으므로 종전대로 그 폴더를 조회한다). **원격에서 사라진 폴더의 DB 행은 지우지 않는다** — 지우면 FK cascade 로 그 폴더의 메일·첨부가 함께 사라지므로 사용자 결정 대기다(주의사항 참조). `uid_validity` 비교·커서 초기화도 넣지 않았다.
- **폴더 병렬 처리는 `Promise.allSettled`** 다. 한 폴더가 실패해도 성공한 폴더의 `added`/`updated`/`deleted` 는 집계하고 커서도 그 폴더에 반영된 뒤, 첫 실패 사유를 다시 던져 로그·응답을 error 로 마감한다. 이전에는 `Promise.all` 이라 먼저 끝난 폴더의 결과가 통째로 버려졌다.
- **헤더 유래 값은 컬럼 길이로 절단**해 저장한다(`mail-sync.ts`): `message_id_header`·`in_reply_to` 500자, `remote_folder_id` 255자, 첨부의 `filename` 255자·`mime_type` 100자·`content_id` 255자. 비정상적으로 긴 헤더가 온 메일 때문에 배치 전체가 INSERT 실패하던 경로를 막는다(`references_header` 는 text 라 절단하지 않는다).
- **폴더 카운트는 단일 쿼리**로 구한다: `countsByFolder(folderId)`(`compose/mail.ts`)가 `COUNT(*)` 와 `SUM(CASE WHEN is_read = 0 THEN 1 ELSE 0 END)` 를 한 번에 읽어 `{ messageCount, unreadCount }` 를 돌려주고, 동기화·플래그·이동/삭제 경로가 모두 이것을 쓴다(이전에는 `countMessagesByFolder`·`countUnreadByFolder` 2쿼리를 `Promise.all` 로 던졌다). 저장되는 `mail_folders.message_count`/`unread_count` 값은 같다. 메시지 서비스(`mail-message.ts`)에서는 내부 함수 `recountFolders(folderIds)` 가 중복 없이 폴더마다 `countsByFolder` → `updateFolderCounts` 를 부른다. **이동·삭제가 실제로 재계산하게 된 것은 2026-12-13(BE-3)부터다** — 그 전에는 읽음·안읽음·전체 읽음만 재계산해, 이동·삭제 뒤 `GET /api/mail/folders` 가 옛 카운트를 돌려줘 사이드바 배지가 되돌아갔다.
- **로컬 폴더 제외**: `remote_folder_id` 가 `__local_` 로 시작하는 폴더(`lib/mail-utils.ts` 의 `isLocalMailFolder`)는 동기화 대상에서 제외한다. 로컬 임시보관 폴더(`__local_drafts__`)를 원격에 fetch 하려다 실패하는 것을 막는다. historical 동기화도 대상 선정·`folderId` 지정 모두에서 같은 필터를 적용해, 로컬 폴더를 지정하면 `MAIL_FOLDER_NOT_FOUND` 다.
- **메시지 동일성 판정(identityScope)**: `account.provider === 'gmail'` 이면 `account`(계정+remoteMessageId), 그 외(IMAP 계열)는 `folder`(계정+폴더+remoteMessageId) 스코프로 upsert·삭제 대상을 찾는다(`mail-sync.ts` → `compose/mail.ts` `upsertMessage`/`deleteMessagesByRemoteIds`). Gmail 은 message id 가 계정 전역에서 유일하고 라벨(폴더)이 바뀌어도 같은 메일이며, IMAP UID 는 mailbox 안에서만 유일하기 때문이다. Gmail 의 `deleteMessagesByRemoteIds`(계정 범위)는 **실제로 삭제된 메시지에만** 쓴다 — 라벨 제거는 아래 절의 폴더 범위 처리로 간다.
- **Gmail 라벨 제거 ≠ 삭제**(2026-12-13, `gmail-provider.ts` `listHistoryChanges` → `mail-sync.ts` `syncFolder` → `compose/mail.ts` `relocateMessagesFromFolder`). 폴더(라벨) X 의 history 에서
    - `messagesDeleted` → `deletedIds`(계정 범위 삭제, 다시 조회하지 않는다).
    - `labelsRemoved` 중 X 가 빠진 메일 → 메시지를 다시 조회해 **현재 라벨**로 판단한다. 404 면 실제로 지워진 것이라 `deletedIds`. 현재 라벨에 X 가 다시 있으면(같은 기간에 뺐다 붙임) 일반 upsert 대상. 그 밖에는 `removedFromFolder: { id, remainingFolderIds }` 로 돌려준다(`ProviderSyncResult` 의 선택 필드 — IMAP 은 채우지 않는다).
    - `syncFolder` 는 `remainingFolderIds` 를 이번 회차의 동기화 대상 폴더(`syncableFolders`)에 대응시켜 옮길 폴더를 고른다: 휴지통(`type='trash'`) → 스팸(`'spam'`) → 그 밖에는 id 가 가장 작은 폴더. 대응되는 폴더가 없으면(보관 — `CATEGORY_*`·`IMPORTANT` 만 남음 등) `toFolderId=null`.
    - `relocateMessagesFromFolder({ accountId, fromFolderId: X, moves })` 는 트랜잭션 하나에서 `SELECT id, folder_id, remote_message_id … WHERE account_id = ? AND remote_message_id IN (…) FOR UPDATE`(인덱스 `idx_mail_messages_account_remote`)로 행을 잠가 읽고, **`folder_id = X` 인 행만** 처리한다. 대상 폴더가 있고 그 폴더에 같은 메시지 행이 없으면 `UPDATE … SET folder_id = 대상 WHERE id IN (…)`(대상 폴더별 1문, PK 보존), 대상이 `null` 이거나 대상 폴더에 같은 메시지 행이 이미 있으면(unique `(account_id, folder_id, remote_message_id)` 충돌 회피) X 의 행을 `DELETE … WHERE id IN (…)` 한다. 다른 폴더 소속 행은 건드리지 않는다.
    - **폴더 병렬 경합**: 같은 회차에 INBOX 제거 + Work 추가(Gmail 웹에서 이동)가 오면, Work 쪽 upsert 는 계정 범위로 기존 행을 찾아 가변 필드만 갱신하고, INBOX 쪽은 행을 지우지 않고 Work 로 옮긴다. 다른 동기화 라벨이 남은 메일의 행은 어느 단계에서도 사라지지 않으므로 계정 범위 upsert 가 중복 INSERT 하거나 갱신 대상을 잃지 않고, 실행 순서와 무관하게 행 1개(같은 PK)가 Work 에 남는다. 휴지통 이동(INBOX 제거 + TRASH 추가)도 같은 방식으로 TRASH 로 옮겨진다.
    - 옮길 곳이 없어 빠진 건수는 `deleted` 집계에 더한다.
- **Gmail 읽음·별표 변화 반영**(2026-12-13): `labelsAdded`/`labelsRemoved` 의 `labelIds` 에 `UNREAD`·`STARRED` 가 있으면 그 메일을 다시 조회해 upsert 한다(계정 범위 기존 행의 `is_read`·`is_starred` 가 갱신된다). 이전에는 바뀐 라벨이 폴더 id 와 일치할 때만 반영해 다른 기기에서 읽거나 별표한 상태가 b-hub 에 들어오지 않았다(`UNREAD`·`STARRED` 는 폴더로도 동기화하지 않는다). 그 밖의 라벨 추가는 종전대로 무시한다.
- **upsert 는 배치 단위**다(`mail-sync.ts` 의 `upsertMessagesFromProvider` → `compose/mail.ts` 의 `upsertMessages`). 배치 100건을 건별로 "SELECT → UPDATE/INSERT → 재조회" 하던 것을 아래 순서로 바꿨다.
    1. 배치의 `remoteMessageId` 전체를 `inArray` 로 **한 번에 SELECT**(identityScope 에 따라 계정 또는 계정+폴더 조건, `id` 오름차순)해 기존 행 id 맵을 만든다.
    2. 기존 행이 없는 것만 INSERT 한다(행마다 1문, 가변 필드 `onDuplicateKeyUpdate` 동반 — **다중행 INSERT 로는 합치지 않았다**).
    3. 새로 넣은 `remoteMessageId` 들을 다시 한 번에 SELECT 해 PK 를 회수한다. account 스코프에서 같은 식별자의 행이 둘 이상이면 **가장 작은 id 만 남기고 나머지를 한 번의 `inArray` DELETE 로 정리**한다(라벨 이동으로 생긴 중복 행 정리 — 종전과 같은 규칙).
    4. 기존 행은 가변 필드(`subject`·`bodyHtml`·`bodyText`·`snippet`·`isRead`·`isStarred`·`isDraft`·`hasAttachments`·`threadId`·`messageIdHeader`·`inReplyTo`·`referencesHeader`)만 PK 기준으로 UPDATE 한다. 폴더·원격 id 는 건드리지 않는다.
    - 반환값은 메시지 순서대로 `{ id, isNew }` 배열이며, `added`/`updated` 집계 의미는 그대로다. 예전 구현이 반환하던 "저장된 메시지 행 전체" 는 더 이상 읽지 않는다(재조회 제거).
    - 배치 중간에 이벤트루프를 양보하던 `yieldEventLoop`(10건마다 `setTimeout(0)`)는 제거됐다 — 쿼리 왕복 자체가 배치화되면서 필요 없어졌다.
- **첨부는 배치 다중행 upsert** 다: 메시지 upsert 로 확정된 PK 를 붙여 배치 전체의 첨부를 모은 뒤 `upsertAttachments` 가 **단일 다중행 INSERT … ON DUPLICATE KEY UPDATE**(`values(...)` 로 `filename`·`mime_type`·`size_bytes`·`content_id`·`is_inline` 갱신)로 넣는다. 이전처럼 첨부 1건마다 INSERT + 재조회 하지 않으며, 반환값도 쓰지 않는다.
- **`isInline` 은 "본문이 `cid:` 로 참조하는 파트" 만 true**(2026-12-13, 계약 K-3). 이전에는 Gmail 이 Content-ID 만 있으면, IMAP 이 `Content-Disposition: inline` 이면 inline 으로 저장해, Content-ID 가 붙은 일반 첨부(Gmail 웹·Outlook)나 Apple Mail 이 inline 으로 보낸 PDF 가 상세 화면에서 사라졌다.
    - Gmail(`gmail-helpers.ts` `getAttachments(payload, html)`): Content-ID 가 있고, `Content-Disposition` 이 `attachment` 가 아니고, 본문 HTML 이 `cid:<contentId>` 로 참조할 때만 true. 참조 추출은 `lib/mail-utils.ts` 의 `extractReferencedContentIds`(원값과 퍼센트 디코딩 값). Content-ID 헤더가 없으면 `contentId` 는 `''` 가 아니라 `null` 이다.
    - IMAP(`imap-provider.ts`): mailparser `simpleParser` 결과의 `attachments[].related`(Content-ID 가 있고 `multipart/related` 안에 있는 파트)를 cid 로 대응시켜, bodyStructure 노드의 Content-ID 가 그 집합에 있을 때만 true. mailparser 가 저장 HTML 의 `cid:` 를 data URI 로 바꾸므로 HTML 문자열로는 판정할 수 없다. 원문(`source`)이 없으면 false.
    - `hasAttachments` 는 **inline 이 아닌 첨부가 있을 때만** true 다(`mail-sync.ts`). 서명 로고만 있는 메일에 클립 아이콘이 뜨거나 `hasAttachment` 검색에 걸리던 것을 막는다.
    - 기존 행은 다시 동기화될 때 바로잡힌다: `is_inline`·`content_id` 는 `upsertAttachments` 의, `has_attachments` 는 메시지 upsert 의 갱신 대상이다. 증분 동기화는 옛 메일을 다시 받지 않으므로, 이미 저장된 메일은 그 메일이 다시 조회되기 전까지(Gmail 라벨·읽음 변화, historical 재동기화 등) 옛 값이다. 백필은 하지 않았다.
- **Gmail HTML 전용 메일의 `bodyText`**(2026-12-13): `parseMessage` 가 text/plain 파트가 없으면 `htmlToPlainText(html)` 로 `bodyText` 를 만든다. 검색(FULLTEXT `subject, body_text` 또는 LIKE)이 HTML 전용 메일의 본문을 찾지 못하던 것을 막는다(IMAP 은 mailparser 가 이미 만들어 준다). `snippet` 은 Gmail 값 그대로다. 기존 행은 위와 같이 재동기화 때 바뀐다.
- **historical(`syncHistorical`)**: `mail_sync_sessions` 기반 과거 메일 역방향 배치. 대상 폴더=지정 folderId 또는 inbox. `fetchMessages({direction:'backward', batchSize, cursor})` → 세션 `synced_count`/`cursor`/`total_estimate` 갱신, 남은 커서 있으면 `paused` 없으면 `completed`. 응답에 `hasMore`·`cursor`·진행 수치 포함.
- **historical 의 폴더 소유·세션 커서 규칙**(`mail-sync.ts:338·340`): ① 대상 폴더는 `folder.accountId !== accountId` 면 `MAIL_FOLDER_NOT_FOUND` 다 — 다른 계정의 folderId 를 넘겨 남의 폴더를 동기화 대상으로 삼을 수 없다(로컬 폴더·미존재도 같은 코드). ② 재개할 활성 세션이 있어도 `session.folderId !== targetFolderId` 면 그 세션을 무시하고(`session = null`) 새 세션을 만든다. 폴더 A 의 UID 커서를 폴더 B 배치에 그대로 물려 엉뚱한 구간을 읽던 경로를 막는다.
- **커서 의미**: Gmail=incremental 은 History API `historyId`, backward 는 messages.list `pageToken`. IMAP=UID 숫자(forward `UID+1:*`, backward `1:UID-1`). 커서는 폴더별 `mail_folders.sync_cursor` 가 1차, `mail_accounts.sync_cursor` 는 fallback.
- **Gmail backward 커서는 목록 조회 전에 확보**한다(`gmail-provider.ts`). `/profile` 의 `historyId` 를 `messages.list` **이전에** 읽어 그 값을 `newSyncCursor` 로 돌려주므로, 조회 도중 도착한 메일이 다음 incremental 에서 누락되지 않는다.
- **IMAP 배치 정렬**: `${lastUid + 1}:*` 범위는 새 메일이 없어도 최신 1건을 돌려주므로, fetch 결과를 커서 기준(`forward` 는 `uid > lastUid`, `backward` 는 `uid < lastUid`)으로 한 번 더 거른다. 걸러진 후보는 **forward incremental 이면 UID 오름차순**(오래된 새 메일부터 처리해 커서가 건너뛰지 않도록), 그 외(초기·backward)는 내림차순으로 정렬해 `batchSize` 만큼 자른다. backward 의 `hasMore` 판정도 걸러진 후보 수 기준이다.

### 메시지 조회·thread 묶기

- 목록/검색/발신자/스레드는 모두 `compose/mail.ts` 의 Drizzle 쿼리(`mailMessageDb`)에서 사용자 소유 계정 id 로 스코프를 걸어(단건이면 소유 확인 후 `accountId` 고정, 없으면 사용자 전체 계정) 소유권을 검증한다(스레드는 서비스단 `accountService.getById` 로 선검증). 상세(`getById`)는 첨부 포함, 안읽음이면 `applyFlagAction(markRead, { remoteSync: 'background' })` 를 부른다 — **로컬 `mail_messages.is_read` 갱신은 응답 전에 `await`** 하고, provider 원격 반영(IMAP `\\Seen`·Gmail label)만 비동기로 남긴다. 서버리스에서 응답 후 실행이 끊겨 읽음 상태가 유실되던 경로를 막되, IMAP 왕복 지연은 응답에 얹지 않는다.
- **읽음 처리 끄기**(2026-12-13, 계약 K-2): `GET /api/mail/messages/:messageId?markRead=false` 면 `getById(userId, id, { markRead: false })` 로 읽음 처리를 건너뛴다. 쿼리는 `mailMessageDetailQuerySchema`(`z.stringbool({ truthy: ['true'], falsy: ['false'], case: 'sensitive' }).default(true)`)라 `'true'`·`'false'` 외의 값(`'0'`·`'yes'`·`'FALSE'` 등)은 400 이다. 생략·`true` 는 종전과 같다. mail 프런트의 AI 컨텍스트 수집이 열지 않은 메일을 대량으로 읽음 처리하던 것을 막기 위한 옵션이다. 서비스 내부 호출(`reply`·`forward`·`downloadAttachment` 의 `getById`)은 기본값(읽음 처리)을 유지한다.
- **일괄 플래그·이동·삭제는 존재하고 소유한 id 만 처리한다**(2026-12-13). `applyFlagAction`(읽음·안읽음·별표)·`moveToFolder`·`deleteMessages` 는 `getAccountIdsByMessageIds` 가 돌려준 행만 대상으로 `updateFlags`·`moveMessages`·`deleteMessages` 를 부른다. 하나도 없을 때만 `MAIL_MESSAGE_NOT_FOUND`(404) 다. 이전에는 개수가 요청과 다르면(동기화로 지워진 id 하나, 같은 id 중복) 전체가 404 로 실패했다. 소유하지 않은 id 와 사라진 id 는 구분하지 않고 조용히 건너뛴다(정보 노출 없음). 응답 `{ updated: true }`·`{ deleted: true }` 는 그대로라, 일부만 반영돼도 성공 응답이다.
- **이동은 계정이 섞이면 거부한다**(2026-12-13 보완). `moveToFolder` 는 찾은 메일 가운데 하나라도 대상 폴더의 계정과 다르면 `MAIL_FOLDER_NOT_FOUND`(404) 를 던지고, 원격 이동·`moveMessages`·카운트 재계산을 하지 않는다. 이전에는 "대상 폴더 계정이 선택된 메일 계정 중 하나인가" 만 봐서, 계정 A 메일 + 계정 B 메일을 B 폴더로 옮기면 A 메일까지 DB 에서 B 의 폴더로 옮겨졌다(원격 이동 실패는 `captureException` 으로 삼켜짐). 없는 id 를 건너뛰는 위 규칙은 그대로라, 계정 판정은 찾은 행끼리만 한다.
- **목록·검색 정렬의 동률 고정**(2026-12-13 보완). `compose/mail.ts` 의 `list` 는 `received_at desc, id desc`, `search` 는 q 가 없거나 LIKE 폴백이면 `received_at desc, id desc`, FULLTEXT 면 `관련도 desc, received_at desc, id desc` 로 정렬한다. 같은 `received_at`(같은 초에 들어온 메일, `null` 행)끼리 순서가 정해지지 않아 offset 페이지 사이에서 같은 메일이 두 번 나오거나 빠지던 것을 막는다. 응답 모양은 그대로다. PK 를 마지막 키로 더한 것이라 새 인덱스는 두지 않았다(InnoDB 보조 인덱스는 끝에 PK 를 품는다 — 실제 실행 계획은 EXPLAIN 으로 확인하지 않았다). 스레드(`sent_at` asc)·발신자 목록 정렬은 바꾸지 않았다.
- **전체 읽음(`markAllRead`)은 DB 를 먼저 확정한다**(2026-12-13). 안읽은 행 전부를 `updateFlags` 로 읽음 처리하고 폴더 카운트를 다시 센 **뒤에** provider 연결 → 폴더별 `markRead` 를 await 한다(실패는 `captureException`, 응답은 성공). 이전에는 원격 반영을 다 끝낸 뒤 DB 를 갱신해, 안읽음 수천 건(Gmail 은 메시지마다 `/modify` 1회)에서 함수 시간 한도에 걸리면 아무것도 저장되지 않았다. 상세 조회와 같은 "로컬 우선" 순서다. 원격 반영이 중간에 끊기면 로컬은 읽음, 원격은 일부만 읽음으로 남는다(주의사항 참조).
- **thread_id 산출**: Gmail 은 native `raw.threadId` 를 그대로 사용. IMAP 은 native thread 가 없어 `deriveThreadId({references, inReplyTo, messageIdHeader})` 로 도출(References 첫 토큰 > In-Reply-To > Message-ID 우선순위). IMAP envelope 에는 References 가 없어 fetch 쿼리에 `headers:['references']` 를 추가하고 `parseReferencesHeader` 로 파싱한다. 상세는 [../bug/mail-imap-thread-id.md](../bug/mail-imap-thread-id.md).
- `getThread(accountId, threadId)` 는 `mail_messages.thread_id` 가 같은 행을 `sent_at` 순으로 반환한다.

### 검색(`search`) — 본문·필터·정렬

- `search` 는 소유 계정 스코프 위에 구조화 필터(`fromAddress`/`toAddress` JSON 부분일치, `hasAttachment`/`isRead`/`isStarred`, `dateFrom`/`dateTo` = `received_at` 범위, `folderId`, `excludeJunk`)를 AND 로 얹는다. `excludeJunk`(기본 true)는 `type IN ('trash','spam')` 폴더의 메시지를 서브쿼리로 제외한다 — 정크 폴더 안에서 검색하려면 클라이언트가 `excludeJunk=false` 를 보낸다(`folderId` 와 독립).
- **본문 검색·정렬은 FULLTEXT ngram 인덱스 유무에 따라 갈린다.** `compose/mail.ts` 가 부팅 후 1회 `information_schema` 로 `ft_mail_messages_subject_body` 존재를 프로브(프로세스당 메모이즈)한다. **프로브 자체가 실패하면(일시적 DB 오류 등) 메모이즈를 되돌리고 `captureException` 한 뒤 `false` 를 반환**하므로, 다음 검색 요청에서 다시 프로브한다 — 한 번의 일시 오류로 프로세스 수명 내내 LIKE 폴백에 고착되지 않는다. 있으면 q 질의는 `MATCH(subject, body_text) AGAINST(q IN NATURAL LANGUAGE MODE)` + 관련도 desc·`received_at` desc·`id` desc 정렬. 없으면 `subject`/`body_text`/`snippet` 3열 `LIKE` + `received_at` desc·`id` desc 로 **안전 폴백**(500 없음). q 가 없으면 필터만으로 `received_at` desc·`id` desc.
- **인덱스는 drizzle 스키마 밖에서 관리한다**: drizzle 0.45.2 는 FULLTEXT·`WITH PARSER ngram` 을 표현 못 해 `db/schema.ts` 에 없다. `bun run scripts/mail-fulltext-index.ts`(멱등) 로 적용하면 다음 부팅부터 MATCH 경로로 승격. ngram 은 한국어 등 CJK 토크나이징에 필요(기본 파서는 공백 분절이라 한국어 미검색). `db:push` 는 이 인덱스를 관리하지 않으며, push 후 드롭될 수 있으면 스크립트를 재실행하고 앱을 재기동한다(재기동 시 프로브가 다시 감지).

### 별표 thread 전파 (커밋 f20afcf)

- `markStarred`/`unmarkStarred` 는 먼저 `expandToThreadMessageIds(messageIds, userId)` 로 대상을 확장한다. 확장 규칙: 소유권(userId) 검증된 메시지 집합에 대해, `thread_id` 가 있는 것은 같은 `(account_id, thread_id)` 의 모든 메일을 추가하고, `thread_id` 가 null 인 메일은 자기 자신만 유지. 확장된 id 로 `applyFlagAction` 실행(provider 플래그: IMAP `\\Flagged`, Gmail `STARRED` label + DB `is_starred`).
- 읽음/안읽음/이동/삭제 등 다른 플래그 동작은 thread 확장을 하지 않는다(개별 대상만).

### 첨부 다운로드

- `downloadAttachment(userId, messageId, attachmentId)`: 메시지 소유권 확인 → 첨부가 해당 메시지 소속인지 확인 → `r2_key` 캐시가 있으면 스토리지에서 먼저 시도(실패 시 provider 재요청) → provider 다운로드 → 성공분을 `mail/attachments/{messageId}/{attachmentId}/{filename}` 로 캐시 업로드 후 `r2_key` 저장.
- **IMAP 폴더 open 선행**: provider 에 `folder?.remoteFolderId` 를 넘기면 `imap.getMailboxLock(folderId)` 로 mailbox 를 연 뒤 `imap.download(uid, part)` 로 part 를 받는다(열지 않으면 UID 접근 불가).
- **응답 헤더(보안)**: 다운로드 라우트는 `Content-Disposition: attachment`(항상 다운로드 강제) + `X-Content-Type-Options: nosniff`(MIME 스니핑 차단)를 붙인다. HTML/SVG 첨부가 브라우저에서 인라인 실행되지 않도록 하기 위함.
- **파일 이름**(2026-12-13): `Content-Disposition: attachment; filename="<ASCII 대체>"; filename*=UTF-8''<RFC 5987 인코딩>`. ASCII 대체 이름은 `\x20-\x7e` 밖의 문자(한글·CR/LF 포함)를 `_` 로 바꾼 뒤 `sanitizeQuotedFilename`(`lib/mail-utils.ts`, Gmail 발송 첨부 헤더와 공용)으로 `"`·`\` 를 `_` 로 바꾼 값이고, `filename*` 는 `encodeURIComponent` 에 `'()*` 까지 퍼센트 인코딩한 값이다. 이전에는 퍼센트 인코딩 값을 일반 `filename` 에 넣어, `/manage` 의 직접 링크(`<a href>`)로 받으면 `%EB%B3%B4…pdf` 같은 이름으로 저장됐다. mail 웹앱은 blob + `download` 속성으로 상세 행의 이름을 쓰므로 영향이 없다.
- **stale Gmail attachment id 복구**: Gmail attachmentId 는 재조회 시 바뀔 수 있다. `downloadAttachmentViaProvider` 는 1차 다운로드 실패 시 `fetchMessageDetail` 로 현재 첨부 목록을 받아 `contentId`→`filename`→`size` 순으로 매칭(`matchAttachmentRef`)하고, 다른 remote id 를 찾으면 그 id 로 재시도한다.

### 발송·업로드

- **업로드(`mail-upload.ts`)**: MIME 정규식 검증. inline 은 이미지 MIME 화이트리스트 + magic bytes + 10MB 제한, 일반 첨부는 위험 MIME/확장자 차단 + 25MB 제한. `mail/uploads/{userId}/{uuid}/{filename}` 로 저장하고 `mail_uploads` 기록. `resolveForSend(ids, userId)` 가 발송 시 스토리지에서 내용을 내려받아 `ComposeAttachment[]` 로 만든다.
- **발송(`send`/`reply`/`forward`)**: `attachmentIds` 가 있으면 `resolveForSend` 로 첨부 해석 후 `provider.sendMessage`. 해석한 업로드는 이미 있는 `attachments`(전달의 원문 첨부) **뒤에 합친다**(이전에는 덮어썼다 — 외부 입력 스키마에는 `attachments` 가 없어 `send` 엔드포인트 동작은 같다). Gmail 은 raw MIME(멀티파트, base64url)을 `/messages/send` 로, IMAP 은 nodemailer SMTP 로 전송. `reply` 는 원본 `messageIdHeader`→In-Reply-To, `referencesHeader`+`messageIdHeader`→References 를 세팅하고 제목 `Re:`. `reply` 는 `to`/`cc` 배열을 그대로 받아 발송하므로 프론트가 원문 From/To/Cc 로 reply-all 대상을 계산해 넘길 수 있다(미지정 시 `to`=원문 발신자).
- **답장 스레드·제목**(2026-12-13, 계약 K-5): `reply` 는 원문 `thread_id` 를 내부 발송 자료형 `ComposeEmailData.threadId` 로 넘기고, Gmail provider 는 `/messages/send` 바디를 `{ raw, threadId }` 로 보내 원문 스레드에 붙인다(Gmail API 는 threadId + In-Reply-To/References + 같은 제목을 요구한다). IMAP provider 는 무시한다(IMAP 의 `thread_id` 는 References 에서 도출한 값). `threadId` 는 외부 입력 스키마(`mailComposeSchema`·`mailReplySchema`)에 없다. 제목은 원문이 이미 `re:`·`회신:`·`답장:`(답장) / `fwd:`·`fw:`·`전달:`(전달)로 시작하면(대소문자·콜론 앞 공백 무시) 접두를 다시 붙이지 않는다(`REPLY_SUBJECT_PREFIX_PATTERN`·`FORWARD_SUBJECT_PREFIX_PATTERN`). 답장에서 `Fwd: x` 는 `Re: Fwd: x` 가 된다.
- **전달 본문·첨부**(2026-12-13, 계약 K-4): `forward` 는 항상 `보낸 bodyHtml(없으면 '') + <br/><br/>---------- Forwarded message ----------<br/>From·Subject 머리 + 원문 본문` 으로 조립한다. 원문 본문은 `bodyHtml`, 없으면 `bodyText` 를 `escapeHtml` 하고 줄바꿈을 `<br/>` 로 바꾼 값이다. 요청 바디 모양은 그대로이고 `bodyHtml` 의 뜻이 "본문 전체 대체" 에서 "원문 위에 붙는 내 글" 로 바뀌었다(이전에는 `bodyHtml` 이 있으면 원문이 빠졌다 — mail 프런트·`/manage` 모두 `bodyHtml` 을 보내므로 원문이 전달되지 않았다).
    - 원문 첨부(`mail_attachments` 행 전부)를 `downloadAttachment` 로 순서대로 내려받아(R2 캐시 우선, 소유 확인·캐시 저장 동일) 싣는다. 원문 HTML 이 `cid:<contentId>` 로 참조하는 파트는 `ComposeAttachment.contentId` 를 달아 같은 Content-ID 의 인라인 파트로, 나머지는 일반 첨부로 보낸다. Gmail provider 는 인라인 파트가 있으면 `multipart/related`(본문 + 인라인 파트, `Content-ID`·`Content-Disposition: inline`)를 만들고 일반 첨부가 있으면 그것을 `multipart/mixed` 로 감싼다. `multipart/related` 의 Content-Type 에는 RFC 2387 의 `type` 파라미터로 루트 파트의 MIME 타입(`multipart/alternative`·`text/html`·`text/plain`)을 단다(2026-12-13 보완). 첨부 파트의 `name`·`filename` quoted-string 은 `sanitizeHeaderValue` 뒤 `sanitizeQuotedFilename` 으로 `"`·`\` 를 `_` 로 바꿔, 파일 이름이 따옴표를 닫거나 역슬래시로 다음 문자를 이스케이프하지 않게 한다(한글 등 나머지 문자는 그대로). IMAP provider 는 nodemailer 첨부의 `cid` 로 넘긴다(nodemailer 가 `multipart/related` 와 헤더 인코딩을 맡는다).
    - 사용자가 올린 첨부(`attachmentIds`)는 원문 첨부 뒤에 붙는다. **조립한 본문의 UTF-8 바이트 수(`Buffer.byteLength(forwardBody)`) + 업로드 + 원문 첨부의 합계가 `ATTACHMENT_MAX_SIZE`(25MB, `mail-upload.ts` 의 업로드 상한)를 넘으면 `MAIL_UPLOAD_TOO_LARGE`(413)** 로 발송하지 않는다(본문과 업로드를 먼저 더하고, 원문 첨부는 내려받으며 누적해 넘는 순간 멈춘다). 본문을 더한 것은 2026-12-13 보완이다 — IMAP 원문 HTML 은 mailparser 가 인라인 이미지를 data URI 로 바꿔 품고 있어, 첨부 합계만으로는 실제 메일 크기를 과소평가했다. base64 인코딩으로 늘어나는 크기와 text 대체본은 여전히 세지 않는다. 원문 첨부를 내려받지 못하면 그 오류(`MAIL_ATTACHMENT_DOWNLOAD_FAILED` 등)로 실패하고 발송하지 않는다 — 첨부가 조용히 빠진 메일이 나가지 않게 하기 위해서다.
- **plain-text 대체본(multipart/alternative)**: `bodyText` 미지정 시 `bodyHtml` 을 `htmlToPlainText`(`lib/mail-utils.ts`)로 변환해 text 파트를 자동 생성한다. Gmail 은 `multipart/alternative`(text/plain + text/html, 인라인 파트(`contentId`) 동반 시 `multipart/related`, 일반 첨부 동반 시 `multipart/mixed` 로 래핑), IMAP 은 nodemailer `text`+`html` 로 전송. 따라서 프론트는 `bodyHtml` 만 보내도 되고, `bodyText` 를 명시하면 그 값이 text 파트로 쓰인다.

### 임시보관(Drafts) — 로컬 전용 (`mail-draft.ts`)

- **v1 은 로컬 전용**이다. IMAP `APPEND`/Gmail draft API 로 원격 동기화하지 않고, `mail_messages` 에 `is_draft=true` 행으로만 저장한다. 별도 draft 테이블·컬럼은 없다(기존 메시지 스키마 재사용).
- **drafts 폴더 find-or-create**: 계정의 `type='drafts'` 폴더(가장 낮은 `id`)를 찾고, 없으면 로컬 drafts 폴더를 생성한다(`remote_folder_id='__local_drafts__'`, `name='Drafts'`, `type='drafts'`, `onDuplicateKeyUpdate` 로 경합 방어). 이후 실제 동기화가 provider 의 drafts 폴더(다른 `remote_folder_id`)를 별도로 만들 수 있어 계정당 drafts 폴더가 2개 공존할 수 있다(로컬 draft 는 항상 `__local_drafts__` 쪽).
- **생성(`createDraft`)**: 계정 소유권 검증(`accountService.getById`) → drafts 폴더 확보 → `remote_message_id='local-draft:{uuid}'`(계정 내 unique), `from`=계정 이메일, `is_read=true`·`is_starred=false`·`is_draft=true`·`has_attachments=false`, `received_at=now`(목록 정렬용), `sent_at=null`. `snippet` 은 `bodyText`(없으면 `htmlToPlainText(bodyHtml)`) 200자로 자동 생성. 폴더 카운트 재계산.
- **스레딩**: `inReplyTo`/`references` 를 직접 받거나 `replyToMessageId` 로 원본에서 도출(원본 소유권 검증, `in_reply_to`=원본 Message-ID, `references`=원본 References+Message-ID, `thread_id`=원본 thread). 명시 값이 도출 값보다 우선.
- **조회·재편집**: 별도 조회 엔드포인트 없음 — 기존 `GET /api/mail/messages`(폴더/계정 필터, `is_draft` 미필터라 자연 포함)·`GET /api/mail/messages/:id`(recipients·body 포함 상세)로 목록·재편집한다.
- **수정(`updateDraft`)/삭제(`deleteDraft`)**: 대상이 `is_draft=true` 이고 사용자 소유일 때만(아니면 `MAIL_MESSAGE_NOT_FOUND`). 수정은 전달된 필드만 부분 반영(body 변경 시 snippet 재계산). 삭제 후 폴더 카운트 재계산.
- **보내는 계정 바꾸기**(2026-12-13, 계약 K-7): `PUT /api/mail/drafts/:id` 의 선택 필드 `accountId`(양의 정수)가 지금 계정과 다르면, `accountService.getById` 로 소유를 확인하고(아니면 `MAIL_ACCOUNT_NOT_FOUND` 404, 아무것도 바꾸지 않음) 그 계정의 drafts 폴더(위 find-or-create 와 같은 규칙)를 확보한 뒤, 다른 필드와 함께 한 번의 UPDATE 로 `account_id`·`folder_id`·`from_address`(`{ name: 계정 displayName ?? '', address: 계정 email }`)를 바꾼다. 이어서 옮기기 전·후 두 폴더의 카운트를 다시 센다. 지금 계정과 같으면 폴더·보낸 사람은 건드리지 않는다. 응답(`formatDraft`) 모양은 그대로다. `thread_id`·`in_reply_to`·`references_header` 는 옮기지 않는다(다른 계정 원문에 대한 답장 draft 를 옮기면 그 값이 남는다).
- **발송 후 정리**: 발송은 프론트가 기존 `POST /api/mail/messages/send`(신규 draft) 또는 reply 엔드포인트로 하고, 발송 성공 후 `DELETE /api/mail/drafts/:id` 로 임시보관을 지운다. **주의**: `send` 바디(`mailComposeSchema`)는 `inReplyTo`/`references` 를 받지 않으므로, 답장 draft 를 send 로 보내면 스레딩 헤더가 유실된다 — 스레딩 유지가 필요하면 원본 기준 reply 엔드포인트를 쓴다(기존 send 계약은 미변경).

### 계정 서명(signature)

- `mail_accounts.signature`(text, nullable) = 계정별 서명. `mailAccountCreateSchema`/`mailAccountUpdateSchema` 로 입력(최대 10000자, update 는 `null` 로 초기화 가능), 계정 응답(`formatAccount`)에 `signature` 필드로 노출. 서버는 저장·노출만 하고 발송 본문에 자동 합성하지는 않는다(합성은 프론트 담당).

### 자격증명 암호화 (`lib/credential-crypto.ts`)

- 실제 구현은 공용 `lib/credential-crypto.ts` 의 `createCredentialCrypto` 에 있고, `mail-crypto.ts` 의 `createMailCrypto` 는 이를 그대로 감싼다(ai 도메인도 `AI_ENCRYPTION_KEY` 로 같은 구현을 재사용).
- `encrypt` 는 항상 v2: 랜덤 salt(16)로 `scrypt`(N=16384, r=8, p=1) 키 파생 → AES-256-GCM(iv 12, tag 16) → `v2:` + base64(salt|iv|tag|ct).
- `decrypt` 는 `v2:` 접두면 위 역순, 없으면 v1 legacy(키=encryptionKey 를 32바이트로 pad/truncate, base64 iv|tag|ct)로 복호화 → 구버전 데이터 호환.

### thread_id 백필 (`scripts/backfill-thread-id.ts`)

- 목적: `deriveThreadId`/onDuplicateKeyUpdate 도입 이전에 저장된(주로 IMAP) `thread_id=null` 메일을 채운다.
- 동작: 계정별 전 메일을 읽어 `lib/mail-thread.ts` 의 `computeThreadIds`(Message-ID/In-Reply-To/References 토큰 union-find 로 대화 그룹핑, root=가장 오래된 멤버의 Message-ID)로 thread_id 를 계산 → 기존 `thread_id` 가 없는 행만 500건 청크로 UPDATE. `--dry-run` 은 갱신 없이 대상 수만 출력. 실행: `bun run scripts/backfill-thread-id.ts [--dry-run]`.

## 환경변수

이 도메인이 쓰는 것만(상세·전체는 [../reference/env.md](../reference/env.md)).

| 변수 | 용도 | 비고 |
|---|---|---|
| `MAIL_ENCRYPTION_KEY` | 자격증명 암복호화 키 | `composeMail` 이 없으면 throw. `z.string().min(32).optional()` |
| `GOOGLE_CLIENT_ID` / `GOOGLE_CLIENT_SECRET` | Gmail OAuth 인가·토큰 교환/리프레시 | optional(미설정 시 OAuth 미동작) |
| `BETTER_AUTH_SECRET` | OAuth state HMAC 서명(`mail-oauth-connect`) | optional |
| `BASE_URL` | OAuth 콜백 URL(`{BASE_URL}/api/mail/accounts/connect/google/callback`) 구성 | `compose/index.ts` 에서 `baseUrl` 로 주입 |

## 에러 코드

`lib/error-code.ts` 의 `MAIL_*`(+ OAuth). 메시지는 `lib/error-message.ts`.

| 코드 | 소스에서 throw | 위치/비고 |
|---|---|---|
| `MAIL_ACCOUNT_NOT_FOUND` | O | 소유권 검증 실패 · 순서 저장의 계정 id 집합 불일치(`mail-account.ts` `reorder`) |
| `MAIL_ACCOUNT_LIMIT_EXCEEDED` | O | 계정 10개 초과 |
| `MAIL_FOLDER_NOT_FOUND` | O | 대상 폴더 없음 · 이동할 메일에 대상 폴더와 다른 계정 메일이 섞임(`mail-message.ts` `moveToFolder`) |
| `MAIL_MESSAGE_NOT_FOUND` | O | 메시지 없음/소유 불일치 |
| `MAIL_ATTACHMENT_NOT_FOUND` | O | 첨부 없음/불일치 |
| `MAIL_ATTACHMENT_DOWNLOAD_FAILED` | O | `mail-message.ts`(마스킹) |
| `MAIL_PROVIDER_ERROR` | O | `mail-sync.ts` 동기화 실패(마스킹) |
| `MAIL_SEND_FAILED` | O | `mail-message.ts` 발송 실패(마스킹) |
| `MAIL_CREDENTIALS_INVALID` | O | `mail-provider-factory.ts` 복호화/토큰 부재 |
| `MAIL_OAUTH_ACCOUNT_MISMATCH` | O | `mail-account.ts` better-auth 소유권 불일치 |
| `MAIL_OAUTH_STATE_INVALID` | O | state 검증/userId 불일치 |
| `MAIL_OAUTH_EXCHANGE_FAILED` | O | 토큰 교환/userinfo 실패 |
| `MAIL_UPLOAD_TOO_LARGE` | O | 크기 초과 · 전달의 본문 바이트 + 업로드 + 원문 첨부 합계가 25MB 초과(`mail-message.ts` `forward`) |
| `MAIL_UPLOAD_INVALID_TYPE` | O | MIME/magic bytes 불허 |
| `MAIL_UPLOAD_BLOCKED_EXTENSION` | O | 위험 확장자 |
| `MAIL_UPLOAD_NOT_FOUND` | O | 업로드 레코드 없음/소유 불일치 |
| `MAIL_CONNECTION_FAILED` | 미(OpenAPI 응답 선언만) | test 엔드포인트 문서용 |
| `MAIL_SYNC_IN_PROGRESS` | 미 | 코드/메시지만 정의 |
| `MAIL_ACCOUNT_ALREADY_EXISTS` | O | `mail-account.ts` create — `unique(user_id, email)` 위반(409) |
| `MAIL_BLOCKED_HOST` | 미 | host 차단은 DTO `safeHost` refine → `VALIDATION_ERROR` 로 표면화 |

## 테스트

`bun test`(부분: `bun test <경로>`). 관련 파일:

- dto: `tests/dto/mail/account.test.ts`(+signature, +순서 저장 스키마, +수정의 `displayName: null`), `message.test.ts`(+`markRead` 쿼리 `'true'`·`'false'` 만, +상세 첨부 `contentId`), `draft.test.ts`(+수정의 `accountId`), `folder.test.ts`, `sync.test.ts`, `attachment.test.ts`
- route: `tests/route/mail/account.test.ts`(+signature, +`PUT /order` 200·401·400·404·`/:accountId` 미충돌, +`PATCH` 의 `displayName: null`), `message.test.ts`(+`?markRead` 전달·400, +첨부 `filename`·`filename*`), `draft.test.ts`(+`accountId` 전달·400·404, 응답 키 불변), `folder.test.ts`, `sync.test.ts`, `upload.test.ts`
- compose: `tests/compose/mail.test.ts`(+계정 목록 ORDER BY, 새 계정 순서 값, reorder 의 바뀐 행만 UPDATE, +`relocateMessagesFromFolder` 의 잠금 SELECT·이동·삭제·충돌·묶음, +OAuth `upsertAccount` scope 합집합, +메시지 목록·검색(q 없음·LIKE·FULLTEXT) ORDER BY 의 마지막 `id` desc)
- service: `tests/service/domain/mail/mail-account.test.ts`(+signature, +reorder 집합 검증, +`displayName: null`), `mail-message.test.ts`(+`markRead: false`, +일부 id 없음·중복·0건 404, +이동·삭제 카운트 재계산, +전체 읽음 DB 우선 순서·원격 실패, +답장 `threadId`·접두 중복 방지, +전달 본문 순서·bodyText 이스케이프·원문 첨부 cid/일반·업로드 병합·25MB 상한(본문 UTF-8 바이트 포함)·첨부 실패 시 미발송, +`send` 첨부 병합, +계정이 섞인 이동 거부), `mail-draft.test.ts`(+`accountId` 로 계정·폴더·보낸 사람 변경, 폴더 생성, 소유 아님, 같은 계정), `mail-oauth-connect.test.ts`(+`include_granted_scopes`), `mail-provider-factory.test.ts`, `mail-sync.test.ts`(+원격 폴더 목록 기준 대상, +Gmail 라벨 제거 경우의 수 — 보관·다른 라벨에 남음·다른 폴더 행·같은 회차 제거+추가 두 순서·휴지통·실제 삭제·unique 충돌·반영 실패 시 커서 유지, 메모리 행 저장소로 결과 행을 검증, +inline 만 있는 메일의 `hasAttachments=false`), `mail-upload.test.ts`, `mail-crypto.test.ts`
- provider: `tests/service/domain/mail/providers/imap-provider.test.ts`(+`'error'` 리스너, +`\Noselect`·`\NonExistent` 제외, +실제 MIME 원문으로 related cid 파트만 inline·inline PDF 는 첨부, +발송 첨부 `cid`), `gmail-provider.test.ts`(+라벨 제거의 `removedFromFolder`·404→삭제·뺐다 붙임, +`UNREAD`·`STARRED` 재조회, +메시지 조회 404 건너뜀·503·403·네트워크는 실패·400·`parseMessage` 예외·JSON 아닌 응답은 기록 후 그 메시지만 건너뜀, +HTML 전용 `bodyText`, +cid 참조 기준 `isInline`, +발송 `threadId`·`multipart/related`(`type` 파라미터)·`multipart/mixed`·첨부 파일 이름의 `"`·`\` 치환), `gmail-helpers.test.ts`(+Content-ID 만으로는 inline 아님·`Content-Disposition: attachment`·`contentId` null)
- lib: `tests/lib/mail-utils.test.ts`(+`extractReferencedContentIds`, +`sanitizeQuotedFilename`), `tests/lib/mail-thread.test.ts`
- 어드민: `tests/page/admin/mail.test.ts`
- `/manage`: `tests/page/manage/mail-accounts.test.ts`(+연결 테스트 실패 시 `connection_failed` flash)

## 주의사항 / 함정

- **incremental 판정은 폴더의 `sync_cursor` 존재로 한다**(`mail-sync.ts`). 커서가 없으면 초기 동기화로 간주한다. 폴더 목록 fetch·upsert 자체는 두 경우 모두 수행하고, 초기 동기화에서만 폴더 카운트(`includeCounts`)를 함께 받는다.
- **원격에서 사라진 폴더의 DB 행은 남는다**(2026-12-13 결정 대기). 동기화 대상에서만 빠질 뿐 `GET /api/mail/folders` 에는 계속 보이고, 그 안의 메일 행도 그대로다. 정리(행 삭제 = 메일 cascade 삭제) 또는 비활성 표시(스키마 변경)는 사용자 결정 뒤에 한다. 같은 이름으로 다시 만든 IMAP 폴더는 `uid_validity` 비교가 없어 옛 `sync_cursor` 를 이어 쓴다.
- **Gmail 라벨 추가는 행의 폴더를 옮기지 않는다.** 계정 범위 upsert 는 기존 행의 `folder_id` 를 바꾸지 않으므로, 행이 Work 에 있는 메일에 TRASH 라벨이 붙어도(INBOX 라벨 제거가 함께 없으면) Work 에 남는다. 폴더 이동은 "행이 있는 폴더의 라벨이 빠졌을 때" 만 일어난다. 여러 라벨을 가진 메일이 한 폴더에만 보이는 것은 종전과 같은 한계다.
- **라벨 제거 판단은 메시지 재조회 1회를 더 쓴다.** 라벨이 빠진 메일마다 `messages.get(format=full)` 을 한 번 더 부르고, `UNREAD`·`STARRED` 변화도 재조회하므로 다른 기기에서 많이 읽으면 Gmail 호출 수가 늘어난다(폴더 병렬 × 15건 동시성은 그대로).
- **Gmail 일시 오류가 이제 동기화 실패로 보인다.** 메시지 조회의 401·403·429·5xx·네트워크 오류가 그 폴더를 실패시키므로(`allSettled` 로 다른 폴더 결과는 보존), mail 프런트의 `syncFailed` toast 가 일시 오류 때 늘 수 있다. 대신 메일을 조용히 잃지 않는다.
- **고정 오류가 나는 Gmail 메일은 건너뛴 채 커서가 전진한다.** 400 등 그 밖의 4xx·JSON 파싱 실패·`parseMessage` 예외는 Sentry 에만 남고, 그 메일은 Gmail 에서 다시 변화(라벨·읽음·별표)가 생기거나 historical 재동기화로 다시 조회되기 전까지 b-hub 에 들어오지 않는다. 폴더 하나가 매 회차 같은 메일 때문에 실패하는 것보다 낫다고 보고 고른 동작이다. 본문 수신 중 연결이 끊기는 오류는 HTTP 상태가 없어 일시 오류로 다시 던진다.
- **IMAP 메일을 전달하면 본문에 이미 박힌 이미지가 첨부로도 실린다.** mailparser 가 저장 HTML 의 `cid:` 를 data URI 로 바꿔 두므로, 전달 시 원문 HTML 에 `cid:` 참조가 남아 있지 않다. 그래서 IMAP 의 related 이미지(`isInline=true`)도 "본문이 참조하지 않는 파트" 로 보고 일반 첨부로 함께 보낸다(이미지가 본문 + 첨부에 두 번 보인다). Gmail 은 HTML 의 `cid:` 가 남아 있어 같은 Content-ID 의 인라인 파트로 간다. 25MB 합계에는 data URI 를 품은 본문 바이트도 들어가므로(2026-12-13 보완), 이미지가 많은 IMAP 뉴스레터는 이미지가 본문과 첨부에서 두 번 세져 상한에 더 일찍 걸린다.
- **전달은 원문 첨부마다 provider 를 한 번씩 연결한다.** `downloadAttachment` 를 첨부마다 순서대로 부르므로(R2 캐시가 없으면 IMAP 로그인 1회씩), 첨부가 많은 메일의 전달은 응답이 늦다. 첨부 하나라도 받지 못하면 전달 전체가 실패한다.
- **전체 읽음의 원격 반영이 끊기면 로컬과 원격이 어긋난다.** DB 는 먼저 읽음으로 확정되므로, 함수 시간 한도 등으로 원격 반영이 중간에 끊기면 Gmail·IMAP 서버에는 일부 메일이 안읽음으로 남는다. Gmail 증분 동기화는 history 의 `UNREAD` 라벨 변화만 다시 읽으므로, 원격에서 아무 변화가 없으면 로컬 읽음 상태가 유지된다(원격에서 그 메일을 다시 읽음/안읽음으로 바꾸면 그 값으로 맞춰진다). 호출 수 자체를 줄이는 Gmail `batchModify`·IMAP 일괄 STORE 는 P-10·P-11 과 함께 사용자 결정 대기다.
- **라벨 제거·실제 삭제 경로는 R2 첨부 캐시를 지우지 않는다.** `deleteMessagesByRemoteIds`·`relocateMessagesFromFolder` 의 행 삭제는 `deleteMessages` 와 달리 `r2_key` 오브젝트를 먼저 지우지 않는다(동기화 삭제 경로의 기존 한계와 같다).
- **`mail_accounts.sort_order` 는 2026-12-13 프로덕션 반영 완료다**(사용자가 `bun run db:push` 실행, "Changes applied"). 새 코드는 계정 목록 · insert 에서 이 컬럼을 읽고 쓰므로, 컬럼이 없는 DB(다른 환경)에 배포하면 계정 관련 쿼리가 실패한다. 컬럼만 먼저 추가한 상태는 기존 배포 코드와 호환된다(not null + default 0). 합의한 순서 `db:push`(사용자 실행) → `dev` 병합 가운데 앞 단계가 끝났다([../acknowledge/2026-12-13-mail-account-order.md](../acknowledge/2026-12-13-mail-account-order.md)).
- **목록의 첫 계정이 mail 프런트의 기본 계정이다.** 프런트는 URL 에 `accountId` 가 없을 때 `accounts[0]` 을 선택 계정으로 쓴다. 사용자가 순서를 바꿔 맨 위 계정이 달라지면 `/mail` 첫 진입 때 열리는 계정도 달라지는데, 이는 의도된 동작이다.
- **`mail_messages` unique 변경은 2026-09-07 프로덕션 반영 완료다.** 실제 DB 도 `db/schema.ts` 와 같은 `(account_id, folder_id, remote_message_id)` 3열 unique 이고, 같은 날 `idx_mail_messages_account_remote` 도 복원·반영됐다([../reference/db-schema.md](../reference/db-schema.md) 의 "2026-09-07 프로덕션 반영 이력"). 스키마와 DB 가 어긋나 보이면 [인덱스 소실 사례](../bug/2026-09-07-mail-sync-account-remote-index.md)처럼 접근 경로가 사라졌는지부터 확인한다.
- **IMAP thread 는 References 헤더가 있어야 안정적으로 묶인다.** envelope 에 References 가 없어 별도 fetch(`headers:['references']`)가 필요하고, `upsertMessage` 의 `onDuplicateKeyUpdate` set 에 `threadId`/`messageIdHeader`/`inReplyTo`/`referencesHeader` 가 포함되어야 재동기화 시 backfill 된다(과거 누락으로 인한 버그 이력: [../bug/mail-imap-thread-id.md](../bug/mail-imap-thread-id.md)).
- **Gmail attachmentId 는 불안정**하다. 캐시 miss 후 다운로드 실패 시 메시지 재조회로 remote id 를 다시 매칭(`downloadAttachmentViaProvider`)한다. IMAP 은 UID 안정적이나 다운로드 전 mailbox lock(폴더 open)이 선행되어야 한다.
- **provider 부작용은 best-effort**다. 플래그/이동/삭제 시 provider 호출을 `try/catch` 로 감싸 원격 실패해도 DB 상태는 갱신한다(로컬-원격 불일치 가능). 다만 삼키지 않고 `lib/sentry.ts` 의 `captureException` 으로 보고하며, provider 연결은 `finally` 에서 반드시 `disconnect()` 한다. 별표만 `expandToThreadMessageIds` 로 thread 전파한다.
- **삭제는 캐시된 첨부 오브젝트를 먼저 지운다.** `compose/mail.ts` 의 `deleteMessages` 는 대상 메시지의 `mail_attachments.r2_key` 가 있는 행을 모아 스토리지에서 삭제한 뒤(`storageService.del`, 실패는 `captureException`) `mail_messages` 행을 지운다. FK cascade 로 첨부 행이 함께 사라져 R2 오브젝트가 고아로 남던 경로를 막는다.
- **원격 플래그 반영은 계정당 연결 1회**다(`syncFlagActionToProvider` 의 `groupByAccount`). 계정 단위로 `getProvider` → `connect()` 한 뒤 **그 연결 안에서 폴더 그룹을 순회**하고, 마지막에 `finally` 로 `disconnect()` 한다. 여러 폴더에 걸친 읽음/별표 반영이 폴더 수만큼 IMAP 로그인·로그아웃을 반복하던 것을 없앤다. 폴더 하나가 실패해도 `captureException` 후 같은 연결로 다음 폴더를 계속 처리하고(전체가 중단되지 않는다), 계정 단위 실패는 종전처럼 바깥 `catch` 가 보고한다. provider 에 넘기는 인자(`remoteMessageId` 목록 + 그 폴더의 `remote_folder_id`)와 DB 갱신 결과는 같다.
- **이동·삭제는 여전히 계정+폴더 단위 그룹핑**이다(`groupByAccountFolder`). IMAP 은 UID 조작 전에 해당 mailbox 를 열어야 하므로, 각 그룹의 `remote_folder_id` 를 provider 에 넘겨 `runInMailbox`(`getMailboxLock` → 작업 → `release`)로 실행한다. `deleteMessage` 도 폴더 인자를 받아 같은 방식으로 `\\Deleted` 플래그 + `messageDelete` 를 UID 범위 한 번에 수행한다.
- **이동은 원격 UID 재매핑까지 반영**한다. IMAP `messageMove` 는 대상 mailbox 의 새 UID 매핑(`uidMap`)을 돌려주므로, 서비스는 이를 받아 `moveMessages`(`compose/mail.ts:601`)에 `{ messageId, remoteMessageId, uid }` 로 넘긴다. DB 반영은 **트랜잭션 1개** 안에서 항목별 순차 처리다.
    - 재매핑이 **있는** 항목: 대상 폴더에서 같은 새 `remote_message_id` 를 가진 다른 행을 지운 뒤, 옮기는 행의 `folder_id`·`remote_message_id`·`uid` 를 한 번에 갱신한다.
    - 재매핑이 **없는** 항목: 대상 폴더에 같은 `remote_message_id` 행이 이미 있으면 **옮기던 로컬 행을 지우고 대상 행을 보존**한다(그 메시지는 다음 동기화에서 대상 폴더 UID 로 다시 들어온다). 없으면 `folder_id` 만 갱신한다.
    - Gmail 은 계정 스코프라 폴더가 달라도 행이 하나뿐이므로 충돌이 없고 `folder_id` 만 갱신된다. 순차 처리라 한 배치 안에서 UID 가 겹쳐도 새 unique(`account_id`,`folder_id`,`remote_message_id`) 를 위반하지 않는다.
- **날짜 파싱 실패는 `null` 이다**: Gmail 의 `Date` 헤더·`internalDate`, IMAP 의 `envelope.date`·`internalDate` 는 `toValidDate`(`gmail-provider.ts:24-27`, `imap-provider.ts:18-21`)를 거친다. `new Date(...)` 가 `Invalid Date` 면 `null` 을 반환해 `sent_at`/`received_at` 이 `null` 로 저장된다. 이전에는 `Invalid Date` 가 그대로 INSERT 로 흘러가 그 배치 전체가 실패했다. 목록 정렬(`received_at desc`)에서 이런 행은 뒤로 밀린다.
- **`.eml` 첨부가 본문을 덮어쓰지 않는다**: Gmail payload 트리 순회(`gmail-helpers.ts:55-68`)가 `mimeType === 'message/rfc822'` 인 파트의 하위 `parts` 로는 **재귀하지 않는다**(`:65`). 메일에 다른 메일이 첨부된 경우 첨부된 메일의 `text/html`·`text/plain` 이 실제 본문을 덮어쓰던 문제를 막는다. 같은 mimeType 파트가 여러 개면 여전히 **마지막 값이 남는다**(`html`/`text` 는 단순 대입).
- **에러 메시지는 `maskProviderError` 로 IP/내부 호스트를 마스킹**해 노출을 막는다. 계정 생성 시 host 는 `isBlockedHost`(SSRF: localhost/사설 IPv4/IPv6·metadata 엔드포인트 등)로 DTO 단에서 차단된다.
- **`composeMail` 은 `MAIL_ENCRYPTION_KEY` 없으면 부팅 시 throw** 한다(선택적 서비스 stub 이 아니라 조립 단계에서 실패).
- **동기화 중에는 `lastSyncStatus` 가 `'running'`** 으로 보인다(`GET /api/mail/accounts`). mail 클라이언트는 `'error'`·`'success'` 만 구분하므로 그 사이에는 중립 배지로 표시된다. 동기화가 이미 진행 중일 때의 재호출은 오류가 아니라 **0 결과 성공 응답**이므로, 클라이언트가 "동기화됨" 으로 오해하지 않도록 응답의 카운트를 확인해야 한다.
- **`/manage/mail/sync` 의 `batchSize` 는 서버에서 클램프**된다(`dto/mail/sync.ts` 의 10..500, 기본 100). 어드민 폼이 임의 값을 보내도 API DTO 와 같은 범위로 좁혀진다.
- **4차 성능 배치에서 일부러 남긴 것들**: ① 발신자 목록(`getSenderList`)은 여전히 메시지 행을 읽어 앱에서 주소→이름 맵으로 접는다 — `GROUP BY` 로 바꾸면 "상위 N" 의 의미(대상 행 집합)가 달라져서 미적용. ② 메시지 INSERT 를 다중행 한 문장으로 합치는 것은 account 스코프 중복 정리·PK 회수 규칙과 얽혀 미적용(첨부만 다중행). ③ IMAP/Gmail **프로토콜 호출 자체를 줄이는 항목(P-10·P-11)은 사용자 결정 대기**로 손대지 않았다. ④ 발송 경로의 `provider.connect()`(SMTP 전 IMAP 로그인)도 자격 검증 경로가 바뀌므로 그대로 둔다. `mark-all-read` 는 이미 단일 UPDATE 라 변경 없음.
- 목록 정렬은 `received_at desc, id desc`, thread 조회는 `sent_at asc`. 스토리지 캐시 다운로드는 CDN public URL 이 아니라 S3 SDK 로 직접 조회한다(private 버킷 대응, `compose/mail.ts` 주석).

## 관련 문서

- [../bug/mail-imap-thread-id.md](../bug/mail-imap-thread-id.md) — IMAP thread_id derive 버그·해결
- [../bug/2026-12-13-mail-audit-sync-fixes.md](../bug/2026-12-13-mail-audit-sync-fixes.md) — 점검 수정 BE-2(동기화·프로바이더·계정) 항목별 증상·원인·해결·테스트
- [../bug/2026-12-13-mail-audit-message-fixes.md](../bug/2026-12-13-mail-audit-message-fixes.md) — 점검 수정 BE-3(메시지·발송·첨부, K-2·K-3·K-4·K-5·K-7) 항목별 증상·원인·해결·테스트
- [../reference/db-schema.md](../reference/db-schema.md) — 전체 스키마 레퍼런스
- [../reference/env.md](../reference/env.md) — 전체 환경변수
- [../hono-reference.md](../hono-reference.md) — route 팩토리·`withErrorHandling`·응답 헬퍼 패턴
- [../../AGENTS.md](../../AGENTS.md) — 계층 경계·절대 규칙 요약
