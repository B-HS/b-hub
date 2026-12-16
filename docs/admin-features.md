# Admin Features — 어드민 페이지 기능 맵

> 기준: 2026-12-16 (feat/blog-redesign-api @ 글 상태 필터 · 발행 토글 규칙 · TOOLS 관리 반영, 이전 2026-09-07 4차 배치) 코드 검증. 다루는 코드: `page/admin/**`, `page/manage/**`(공통 `readPage`·`resolveAdminSession`·`setRevealValue`/`takeRevealValue` 소비), `page/index.ts`, `index.ts`(루트 배선), `lib/sql-utils.ts`, `db/schema.ts`, `service/shared/api-token.ts`·`service/domain/metrics/token.ts`(Last used 표시 정밀도)

`db/schema.ts` 테이블 52개를 도메인별로 묶어 `page/admin/` 어드민 페이지로 매핑한다. 모든 페이지는 **SSR(Hono JSX) + 폼 POST → 303 리다이렉트** 패턴이다(CSR 없음). 어드민은 대체로 `service/`·`route/` 계층을 거치지 않고 전용 `page/admin/db.ts`(`AdminDb`) 어댑터로 Drizzle 을 직접 조회·변경한다. **예외: Metrics Tokens(§5.5)** 는 `AdminDb` 가 아니라 주입된 `metricsTokenService` 를 통해 조회·발급·폐기한다(로그·디바이스가 MongoDB 라 Drizzle 어댑터 밖).

- 스키마 전수: [reference/db-schema.md](./reference/db-schema.md) · API 엔드포인트 전수: [reference/api-endpoints.md](./reference/api-endpoints.md) (중복 서술하지 않고 이 문서는 어드민 UI 만 다룬다).
- 참고 수치(2026-07-02): `service/domain/` 서비스 팩토리 32개 + KMA mock 1개(10개 도메인), `route/` 라우트 팩토리 42개 / 라우트 파일 44개.

사이드바 그룹(`nav.ts` `NAV`): Overview · Identity · Blog · Social · Weather · Mail · Spotify · AI · Observability · Other.

---

## 0. Dashboard (`/admin`) — `dashboard.tsx`

- **Stat 카드 14개**(`counts()`): Users, Active Sessions(`session`), API Tokens(`apiToken`), Requests (24h)[delta `errors N`], Posts, Comments, Messages, Mail Accounts, Spotify Accounts, Calendar Events, Weather Logs(`weatherApiLog`), Log Errors (24h)[delta `events N`], Resumes, Drive Assets[delta `storageBytes` = `cloudAssets.size_bytes` 합].
    - `requests24h`/`errors24h` = `apiRequestLog` 최근 24h(에러 = `status_code >= 400`). `logErrors24h`/`logEvents24h` = `logEvents` 최근 24h(에러 = `severity >= 40`).
    - `counts()` 의 집계 쿼리는 **전부 `Promise.all` 로 동시에** 나간다(감사 P-01). 이전에는 한 줄씩 직렬 await 라 대시보드 응답이 쿼리 수만큼 누적됐다. 반환 객체·표시 값은 불변이며, 카드마다 조회 시점이 미세하게 다를 수 있다는 성질도 종전과 같다.
- **테이블 4개**: 최근 가입 사용자(5), 최근 API 요청(10, `apiRequestLog`), 최근 에러(5, `errorCode` not null), 최근 로그 이벤트 ERROR+(5, `logEvents` `severity >= 40`).
- 액션 없음(읽기 전용).

---

## 1. Users (`/admin/users`) — `user`, `session`, `account`, `apiRequestLog`

- **List**: Email(→상세) / Name / Role(badge) / Banned(badge) / TZ(`timezone`) / Quota(`storageQuotaBytes`) / Joined(`createdAt`). (이미지 썸네일 컬럼 없음)
- **Filter**: `q`(email·name), `role`(admin / user·null), `banned`(y=banned only / n=unbanned only), `size`.
- **Detail (`/:id`)**: 프로필 카드 + 인라인 폼 3개(Role 변경 · Ban 상태 reason/expires + Ban/Unban · Storage Quota bytes) + 연결된 계정(`account`: providerId/accountId/연결일) + 활성 세션(`session`: IP/UA/Created/Expires + 강제 만료, 하단 "모든 세션 강제 만료") + 최근 API 요청 20건(`apiRequestLog`).
- **Actions** (form POST → 303, `?flash=ok`):
    - `/admin/users/:id/role` — role(admin/user)
    - `/admin/users/:id/ban` — action=ban/unban + reason + expires. **ban 시 그 사용자의 세션을 전부 회수**한다(`revokeAllUserSessions`) — 밴 직후에도 기존 세션으로 계속 접근하던 구멍을 막는다. unban 은 회수하지 않는다. `expires` 는 `new Date(body.expires)` 로 파싱하고, **ban 이면서 결과가 `Invalid Date` 면 저장하지 않고 `?flash=err&code=validation` 으로 303**(`page/admin/pages/users.tsx:324-326`) — `Invalid Date` 가 그대로 컬럼에 들어가 500 나던 경로다. 빈 입력은 무기한(`null`)이다.
    - `/admin/users/:id/quota` — bytes. `parseIntOr(body.bytes, 0)` 결과가 **음수면 저장하지 않고 `?flash=err&code=validation` 303**(`page/admin/pages/users.tsx:335-336`). 이전에는 음수가 그대로 `storage_quota_bytes` 에 저장됐다. 비정수·비숫자 입력은 여전히 `parseIntOr` 의 폴백대로 조용히 `0` 이 된다.
    - `/admin/users/:id/sessions/:sid/revoke` — 세션 단건 만료
    - `/admin/users/:id/sessions/revoke-all` — 해당 사용자 전체 세션 만료

---

## 2. Sessions (`/admin/sessions`) — `session`

- **List**: User(→상세, `userEmail`) / IP / User Agent / Created / Expires + 강제 만료 / 전체 만료.
- **Filter**: `q`(email), `size`.
- **Actions**: `/admin/sessions/:id/revoke`, `/admin/sessions/user/:userId/revoke-all`.

---

## 3. API Tokens (`/admin/api/tokens`) — `apiToken`

- **List**: User(→상세) / Name / Token(`maskToken`) / Expires / Last used / Created + 취소.
- **Filter**: `q`(email·token name), `size`.
- **Action**: `/admin/api/tokens/:id/revoke`.

## 4. Request Logs (`/admin/api/logs`) — `apiRequestLog`

- **List**: Time / Method / Path / Status(badge: ≥500 dest, ≥400 outline, else success) / User(→상세, id 8자) / IP / ms(`durationMs`) / Error(`errorCode`). (읽기 전용)
- **Filter**: `path`, `status`, `userId`, `from`, `to`, `size`.

---

## 5. Log Events (`/admin/logs`) — `logEvents`

b-hub 통합 에러·이벤트 로그(서버 4xx·5xx 자동 캡처 + 디바이스 수집). 상세는 [logging.md](./logging.md).

- **List**: Time / Severity(badge: DEBUG/INFO/WARN/ERROR/FATAL, 임계 20/30/40/50) / Service / Error Code / Description(`errorDescription`) / Device(`deviceId`) / Resolved(`resolvedAt`) + 해소(미해소 행만).
- **Filter**: `service`, Min severity(`severity`: WARN+ 30 / ERROR+ 40 / FATAL 50), `deviceId`, Resolved(`unresolved`: All / Unresolved(y) / Resolved(n)), `from`, `to`, `size`.
- **Action**: `/admin/logs/:id/resolve` — `resolved_at` 기록(`?flash=ok`, "해소 처리되었습니다.").
- **Device keys**(`deviceKey`)는 어드민 페이지 없이 API(`/api/logs/device-keys`)로 관리.

## 5.5. Metrics Tokens (`/admin/metrics/tokens`) — `metricsToken`

시스템 모니터링(machboard) 수집·조회 토큰 발급/폐기. 데이터·흐름 정본은 [domains/metrics.md](./domains/metrics.md), 클라이언트 계약은 [metrics-client-contract.md](./metrics-client-contract.md). **`AdminDb` 가 아니라 주입된 `metricsTokenService`** 로 조회한다(`MONGODB_URI` 없으면 서비스 미주입 → 미구성 안내 렌더, 목록 빈 배열).

- **List**(`metricsTokenService.listAll`): Alias / Scope(badge: `admin`=destructive · `client`=secondary) / Daily limit(`dailyLimit`) / Expires(`expiresAt`) / Last used(`lastUsedAt`) / Status(badge: revoked=muted / active=success) / Created + 폐기(활성 행만). **필터 없음**(다른 어드민 리스트와 달리 `FilterBar` 미사용).
- **Create form**(configured 상태에서만 렌더): 별칭(`alias`, maxlength 100 required) · Scope select(`client`/`admin`) · 만료일(`expiresInDays`, number 1~3650, 빈값=무기한) · 일일 한도(`dailyLimit`, number, 빈값=기본 20000). `POST /admin/metrics/tokens` → 발급 후 **PRG**: 평문 토큰을 일회성 쿠키에 담고 `303` 으로 목록으로 돌려보내며, 다음 `GET` 이 쿠키를 읽어 **`RevealBanner`(manage/components) 로 1회 렌더**하고 즉시 쿠키를 지운다(§14 "일회성 노출 쿠키"). 별칭 누락 시 `?flash=err`(validation), 미구성 시 `?flash=err`(not_configured) 303.
- **Action**: `POST /admin/metrics/tokens/:id/revoke` — `revoke`(`revoked_at` 기록) 후 `?flash=ok` 303.
- 사이드바 위치: **Observability** 그룹(Log Events 아래, `nav.ts`).

---

## 6. Blog

### 6-1. Posts (`/admin/blog/posts`) — `posts`, `post_drafts`(left join), `categories`, `postTags`
- **List**: ID / Title / Category(badge, `categoryName`) / Views / Status(draft · scheduled · published 배지 + 작업본이 있으면 `작업본` 배지) / Flags(hidden / notice / no-comment) / Published(`published_at`) / Rev(`formatRevision`, 예 `3.2`) / Created. 상태는 저장값이 아니라 `derivePostStatus(row, now)` 로 계산하고, `hasDraft` 는 API 와 같은 `createHasDraftExpression()`(`lib/post-visibility.ts` 의 revising 조건 `EXISTS(post_drafts)`)이다. Rev 열의 작업본 번호는 `post_drafts` left join 으로 읽는다.
- **Filter**: `q`(title·body), `categoryId`, `tagId`, `status`(`draft`·`scheduled`·`published`·`hidden`·`revising`; 라벨 초안 · 예약 · 공개 · 숨김 · 작업본. `all` · 빈 값 · 알 수 없는 값은 무시. `scheduled` 는 `published_at` 이 NULL 인 발행 글도 포함해 상태 배지와 같다), `hidden`(y/n), `notice`(y/n), `size`. 예전 `published`(y/n) 쿼리는 `status` 로 대체돼 사라졌다. 상태 조건은 `lib/post-visibility.ts` 의 `createPostStatusCondition(status, now)` 한 곳에서 만든다.
- **Actions** (각 row): `/posts/:id/publish` · `/hide` · `/notice` · `/comments`(토글 `isPublished`/`isHide`/`isNotice`/`isComment`) · `/posts/:id/delete`. 발행 버튼 라벨은 draft 면 `publish`, scheduled 면 `cancel schedule`, published 면 `unpublish` 이고, 작업본이 있는 공개 글의 발행 취소에는 확인 문구가 붙는다. 토글이 실패하면 `?flash=err&code=validation`(발행 조건 미충족 — 서비스의 `VALIDATION_ERROR`) · `code=not_found`(서비스가 null) · `code=not_configured`(글 서비스 미배선)로 돌아온다.
- **토글은 글 서비스를 거친다**: 네 버튼 모두 `index.ts` 가 주입한 `composed.postService.toggleFlag(postId, flag)` 를 부른다(Metrics Tokens 처럼 서비스를 주입받는 예외 패턴, `page/admin/db.ts` 에는 글 토글이 없다). 서비스가 `runLockedPostWrite`(`posts` `FOR UPDATE` 트랜잭션) 안에서 현재 값을 읽어 뒤집은 `PUT /api/blog/posts/:id` 와 같은 처리를 하므로 검증 · 시각 · 작업본 합치기 · `updated_at` 규칙이 API 와 한 구현이다([domains/blog.md](./domains/blog.md) "게시글 쓰기 경로").
- **발행 토글 규칙**(`toggleFlag(postId, 'isPublished')`, `posts.revision` +1):
    - 초안 → 발행: 제목(trim 후 1자 이상) · 본문(trim 후 1자 이상) · 카테고리가 비어 있으면 거부(`validation`, API 발행과 같은 `assertPublishable`). `published_at` 은 `resolvePublishedAtOnPublish` 를 입력 시각 없이 호출해 기존 값이 `now` 이하면 그대로(예전에 공개된 적 있는 글), 아니면 `now`.
    - 공개 · 예약 → 발행 취소: `resolvePublishedAtOnUnpublish` — 미래 값(예약)이면 NULL, 아니면 첫 공개 시각 보존.
    - 작업본이 있으면 그 내용(제목 · 본문 · 카테고리 · 태그)을 본행에 합친 뒤 작업본을 지운다. 플래그(`isHide` · `isNotice` · `isComment`)는 합치지 않고 `posts` 값을 유지하며, 작업본 `tagIds` 가 NULL 이면 태그를 건드리지 않고, 없는 태그 id 는 뺀다.
- **`updated_at` 규칙**: 공지 · 숨김 · 댓글 허용 토글과 내용이 바뀌지 않는 발행 토글은 `updated_at` 을 바꾸지 않는다(`posts.revision` +1 만, `PUT /api/blog/posts/:id` 의 플래그 변경과 같다. 내용을 함께 쓰는 에디터의 `POST /:id/publish` · `unpublish` 는 언제나 `updated_at = now`). 작업본 내용을 본행에 합칠 때처럼 내용이 본행에 쓰일 때만 `updated_at` 이 갱신된다. `updated_at` 은 API 목록의 `updatedAt`(사이트맵 `lastModified`)이 되므로 플래그 토글이 수정일을 올리지 않게 한 것이다. 토글이 `revision` 을 올리므로 열려 있던 에디터는 다음 저장에서 409 를 받고 작업본은 `isStale` 이 된다.

### 6-2. Comments (`/admin/blog/comments`) — `comments`
- **List**: ID / Post(title 또는 `#postId`) / User(email 또는 id) / Comment / State(hidden/visible) / Created.
- **Filter**: `q`(본문), `postId`, `userId`, `hidden`(y/n), `size`.
- **Actions**: `/comments/:id/hide`(토글), `/comments/:id/delete`.

### 6-3. Categories (`/admin/blog/categories`) — `categories`
- **List**: ID / Name / Hidden + hide 토글. 상단에 새 카테고리 폼.
- **Actions**: `POST /admin/blog/categories`(생성, `name`), `POST /admin/blog/categories/:id/hide`(토글).

### 6-4. Tags (`/admin/blog/tags`) — `tags`
- **List**: ID / Tag + delete. 상단에 새 태그 폼.
- **Actions**: `POST /admin/blog/tags`(생성, `tag`), `POST /admin/blog/tags/:id/delete`.

### 6-5. Image Assets (`/admin/blog/images`) — `imageAssets`
- **List**: ID(8자) / R2 key / Bucket / MIME / Size / WxH(`width`×`height`) / Uploaded by(→user) / Created + delete.
- **Filter**: `q`(r2Key), `size`.
- **Action**: `/admin/blog/images/:id/delete` — DB 행 삭제 전에 R2 오브젝트(`imageAssets.r2Key`)도 지운다(§14 스토리지 삭제).
- 레거시 `images` 테이블은 어드민에 미노출(`imageAssets` 만 조회).

### 6-6. Tools (`/admin/blog/tools`) — `site_tools`
- 공개 API `GET /api/blog/tools` · `GET /api/blog/site-links` 의 원본 테이블을 관리한다(소개 `about` 와 TOOLS `tools` 두 section). bblog `/settings` 는 같은 테이블을 JSON API `PUT /api/blog/admin/site-links` 로 고친다. 파일은 `page/admin/pages/tools.tsx`(`createToolsRoute`), `page/admin/index.ts` 가 `/blog/tools` 에 마운트하고 `nav.ts` Blog 그룹에 `Tools` 항목이 있다.
- **List**: Section / Order(`sort_order`) / Slug / Label / URL / Icon / Hidden. `section` · `sort_order` · `id` 순으로 정렬. 상단에 추가 폼(Section 선택 포함, 기본 `tools`).
- **Actions**: `POST /admin/blog/tools`(추가, 새 행은 같은 section 의 `sort_order = max + 10`), `GET /admin/blog/tools/:id/edit`(수정 폼), `POST /:id/update`, `POST /:id/hide`(숨김 토글), `POST /:id/delete`, `POST /:id/up` · `/down`(위 · 아래 이동은 같은 section 안에서만. section 의 맨 위 행엔 up, 맨 아래 행엔 down 버튼이 없다).
- **검증**: `slug` `^[a-z0-9-]{1,50}$`, `label` trim 후 1 ~ 100자, `section` 은 `about` · `tools`, `href` 는 https(about 만 `mailto:` + 이메일 주소도 허용, 최대 500자. `javascript:` · `http` · 상대경로 거부), `icon` 은 `SITE_TOOL_ICONS` 22종 허용 목록. 실패는 `?flash=err&code=validation`(추가는 목록, 수정은 수정 화면), slug 중복은 `code=conflict`, 없는 id 는 `code=not_found`. 수정 화면에서 slug 도 바꿀 수 있다(자기 자신은 unique 검사에서 제외).
- **이동**: 전체를 `(sort_order, id)` 순서로 잠가 읽은 뒤 대상 행과 같은 section 의 행만 골라 두 행을 맞바꾸고 그 section 을 10 단위(10, 20, 30 …)로 다시 매긴다. 모든 행의 `sort_order` 가 0 이어도 동작한다.
- 공개 API 는 DTO(`siteToolResponseSchema` · `siteLinkResponseSchemas`)를 통과하지 못한 행을 응답에서 빼므로, 어드민에서 허용 목록 밖 아이콘이나 https 가 아닌 주소가 들어간 행(DB 를 직접 고친 경우)은 공개 목록에 나오지 않는다.

---

## 7. Social

### 7-1. Messages (`/admin/messages`) — `messages`, `messageImages`, `messageLikes`, `messageBookmarks`
- **List**: Time / User(email 또는 id) / Body(→상세) / Kind(reply / retweet / post) / Likes(`likesCount`) / Bookmarks(`bookmarksCount`) / State(deleted/live) + 액션.
- **Filter**: `q`(본문), `userId`, `includeDeleted`(y=포함), `size`.
- **Detail (`/:id`)**: 본문 카드(ID/User/Kind/State/Created + body) + 첨부 이미지(`messageImages`: order/r2Key/mime) + 좋아요(`messageLikes`) + 북마크(`messageBookmarks`).
- **Actions**: `/messages/:id/delete`(soft delete), `/messages/:id/restore`.

### 7-2. Follows (`/admin/messages/follows`) — `follows`
- **List**: Follower(→user) / Following(→user) / Since. (읽기 전용)

---

## 8. Weather (`/admin/weather`) — `weatherApiKey`, `weatherApiLog`, `weatherCurrent`, `weatherUltra`, `weatherShort`

### 8-1. API Keys (`/admin/weather/keys`)
- **List**: User(→상세) / Name / Token(`maskToken`) / Daily limit(`dailyLimit`) / Last used / Expires + 취소.
- **Filter**: `q`, `size`. **Action**: `/admin/weather/keys/:id/revoke`.

### 8-2. Request Logs (`/admin/weather/logs`)
- **List**: Time / Endpoint / Grid(`nx,ny`) / Status(badge) / ms / Error.
- **Filter**: `endpoint`, `status`, `userId`, `from`, `to`, `size`.

### 8-3. Forecast Cache (`/admin/weather/cache`)
- **Stat**: Current / Ultra / Short rows(`weatherCacheSummary`).
- **Grid table**: Grid(`nx, ny`) / Last base date / Last base time / Rows + drop.
- **Action**: `/admin/weather/cache/:nx/:ny/drop` — 격자 캐시 삭제.

---

## 9. Mail (`/admin/mail`) — `mailAccounts`, `mailMessages`, `mailSyncLogs`, `mailSyncSessions`, `mailUploads`

사이드바 순서: Accounts · Sync Sessions · Sync Logs · Messages · Uploads.

### 9-1. Accounts (`/admin/mail/accounts`)
- **List**: User(→상세) / Provider(badge) / Email / Active / Last sync(`lastSyncAt`) / Status(`lastSyncStatus`) / Connected + 활성·비활성 토글 · 동기화.
- **Filter**: `q`(email), `size`.
- **Actions**: `/accounts/:id/toggle`, `/accounts/:id/sync`(`triggerMailSync` 호출; 실패 시 `?flash=err`).

### 9-2. Sync Logs (`/admin/mail/sync-logs`)
- **List**: Time / Account / Type(`syncType`) / Status(badge: completed/failed/기타) / Added / Updated / Deleted / ms / Error(`errorMessage`).
- **Filter**: `accountId`, `status`, `size`.

### 9-3. Sync Sessions (`/admin/mail/sync-sessions`)
- **List**: Started / Account / Folder(`folderId`) / Type / Status(badge) / Progress(`syncedCount`/`totalEstimate`) / Last batch(`lastBatchAt`). (cursor 컬럼 없음)
- **Filter**: `status`, `size`.

### 9-4. Messages (`/admin/mail/messages`)
- **List**: Received / Account / Folder / Subject / From(`fromAddress` name<address>) / Flags(read·unread / attach). (읽기 전용)
- **Filter**: `accountId`, `q`(subject), `folderId`, `isRead`(y/n), `hasAttachments`(y/n), `size`.

### 9-5. Uploads (`/admin/mail/uploads`) — `mailUploads`
- **List**: User(→상세) / Filename / MIME / Size / R2 key / Inline(`isInline`) / Created + delete.
- **Filter**: `q`(filename), `size`. **Action**: `/mail/uploads/:id/delete` — DB 행 삭제 전에 R2 오브젝트(`mailUploads.r2Key`)도 지운다(§14 스토리지 삭제).

---

## 10. Spotify (`/admin/spotify`) — `spotifyAccounts`, `spotifyApiKeys`, `spotifyWidgetTokens`

- **Accounts (`/admin/spotify/accounts`)**: User(→상세) / Spotify ID / Display Name / Spotify email / Active / Connected. (읽기 전용, filter `q`·`size`)
- **API Keys (`/admin/spotify/keys`)**: User(id 12자→상세) / Spotify Acc(`spotifyAccountId`) / Name / Expires / Last used + 취소. Action `/spotify/keys/:id/revoke`.
- **Widget Tokens (`/admin/spotify/widget-tokens`)**: ID / User ID(→상세) / Spotify Acc / Name / Token(`maskToken`) / Active + 활성·비활성 토글. Action `/spotify/widget-tokens/:id/toggle`.

---

## 11. Resumes (`/admin/resumes`) — `resumes`

- **List**: ID(→상세) / User(→상세) / Type(badge) / Title / Visibility(public/private) / 작성일 + 공개 토글 · delete.
- **Filter**: `q`(title), `size`.
- **Detail (`/:id`)**: 메타 카드(ID/User/Type/Public/Created/Updated) + Data(`JSON.stringify` pretty view).
- **Actions**: `/resumes/:id/visibility`(`isPublic` 토글), `/resumes/:id/delete`.

---

## 12. Calendar (`/admin/calendar`) — `calendarGroup`, `calendarEvent`, `calendarSubscription`, `deletedCalendarEvent`

- **Events (`/admin/calendar/events`)**: User(→상세) / Summary / Start(`dtstart`) / End(`dtend`) / All day(`isAllDay`) / Group(`groupName`) / Status(badge: CANCELLED/TENTATIVE/기타). Filter `q`(summary)·`userId`·`from`·`to`·`size`. (읽기 전용)
- **Groups (`/admin/calendar/groups`)**: ID(8자) / User(→상세) / Name / Color(swatch+hex) / Order(`sortOrder`) / Visible / Created. (읽기 전용)
- **Subscriptions (`/admin/calendar/subscriptions`)**: User(→상세) / Name / Token(`maskToken`) / Active / Last access(`lastAccessedAt`) / CTag / Created + 취소(활성 행만). Action `/calendar/subscriptions/:id/revoke`.
- **Tombstones (`/admin/calendar/deleted`)**: User(→상세) / UID / Sync token(12자) / Deleted(`deletedAt`). 동기화 충돌 추적, 읽기 전용.

---

## 13. Drive (`/admin/drive`) — `cloudAssets`, `driveFolders`, `storageLifecycleLogs`

- **Assets (`/admin/drive/assets`)**: ID / User(→상세) / Original name / MIME / Size / Tier(`storageTiers` badge) / Status(`uploadStatus` badge) / Access(`accessCount`) / Last viewed / Created + delete. Filter `q`(filename)·`userId`·`tier`(L1/L2/L3)·`status`(ready/uploading/failed)·`size`. Action `/drive/assets/:id/delete` — DB 행 삭제 전에 `storage_tiers` 에 따라 L1(R2 `s3Key`)·L3(Google Drive `gdriveFileId`) 실물을 지운다(§14 스토리지 삭제).
- **Folders (`/admin/drive/folders`)**: ID(8자) / User(→상세) / Parent(`parentId` 8자) / Name / Created. (읽기 전용)
- **Lifecycle Logs (`/admin/drive/lifecycle-logs`)**: Time / Asset(`assetId`) / Action(badge) / Tier(`fromTier` → `toTier`) / Reason. Filter `assetId`·`size`.

---

## 13.5. AI (`/admin/ai`) — `aiProviders`, `aiSessions`, `aiPrompts`

`page/admin/pages/ai.tsx`. **자격증명(`credentials`)은 select 에서 제외돼 노출되지 않는다.**

- **Providers (`/admin/ai/providers`)**: User(email→id) / Provider(mono) / Auth(oauth·apikey) / Status(badge: active=success·reauth_required=destructive·disabled=muted) / Detail(`statusDetail`) / Name / Last used / Models fetched + 활성·비활성 토글 · 삭제. Filter `q`(email)·`provider`·`status`·`size`. Actions `/ai/providers/:id/status`(hidden `status`)·`/ai/providers/:id/delete`.
- **Sessions (`/admin/ai/sessions`)**: User / Provider / Model / Title / Feature(`featureKey`) / Last message / Created. Filter `q`·`provider`·`size`. (읽기 전용)
- **Prompts (`/admin/ai/prompts`)**: User / Name / Stage(badge) / Feature / Order(`sortOrder`) / Active / Created. Filter `q`(email·name)·`stage`·`size`. (읽기 전용)

---

## 14. 인증 · 정적 라우트

- **Guard**: `page/admin/guard.ts` `requireAdminPage(getSession)`. 각 도메인 라우트가 `app.use('*', requireAdminPage(...))` 로 게이팅(대시보드·오버뷰 포함 — 와일드카드라 미매칭 경로도 404 가 아니라 로그인 유도·403 으로 처리된다). 미인증 → `/admin/login?next=...`(303), `role !== 'admin'` → 403 HTML(`renderForbidden`). `getSession` 은 compose 의 `composed.getSession`(better-auth 세션 정규화).
- **세션 조회는 요청당 1회**다. `guard.ts` 의 `resolveAdminSession(c, getSession)` 이 결과를 요청 컨텍스트 변수 `adminSession` 에 캐시하고, 이후 가드·로그인 라우트는 캐시를 재사용한다. CSRF 가드가 파이프라인 앞에 있으므로 대개 그쪽이 먼저 채운다(`cacheAdminSession`). `null` 세션도 캐시되므로(값이 `undefined` 일 때만 조회) 미인증 요청도 1회로 끝난다.
- **Login (`/admin/login`)** — `login.tsx`:
    - `GET /admin/login` — 관리자면 `next` 로 303, 아니면 로그인 카드(Google/GitHub) 또는 비관리자 안내(CSRF 토큰이 붙은 로그아웃 폼).
    - `GET /admin/login/social/:provider`(`google`|`github`) — better-auth `signInSocial`, set-cookie 포워딩 후 302.
    - `GET /admin/login/logout` · `POST /admin/login/logout` — **같은 핸들러**로 `signOut` 후 302. GET 은 기존 링크·북마크 호환을 위해 유지하고, 비관리자 안내 카드의 로그아웃은 CSRF 토큰이 붙은 POST 폼을 쓴다.
- **Static**: `GET /admin/styles.css` — `ADMIN_DESIGN_TOKENS_CSS`(`styles.ts`) + 캐시 헤더. guard 밖.
- **CSRF**: `app.use('*', createAdminCsrfGuard({ getSession, secret: csrfSecret }))`(`csrf.ts`) — 모든 폼 POST 를 CSRF 토큰으로 보호. `contextStorage()` 이후 배선. `csrfSecret` 은 `BETTER_AUTH_SECRET`.
    - **fail-closed**: `csrfSecret` 이 없으면 상태 변경 메서드(`POST`·`PUT`·`PATCH`·`DELETE`)를 **403 `CSRF secret not configured`** 로 거부한다(이전에는 시크릿이 없으면 가드를 통째로 통과시켰다). GET 등 조회는 그대로 진행한다.
    - 토큰 형식 검사: `^[0-9a-f]{64}$`(HMAC-SHA256 hex) 을 만족해야 하고, 그다음 바이트 길이 비교 → `timingSafeEqual` 로 상수 시간 비교한다.
- **일회성 노출 쿠키(`hub_reveal`)**: 토큰·키 발급 POST 는 값을 담은 HTML 을 직접 렌더하지 않고 **PRG(POST → 303 → GET)** 로 돈다. `page/admin/guard.ts` 의 `setRevealValue(c, path, value)` 가 `hub_reveal` 쿠키를 세우고(`Path` = 그 발급 경로, `maxAge` 60초, `httpOnly`, `SameSite=Lax`, 프로덕션에서 `Secure`), 다음 GET 에서 `takeRevealValue(c, path)` 가 값을 읽고 **즉시 쿠키를 삭제**한다. 새로고침으로 POST 가 재실행돼 토큰이 중복 발급되던 문제가 사라지고, 값이 브라우저에 남는 창도 60초로 제한된다. 적용 대상 5곳 — 어드민 Metrics Tokens(§5.5)와 `/manage` 의 API 토큰·Weather 키·Spotify API 키·Spotify 위젯 토큰([manage-features.md](./manage-features.md)).
- **테마(다크모드)**: `GET /admin/theme?to=...&returnTo=...` — `ADMIN_THEME_COOKIE`(`theme.ts` `sanitizeTheme`) 설정 후 303. guard 밖. 라이트/다크 토큰은 `styles.ts`.
- **스토리지 삭제**: `createAdminDb(db, storage)` 의 두 번째 인자 `AdminStorage`(`{ deleteObject, deleteGdriveObject? }`)로 어드민 삭제가 실물까지 지운다. 대상 3종 — `deleteImageAsset`(R2 `r2Key`), `deleteMailUpload`(R2 `r2Key`), `deleteDriveAsset`(`storage_tiers` 에 `L1` 이 있으면 R2 `s3Key`, `L3` 가 있으면 Google Drive `gdriveFileId`). 실물 삭제 실패는 `captureException` 후 삼키고 DB 행 삭제는 그대로 진행한다(고아 오브젝트보다 DB 정합성 우선). `storage` 미주입이면 종전처럼 DB 행만 지운다.
- **컬러 렌더**: 캘린더 그룹 목록의 색상 점은 `^#[0-9a-f]{3,8}$`(대소문자 무관)을 통과한 값만 인라인 `style` 로 그린다(`pages/calendar.tsx`). 불합격 값은 점 없이 문자열만 표시해, 저장된 색상 값이 style 속성으로 새는 것을 막는다.
- 루트 배선(`index.ts`): `createPage({ admin: { getSession, db, auth, triggerMailSync, csrfSecret: BETTER_AUTH_SECRET, storage: { deleteObject, deleteGdriveObject } } })`, `securityHtmlPaths: ['/admin', '/manage']`. `storage` 는 `composed.storageService.del` 과 `composed.initGdriveStorage()` 로 구성한다. 사용자 셀프서비스 `/manage` 는 [manage-features.md](./manage-features.md).

---

## 15. 라우트 구조 요약

```
GET  /admin/styles.css                     → 디자인 토큰 CSS (guard 밖)
GET  /admin/login                          → 로그인/비관리자 안내
GET  /admin/login/social/:provider         → google|github OAuth 시작
GET  /admin/login/logout                   → 로그아웃 (링크·북마크 호환)
POST /admin/login/logout                   → 로그아웃 (CSRF 폼)
GET  /admin                                → dashboard
     /admin/users                          → list
       /:id                                → detail
       /:id/role                           → POST
       /:id/ban                            → POST
       /:id/quota                          → POST
       /:id/sessions/:sid/revoke           → POST
       /:id/sessions/revoke-all            → POST
     /admin/sessions                       → list
       /:id/revoke                         → POST
       /user/:userId/revoke-all            → POST
     /admin/api/tokens                     → list ( /:id/revoke POST )
     /admin/api/logs                       → list
     /admin/logs                           → list ( /:id/resolve POST )
     /admin/metrics/tokens                 → list + create(POST /) + /:id/revoke POST
     /admin/blog/posts                     → list ?status= ( /:id/publish|hide|notice|comments|delete POST )
     /admin/blog/comments                  → list ( /:id/hide|delete POST )
     /admin/blog/categories                → list + create(POST /) + /:id/hide POST
     /admin/blog/tags                       → list + create(POST /) + /:id/delete POST
     /admin/blog/images                    → list ( /:id/delete POST )
     /admin/blog/tools                     → list + create(POST /) ( /:id/edit GET, /:id/update|hide|delete|up|down POST )
     /admin/messages                       → list ( /:id/delete|restore POST )
       /:id                                → detail
     /admin/messages/follows               → list
     /admin/weather/keys                   → list ( /:id/revoke POST )
     /admin/weather/logs                   → list
     /admin/weather/cache                  → list ( /:nx/:ny/drop POST )
     /admin/mail/accounts                  → list ( /:id/toggle|sync POST )
     /admin/mail/sync-logs                 → list
     /admin/mail/sync-sessions             → list
     /admin/mail/messages                  → list
     /admin/mail/uploads                   → list ( /:id/delete POST )
     /admin/spotify/accounts               → list
     /admin/spotify/keys                   → list ( /:id/revoke POST )
     /admin/spotify/widget-tokens          → list ( /:id/toggle POST )
     /admin/resumes                        → list ( /:id/visibility|delete POST )
       /:id                                → detail (JSON view)
     /admin/calendar/groups                → list
     /admin/calendar/events                → list
     /admin/calendar/deleted               → list
     /admin/calendar/subscriptions         → list ( /:id/revoke POST )
     /admin/drive/assets                   → list ( /:id/delete POST )
     /admin/drive/folders                  → list
     /admin/drive/lifecycle-logs           → list
     /admin/ai/providers                   → list ( /:id/status|delete POST )
     /admin/ai/sessions                    → list
     /admin/ai/prompts                     → list
```

- 페이지 사이즈: `size` 쿼리(기본 20 또는 30, 도메인별 5~100/5~200 클램프). 페이지네이션은 `page` 쿼리.
- `page` 쿼리는 모든 목록에서 **`readPage`(`page/admin/format.ts:44`)로 정규화**된다: `readPage = Math.max(1, parseIntOr(v, 1))` 이므로 `0`·음수·비정수·비숫자 문자열이 전부 1 로 떨어진다. 이전에는 `parseIntOr(c.req.query('page'), 1)` 를 그대로 써서 `?page=-3` 이 음수 `OFFSET` 을 만들어 SQL 오류로 500 이 났다. 어드민 `page/admin/pages/` 13개 파일 + `page/manage/pages/` 3개 파일에서 총 32곳이 이 함수를 쓴다.
- 대부분 액션은 처리 후 `returnTo`(또는 기본 경로)에 `?flash=ok` 를 붙여 303 → 페이지가 배너 렌더. mail sync 실패만 `?flash=err`.

---

## 16. 데이터 액세스 정책

- 어드민 전용 어댑터 `page/admin/db.ts`(`AdminDb = ReturnType<typeof createAdminDb>`). `getDb()` Drizzle 인스턴스로 `select`/`update`/`delete` 직접 실행, **사용자 범위 필터 없음**(전 사용자 데이터 조회). 계층상 `service/`·`route/` 를 우회하는 유일한 예외.
- **목록은 count 와 행 select 를 병렬로 실행한다**(감사 P-01). 총건수를 함께 내는 목록 함수는 전부 `const [[{ c }], rows] = await Promise.all([...])` 형태이고(페이지네이션이 없는 `listTags` 등은 종전대로 단일 select), 대시보드 `counts()` 도 마찬가지다(§0). 두 쿼리가 같은 스냅샷이 아니라 조회 중 삽입·삭제가 겹치면 `total`(페이지네이션)과 페이지 행이 미세하게 어긋날 수 있는데, 이는 직렬 실행 때도 있던 성질이다. 렌더 결과·정렬·필터는 불변이다.
- **토글 액션은 단일 UPDATE 다**(감사 P-22). `toggleCommentHide`·`toggleCategoryHide`·`toggleMailAccount`·`toggleSpotifyWidgetToken`·`toggleResumeVisibility` 5곳이 "SELECT 로 현재 값을 읽고 → 반전값을 UPDATE" 대신 `set({ flag: not(column) })` 한 문장으로 뒤집는다. 읽고-쓰기 사이의 경합이 사라지고, 대상 행이 없으면 이전의 early return 대신 **0행 UPDATE** 로 끝난다(화면 결과는 종전과 같다 — 어느 쪽이든 변화 없이 303). `updated_at` 갱신 여부는 테이블별로 종전과 동일하다. 글(`posts`)의 네 토글은 2026-12-16 독립 리뷰 반영으로 `page/admin/db.ts` 에서 빠져 글 서비스 `toggleFlag`(잠금 트랜잭션 안에서 읽고 뒤집기)로 옮겼다(§6-1). 관리자 클릭 한 번에 SELECT · UPDATE 가 한 트랜잭션에서 도는 비용은 무시할 수준이고, 발행 규칙을 API 와 한 곳에 두는 쪽을 택했다.
- **`getMessageLikes` 에는 LIMIT 을 붙이지 않았다**: 메시지 상세의 좋아요·북마크 목록은 전건을 그대로 렌더한다(상한을 두면 화면에 보이는 목록이 잘리므로 4차 감사에서 제외).
- **`Last used` 열은 5분 정밀도다**: API Tokens(§3)·Metrics Tokens(§5.5)의 `last_used_at` 은 직전 갱신에서 5분이 지났을 때만 UPDATE 된다(감사 P-07, `service/shared/api-token.ts`·`service/domain/metrics/token.ts`). 캘린더 구독의 `Last access`(§12)도 같은 규칙이다. Weather 키(§8-1)의 `Last used` 는 매 요청 갱신으로 종전과 같다.
- **검색어 `q` 는 LIKE 이스케이프를 거친다.** `page/admin/db.ts` 의 `likeContains(term) = '%' + escapeLikePattern(term) + '%'`(`lib/sql-utils.ts`)를 22곳의 `q` 조건이 모두 사용한다. `%`·`_` 를 그대로 넣던 이전 방식에서는 `%` 한 글자로 전체 스캔을 유발하거나 의도와 다른 행이 매칭됐다. 파라미터 바인딩은 종전과 같아 SQL injection 위험은 없었다.
- 인가는 미들웨어가 아니라 페이지 그룹별 `requireAdminPage` 게이트(`guard.ts`). `middleware/require-admin.ts` 의 `requireAdmin` 은 JSON 에러(`createAppError`)를 던지는 API용 어드민 게이트로 어드민 페이지 게이트와는 별개다(현재 라우터엔 미배선 — 정의·테스트만 존재. `route/blog/*` admin 엔드포인트는 각자 인라인 `requireAdmin` 헬퍼를 씀).
- 어드민 응답은 HTML 이라 JSON `errorHandler` 대신 `renderForbidden`(403 HTML) 로 권한 거부를 처리한다.

---

## 17. 공통 컴포넌트 (`components.tsx`)

| 컴포넌트 | 역할 |
|---|---|
| `AdminShell` | 외곽(사이드바 `NAV` + 토바 + breadcrumbs + flash 배너). props: `title`·`subtitle`·`user`·`currentPath`·`breadcrumbs`·`flash`. |
| `DataTable<T>` | 도메인 무관 list(`columns`·`rows`·`rowKey`·`empty`). |
| `Pagination` | `page`·`pageSize`·`total`·`baseQuery`·`basePath` — query 보존 이전/다음. |
| `FilterBar` | `action`·`fields`(text/select/number/date)·`hidden` — query string ↔ GET 폼. |
| `Badge` | 상태 표시. kind: `default`/`secondary`/`outline`/`success`/`muted`/`destructive`(어드민 전용 컴포넌트 — 토큰은 `page/admin/styles.ts` 의 `.badge.*`, [hono-reference.md](./hono-reference.md) 어드민 CSS 소유. 소비자 프론트 [DESIGN.md](./DESIGN.md) 의 shadcn Badge 4종과 별개). |
| `RowAction` | 단건 POST 폼(`action`·`label`·`variant`·`confirm`·`hidden`·`returnTo`). `confirm`(또는 `variant='destructive'` 의 기본 문구)은 `data-confirm` 속성으로 렌더되고, `ADMIN_CONFIRM_SCRIPT`(submit 이벤트 인터셉트 → `window.confirm`)가 확인창을 띄운다. |
| `Stat` | 대시보드 카드(`label`·`value`·`delta`). |

---

## 18. 파일 맵 (`page/admin/`)

| 파일 | 역할 |
|---|---|
| `index.ts` | `createAdminRoute` — `styles.css`·`login`·각 도메인 라우트 마운트. `adminDb`(없으면 `db` 로 `createAdminDb`) 조립, `triggerMailSync` 주입. `metricsTokenService?`(optional)를 받아 `/metrics/tokens` 마운트(루트 `index.ts` 가 `composed.metricsTokenService` 주입). |
| `nav.ts` | 사이드바 `NAV`(10개 그룹) + `isActivePath`. Observability 그룹에 Log Events·Metrics Tokens. |
| `guard.ts` | `requireAdminPage` 게이트, `AdminSessionUser`/`AdminSession`/`AdminGetSession`/`AdminContext` 타입, `renderForbidden`, 요청당 세션 캐시(`resolveAdminSession`·`cacheAdminSession`), 일회성 노출 쿠키(`REVEAL_COOKIE_NAME`·`setRevealValue`·`takeRevealValue`). `/manage` 도 공유. |
| `csrf.ts` | `createAdminCsrfGuard` — 폼 POST CSRF 토큰 검증(가드, 시크릿 미설정 시 상태 변경 403 fail-closed). `/manage` 도 공유. |
| `theme.ts` | `ADMIN_THEME_COOKIE`·`THEME_COOKIE_MAX_AGE`·`sanitizeTheme` — 라이트/다크 테마 쿠키. |
| `db.ts` | `AdminDb` 어댑터 — 전 도메인 list/get/count/toggle/delete/revoke Drizzle 쿼리(전수) + `likeContains`(검색어 LIKE 이스케이프). 목록은 count/select 병렬(`Promise.all`), 토글은 `not(column)` 단일 UPDATE(§16). |
| `components.tsx` | 공통 JSX 컴포넌트(§17). |
| `dashboard.tsx` | `createDashboardRoute` — Stat 14 + 최근 4 테이블. |
| `styles.ts` | `ADMIN_DESIGN_TOKENS_CSS` + `ADMIN_DESIGN_TOKENS_CACHE_HEADERS`. |
| `format.ts` | `formatDate`·`formatDateShort`·`formatBytes`·`maskToken`·`truncate`·`ynLabel`·`parseIntOr`·`readPage`(목록 `page` 정규화, 최소 1)·`parseDateStart`·`parseDateEnd`·`clampPage`. |
| `login.tsx` | `createLoginRoute` — social 로그인, 로그아웃(GET·POST 공용 핸들러), set-cookie 포워딩. |
| `pages/users.tsx` | Users list/detail + role·ban(밴 시 세션 전량 회수)·quota·session revoke(all). |
| `pages/sessions.tsx` | 전 사용자 세션 list + revoke / revoke-all. |
| `pages/api.tsx` | `createApiTokensRoute`(tokens list + revoke) · `createApiLogsRoute`(request logs). |
| `pages/logs.tsx` | Log Events list + resolve(severity 라벨/badge 헬퍼). |
| `pages/metrics.tsx` | `createMetricsTokensRoute` — Metrics Tokens list + create(303 PRG + `hub_reveal` 쿠키로 평문 1회 노출)·revoke. `metricsTokenService?` 주입(미구성 시 안내). |
| `pages/blog.tsx` | Posts(상태 필터 · 상태 열 · 작업본 배지 · 발행 토글)·Comments·Categories·Tags·Images 전체. |
| `pages/tools.tsx` | Tools(`site_tools`, section `about` · `tools`) list·추가·수정·숨김·삭제·같은 section 안 위아래 이동. `createToolsRoute`. |
| `pages/messages.tsx` | Messages list/detail + delete/restore, Follows list. |
| `pages/weather.tsx` | Keys·Logs·Cache(+drop). |
| `pages/mail.tsx` | Accounts(toggle/sync)·Sync Logs·Sync Sessions·Messages·Uploads. `TriggerMailSync` 타입. |
| `pages/spotify.tsx` | Accounts·Keys·Widget Tokens. |
| `pages/resumes.tsx` | Resumes list/detail + visibility/delete. |
| `pages/calendar.tsx` | Groups·Events·Subscriptions(revoke)·Deleted. |
| `pages/drive.tsx` | Assets(delete)·Folders·Lifecycle Logs. |
| `pages/ai.tsx` | AI Providers(status 토글·delete)·Sessions·Prompts. `createAiProvidersRoute`/`createAiSessionsRoute`/`createAiPromptsRoute`. |

### 어드민 페이지가 없는 테이블
`verification`(better-auth), `postTags`(`tagId` 필터 조인만), `post_drafts`(Posts 목록의 `작업본` 배지 · Rev 열에만 간접 노출), `images`(레거시), `mailFolders`(`folderId` 필터만), `mailAttachments`(`hasAttachments` 플래그만), `deviceKey`(API `/api/logs/device-keys` 로 관리), `aiModels`·`aiMessages`·`aiAttachments`(AI 자식 테이블 — provider/session 뷰에만 간접 노출, 전용 뷰 없음) — 전용 뷰 없음.
