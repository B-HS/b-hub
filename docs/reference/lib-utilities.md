# lib/ 유틸리티 전수 인벤토리

> 기준: 2026-12-16 (feat/blog-redesign-api @ 블로그 재디자인 lib 4파일 · `BLOG_POST_CONFLICT` 반영, 이전 2026-09-07 4차 배치) 코드 검증. 다루는 코드: `lib/api-response.ts`, `lib/cron-auth.ts`, `lib/db-helper.ts`, `lib/discord.ts`, `lib/env.ts`, `lib/error-code.ts`, `lib/error-message.ts`, `lib/error.ts`, `lib/hmac-state.ts`, `lib/credential-crypto.ts`, `lib/hono-types.ts`, `lib/ics-parser.ts`, `lib/ics.ts`, `lib/jwt-decode.ts`, `lib/log-service-name.ts`, `lib/mail-thread.ts`, `lib/mail-utils.ts`, `lib/markdown-images.ts`, `lib/markdown-text.ts`, `lib/pagination.ts`, `lib/post-visibility.ts`, `lib/privacy-policy.ts`, `lib/rate-limit.ts`, `lib/sensitive-filter.ts`, `lib/sentry.ts`, `lib/site-tool-icon.ts`, `lib/sql-utils.ts`, `lib/tailwind-converter.ts`, `lib/terms-of-service.ts`, `lib/token-utils.ts`, `lib/url-validator.ts`, `lib/with-auth.ts`, `lib/with-error-handling.ts`, `lib/with-rate-limit.ts`, `lib/with-spotify-auth.ts`, `lib/xml.ts`, `tests/lib/`

`lib/` 은 도메인·HTTP 프레임워크와 무관한 순수 유틸리티 + 횡단 코어(에러 체계·응답 헬퍼·HOF)를 모으는 레이어다. `lib/` 안에는 배럴(`index.ts`)이 없고 모든 소비자는 파일을 **직접 상대경로 import** 한다. 파일 37개, 대응 테스트는 `tests/lib/` 33개(+ 픽스처 `markdown-text.fixture.ts`). (2026-12-16 블로그 재디자인에서 `post-visibility.ts` · `markdown-text.ts` · `markdown-images.ts` · `site-tool-icon.ts` 4파일과 테스트 3개가 추가됐다. 4차 배치 P-23 에서 미사용 `lib/external-api.ts` 와 `tests/lib/external-api.test.ts` 를 삭제했고, 같은 배치에서 `tests/lib/credential-crypto-cache.test.ts` 가 추가됐다.)

이 문서는 **"무엇이 이미 있는지"의 인벤토리**만 소유한다. 사용 패턴(에러 throw·응답 봉투·HOF 합성 규칙)은 [../architecture.md](../architecture.md) 와 [../hono-reference.md](../hono-reference.md) 가 소유하므로 여기서 재서술하지 않고 링크한다. 환경변수 전수 목록은 [env.md](./env.md), 공유 서비스는 [shared-services.md](./shared-services.md), 엔드포인트는 [api-endpoints.md](./api-endpoints.md) 가 소유한다.

---

## 중복 구현 금지 (이 문서의 목적)

> **새 유틸을 만들기 전에 반드시 이 인벤토리에서 기존 것을 먼저 찾는다.** 이름·역할이 겹치는 함수를 도메인/서비스에 새로 만들지 않는다. `lib/` 에 없으면 그때 `lib/` 에 추가하고 이 문서 표에 1행을 더한다.

코드 검증 중 확인된 **현존 중복·미사용**(정리하거나 재사용해야 할 대상):

- `lib/pagination.ts`(`paginationQuerySchema` 등) — 비-test 코드에서 import 없음. `dto/common.ts` 에 **바이트 동일한** `paginationQuerySchema` 가 따로 정의돼 있다.
- `lib/db-helper.ts` 중 `batchInsert`·`chunkArray` — 비-test 코드에서 import 없음(테스트 전용). 같은 파일의 `isDuplicateKeyError` 는 런타임에서 쓰인다(아래 표).
- `lib/sensitive-filter.ts`(`isSensitiveKey`, `filterSensitiveData`) — 비-test 코드에서 import 없음(테스트 전용).

위 항목들은 `tests/lib/` 테스트만 존재하고 런타임 경로에서 안 쓰인다(`lib/db-helper.ts` 는 `isDuplicateKeyError` 만 예외). 유사 기능이 필요하면 새로 만들지 말고 이 파일들을 재사용하거나 중복을 통합한다.

**삭제된 항목**: `lib/external-api.ts`(`fetchWithRetry`·`fetchBatch`)는 4차 배치(P-23)에서 테스트와 함께 삭제됐다 — 비-test 소비처가 0이었고 `service/domain/weather/kma-api.ts` 가 동명 `fetchWithRetry` 를 로컬로 재구현해 쓰고 있었다. **재시도·타임아웃이 필요한 새 외부 GET 은 이 파일을 되살리지 말고**, `kma-api.ts`(백오프·negative cache·single-flight)나 `service/domain/spotify/spotify-provider.ts`(401 갱신·429 `Retry-After`)의 기존 패턴을 참조해 도메인 클라이언트에 구현한다([../guidelines/external-api-integration.md](../guidelines/external-api-integration.md) §1).

---

## 인벤토리 (파일당 1행)

| 파일 | 주요 export | 역할 | 주 사용처 (Grep 근거) | 테스트 |
|------|-------------|------|------------------------|--------|
| `lib/api-response.ts` | `successResponse`, `paginatedResponse`, `errorResponse` + 동명 `*Schema` | 응답 봉투 3종 + OpenAPI용 Zod 스키마 | 거의 모든 `route/*` + `middleware/error-handler.ts` | `api-response.test.ts` |
| `lib/error-code.ts` | `ERROR_CODE`, `ErrorCode` | 에러 코드 상수 110종 + union 타입 | `dto/error-response.ts`, `middleware/log-capture.ts`, `route/weather/*` | `error-code.test.ts` |
| `lib/error-message.ts` | `ERROR_MESSAGE` | 코드→한국어 메시지 `Record<ErrorCode,string>` | `dto/error-response.ts`, `middleware/{error-handler,log-capture}.ts` | (전용 없음; error-code·error 테스트가 커버) |
| `lib/error.ts` | `createAppError`, `isAppError`, `getStatusCode`, `AppError`, `describeAppError`, `describeThrownError`, `stripQueryParams` | 코드→상태 매핑 + 에러 팩토리·가드 + 로그 설명(쿼리 바인딩 값 제거) | 광범위: `route/*`, `service/domain/*`, `service/shared/*`, `middleware/*` | `error.test.ts` |
| `lib/with-error-handling.ts` | `withErrorHandling` | 핸들러 try/catch → AppError/500 변환 HOF | 사실상 모든 `route/*` 핸들러 | `with-error-handling.test.ts` |
| `lib/with-auth.ts` | `withAuth`, `withAdmin`, `withApiToken` | 세션/관리자/API토큰 인증 HOF | `route/{ai,auth,logs,mail,spotify,weather}/*` | `with-auth.test.ts` |
| `lib/with-rate-limit.ts` | `withRateLimit` | 사용자 id 기준 레이트리밋 HOF (auth 뒤에 합성, `pathKey?` 로 버킷 고정, 동기·비동기 `checkLimit` 모두 수용) | `route/mail/{message,sync}.ts`, `route/ai/{chat,attachment}.ts` | `with-rate-limit.test.ts` |
| `lib/with-spotify-auth.ts` | `withSpotifyAuth` | Spotify 위젯키 or 세션+accountId 인증 HOF | `route/spotify/data.ts` | `with-spotify-auth.test.ts` |
| `lib/cron-auth.ts` | `isSecretMatch`, `verifyCronAuth` | 시크릿 상수 시간 비교(sha256 다이제스트 + `timingSafeEqual`, 빈 값·길이 불일치는 즉시 false) + `Authorization: Bearer`/`x-cron-secret` 검증(실패 시 `UNAUTHORIZED`) | `route/drive/lifecycle.ts`, `route/drive/asset.ts`, `route/metrics/archive.ts`, **`route/logs/purge.ts`**(주입 시크릿 없으면 `getEnv().UPLOAD_SERVER_SECRET` 폴백), `service/domain/drive/drive-asset.ts` | `cron-auth.test.ts` |
| `lib/hono-types.ts` | `HonoVariables`, `AuthContext` | Hono `c.set/get` 변수 계약(user·errorCode·errorDetail) | `index.ts`, `middleware/index.ts`, 다수 `route/*` | (타입 전용) |
| `lib/env.ts` | `getEnv`, `resetEnvCache`, `Env` | Zod `safeParse` 캐시 env 접근자 | `compose/index.ts`, `compose/types.ts` | `env.test.ts` |
| `lib/sentry.ts` | `initSentry`, `captureException`, `scrubSentryEvent` | `@sentry/bun` 지연 초기화·예외 캡처(가드), 전송 전 쿼리 바인딩 값 제거 | `middleware/*`, `compose/{logs,ai}.ts`, 도메인 키 서비스 | `sentry.test.ts` |
| `lib/discord.ts` | `sendDiscordAlert`, `resetDiscordAlertBudget` | 에러 알림 Discord 웹훅 POST(분당 20건 전역 예산·3초 timeout·`allowed_mentions` 차단·비2xx throw) | `compose/logs.ts` | `discord.test.ts` |
| `lib/log-service-name.ts` | `serviceNameFromPath`, `severityFromStatus`, `errorCodeFromStatus` | 요청 경로/상태 → 로그 서비스명·심각도·코드 | `middleware/log-capture.ts` | `log-service-name.test.ts` |
| `lib/mask-sensitive-path.ts` | `maskSensitivePath` | 로그 캡처용 URL 토큰 세그먼트 마스킹(`/caldav/`·`/api/spotify/playing/`·`/api/calendar/` 토큰 경로 → `[REDACTED]`, calendar 비-토큰 세그먼트 events/groups/subscription 은 보존) | `middleware/log-capture.ts` | `mask-sensitive-path.test.ts` |
| `lib/hmac-state.ts` | `createOAuthState`, `verifyOAuthState`, `parseStatePayload`, `hmacSign/Verify`, `base64url*` | HMAC 서명 OAuth state + base64url | `service/domain/{mail,spotify}/*-oauth-connect.ts` | `hmac-state.test.ts` |
| `lib/token-utils.ts` | `generateToken`, `hashToken` | 32바이트 랜덤 토큰 생성 + SHA-256 해시 | `service/domain/{logs,spotify,weather}/*`, `service/shared/api-token.ts` | `token-utils.test.ts` |
| `lib/credential-crypto.ts` | `createCredentialCrypto` | AES-256-GCM(v2 scrypt) 자격증명 암복호화(공용). **복호화 경로만 salt 별 파생키 LRU 캐시**(인스턴스당 500, 4차 P-06) | `service/domain/mail/mail-crypto.ts`(위임), `compose/ai.ts` | `credential-crypto.test.ts`, `credential-crypto-cache.test.ts` |
| `lib/jwt-decode.ts` | `decodeJwtPayloadUnverified`, `getJwtExpiryMs` | **서명 미검증** JWT payload 디코드 + exp 추출(codex 토큰 만료·account_id 판단) | `service/domain/ai/ai-provider-factory.ts` | `jwt-decode.test.ts` |
| `lib/url-validator.ts` | `isPrivateAddress`, `isPublicUrl`, `isPublicUrlResolved`, `isAllowedRedirect`, `AddressLookup` | SSRF 가드(https·사설/예약 IP 차단 + DNS 해석 검증) + 오픈리다이렉트 가드 | `route/{mail,spotify}/account.ts`, `service/*-oauth-connect.ts`, `service/shared/icon-loader.ts` | `url-validator.test.ts` |
| `lib/rate-limit.ts` | `createRateLimiter`, `RateLimitStore`(타입) | 고정 윈도우 리미터. 인메모리 Map 기본 + 선택적 공유 스토어 주입, cleanup 타이머 `unref` | `compose/{ai,mail}.ts`, `route/index.ts`(공개 경로) | `rate-limit.test.ts` |
| `lib/sql-utils.ts` | `escapeLikePattern` | `LIKE` 와일드카드(`% _ \`) 이스케이프 | `compose/blog.ts`, `compose/mail.ts`, `page/admin/db.ts`(`likeContains`, 22곳) | `sql-utils.test.ts` |
| `lib/post-visibility.ts` | `POST_LIST_STATUSES`, `PostListStatus`, `POST_STATUSES`, `PostStatus`, `createPublicPostCondition`, `createPostStatusCondition`, `createLegacyPublishedCondition`, `createNotPublishedCondition`, `createRevisingCondition`, `createHasDraftExpression`, `derivePostStatus`, `isPublicPost`, `resolvePublishedAtOnPublish`, `resolvePublishedAtOnUnpublish`, `formatRevision` | 글 공개 판정 단일 구현 — SQL 조건(`createPublicPostCondition`·`createPostStatusCondition`)과 JS 판정(`derivePostStatus`·`isPublicPost`), 발행 · 발행 취소 시 `published_at` 결정 규칙, 리비전 문자열(`"{posts.revision}.{draft.revision ?? 0}"`) | `service/domain/blog/{post,comment}.ts`, `compose/blog.ts`, `page/admin/db.ts`, `page/admin/pages/blog.tsx`, `dto/blog/post.ts` | `post-visibility.test.ts` |
| `lib/markdown-text.ts` | `stripMarkdown`, `createExcerpt`, `countReadingMinutes`, `EXCERPT_MAX_LENGTH`(200), `READING_CHARS_PER_MINUTE`(500) | 마크다운 → 평문 · 발췌(200자 + `…`) · 읽는 시간(분, 최소 1) | `service/domain/blog/post.ts`(목록 · 상세 · 피드의 `excerpt` · `readingMinutes`) | `markdown-text.test.ts`(+ `markdown-text.fixture.ts`) |
| `lib/markdown-images.ts` | `extractMarkdownImageUrls`, `toR2Key` | 본문에서 이미지 URL 추출(`![]()`, `<img src>`, 코드 펜스 안 제외, 문서 순서 · 중복 제거) + 공개 URL → R2 키 변환(다른 호스트 · 상대경로는 null) | `service/domain/blog/post.ts`(상세 `images[]` 의 크기 조회) | `markdown-images.test.ts` |
| `lib/site-tool-icon.ts` | `SITE_TOOL_ICONS`(20종), `SiteToolIcon` | TOOLS 아이콘 허용 목록(`z.enum` 의 원천) | `dto/blog/tool.ts`, `page/admin/pages/tools.tsx`, `scripts/seed-site-tools.ts` | (DTO · 어드민 테스트가 간접 커버) |
| `lib/mail-utils.ts` | `deriveThreadId`, `extractMessageIdTokens`, `encodeMimeWord`, `formatMailAddress`, `isBlockedHost`, `isLocalMailFolder`, `maskProviderError`, `sanitizeFilename`, `sanitizeQuotedFilename`, `escapeHtml`, `sanitizeHeaderValue`, `sanitizeEmailName`, `htmlToPlainText`, `extractReferencedContentIds` | 메일 헤더/주소/파일명 sanitize·MIME 인코딩·SSRF 호스트 차단·HTML→텍스트·본문 `cid:` 참조 추출 | `dto/mail/account.ts`, `route/mail/message.ts`, `service/domain/{mail,ai}/*`, `service/domain/drive/drive-asset.ts` | `mail-utils.test.ts` |
| `lib/mail-thread.ts` | `computeThreadIds` | union-find 로 메시지 배치→threadId 그룹핑 | `scripts/backfill-thread-id.ts` | `mail-thread.test.ts` |
| `lib/ics-parser.ts` | `parseICS`, `parseICSDateTime`, `extractUidFromICS`, `ParsedICS` | 인바운드 ICS(VEVENT) 파싱 — 대상 타임존 인자, VALARM 무시, `RECURRENCE-ID` 컴포넌트 스킵 | `route/calendar/caldav.ts` | `ics-parser.test.ts` |
| `lib/ics.ts` | `eventsToICS`, `getRecurrenceOccurrences`, `generateIcsUid`, `generateSubscriptionToken`, `generateTimezoneComponent`, `getZonedWallClockMs`, `isSupportedTimezone`, `BYDAY_PATTERN` | 아웃바운드 ICS 생성 + `rrule` 반복 전개 + 타임존 유틸(`Intl` 기반 오프셋 산출) | `route/calendar/{caldav,ics}.ts`, `service/domain/calendar/*`, `lib/ics-parser.ts`, `dto/calendar-event.ts` | `ics.test.ts` |
| `lib/xml.ts` | `buildMultistatus`, `parsePropfind`, `parseReport`, `buildCalendarDataResponse` | CalDAV XML 빌드/파싱(`fast-xml-parser`) | `route/calendar/caldav.ts` | `xml.test.ts` |
| `lib/tailwind-converter.ts` | `convertTailwindToCSS`, `mergeStyles` | Tailwind 클래스→CSS 객체(`tw-to-css`) + 스타일 병합 | `compose/shared.ts` (배지) | `tailwind-converter.test.ts` |
| `lib/pagination.ts` | `paginationQuerySchema`, `calcOffset`, `calcTotalPages`, `buildPagination` | 페이지네이션 스키마·계산 헬퍼 | (비-test 미사용 — 중복: `dto/common.ts`) | `pagination.test.ts` |
| `lib/db-helper.ts` | `batchInsert`, `chunkArray`, `isDuplicateKeyError` | 배열 배치 삽입·청크 분할 + MySQL unique 위반 판별 | `compose/mail.ts`, `compose/drive.ts`(`isDuplicateKeyError` 만. 나머지 2개는 비-test 미사용) | `db-helper.test.ts`, `tests/compose/{mail,drive}.test.ts` |
| `lib/sensitive-filter.ts` | `isSensitiveKey`, `filterSensitiveData` | 민감 키 값 `[REDACTED]` 마스킹 | (비-test 미사용) | `sensitive-filter.test.ts` |
| `lib/privacy-policy.ts` | `PRIVACY_POLICY` | 개인정보처리방침 정적 콘텐츠 상수 | `page/policy.tsx` | `tests/page/policy.test.ts` |
| `lib/terms-of-service.ts` | `TERMS_OF_SERVICE` | 이용약관 정적 콘텐츠 상수 | `page/policy.tsx` | `tests/page/policy.test.ts` |

---

## 에러 3파일 세트 (`error-code` · `error-message` · `error`)

에러는 세 파일로 분리 관리한다. 새 에러는 **세 파일 모두**에 추가한다(코드·메시지·상태). `throw createAppError('CODE')` 만 쓰고 `new Error` 직접 throw 는 금지(전역 계약 → [../memory/stack-and-invariants.md](../memory/stack-and-invariants.md)).

- `lib/error-code.ts` — `ERROR_CODE` 상수 객체(**110종**) + `ErrorCode = (typeof ERROR_CODE)[keyof …]` union.
- `lib/error-message.ts` — `ERROR_MESSAGE: Record<ErrorCode, string>`(한국어). 타입이 `Record<ErrorCode,…>` 라 코드 110종과 **1:1 강제**(110개 확인).
- `lib/error.ts` — `AppError` 타입, `STATUS_MAP`(코드→HTTP), `getStatusCode`, `createAppError`, `isAppError`.
  - `createAppError(code, details?)` = `{ code, message: ERROR_MESSAGE[code], statusCode: getStatusCode(code), details }`.
  - `isAppError` = `code`·`message`·`statusCode` 프로퍼티 유무로 판별(덕 타이핑).
  - `getStatusCode(code) = STATUS_MAP[code] ?? 500`.
  - `stripQueryParams(message)` 는 DrizzleQueryError 메시지(`Failed query: <SQL>\nparams: <값>`)에서 `\nparams: ` 뒤를 지운다. `describeThrownError`(원인 메시지 + 메시지)와 `describeAppError`(사유)가 이를 거쳐, `withErrorHandling` · `errorHandler` 가 남기는 `errorDetail`(→ `log_events`)에 비공개 원고 같은 바인딩 값이 복제되지 않는다(2026-12-16). 처리되지 않은 오류의 `errorDetail` 은 이제 `describeThrownError` 라 원인(예: `Lock wait timeout exceeded: `)이 앞에 붙는다.

### 도메인별 에러코드 prefix 규칙

| prefix | 도메인/범주 | 개수 | 예시 |
|--------|-------------|:----:|------|
| (없음) 제네릭 HTTP | 공통 | 7 | `VALIDATION_ERROR`(400), `NOT_FOUND`(404), `UNAUTHORIZED`(401), `FORBIDDEN`(403), `RATE_LIMIT_EXCEEDED`(429), `INTERNAL_ERROR`(500), `EXTERNAL_API_ERROR`(502) |
| (없음) 공유 인프라 | storage·image·auth·notify | 11 | `STORAGE_UPLOAD_FAILED`, `IMAGE_GENERATE_FAILED`, `FONT_NOT_FOUND`, `ICON_LOAD_FAILED`, `API_TOKEN_INVALID`, `SERVICE_NOT_CONFIGURED`, `AI_SUMMARIZE_FAILED` 등 |
| `BADGE_` | 배지 | 2 | `BADGE_INVALID_DIMENSIONS`, `BADGE_INVALID_COLOR` |
| `BLOG_` | 블로그 | 6 | `BLOG_POST_NOT_FOUND`, `BLOG_POST_CONFLICT`(409, 글 저장 충돌 — 2026-12-16 추가), `BLOG_IMAGE_TOO_LARGE`(413) |
| `WEATHER_` | 날씨 | 5 | `WEATHER_KMA_API_ERROR`(502), `WEATHER_KEY_RATE_LIMIT`(429) |
| `MAIL_` | 메일 | 20 | `MAIL_ACCOUNT_NOT_FOUND`, `MAIL_SYNC_IN_PROGRESS`(409), `MAIL_OAUTH_STATE_INVALID` |
| `SPOTIFY_` | 스포티파이 | 8 | `SPOTIFY_KEY_INVALID`(401), `SPOTIFY_WIDGET_TOKEN_INACTIVE`(403) |
| `RESUME_` | 이력서 | 1 | `RESUME_NOT_FOUND` |
| `CALENDAR_` | 캘린더/CalDAV | 8 | `CALENDAR_CALDAV_AUTH_FAILED`(401), `CALENDAR_GROUP_HAS_EVENTS`(409) |
| `DRIVE_` | 드라이브 | 14 | `DRIVE_QUOTA_EXCEEDED`(413), `DRIVE_L2_UPLOAD_FAILED`, `DRIVE_ALL_TIERS_FAILED` |
| `LOG_` | 로그 수집 | 5 | `LOG_BATCH_TOO_LARGE`(413), `LOG_DEVICE_KEY_RATE_LIMIT`(429) |
| `METRICS_` | metrics 수집 | 8 | `METRICS_TOKEN_INVALID`(401), `METRICS_TOKEN_FORBIDDEN`(403), `METRICS_TOKEN_RATE_LIMIT`(429), `METRICS_PAYLOAD_TOO_LARGE`(413), `METRICS_BATCH_TOO_LARGE`(413), `METRICS_INGEST_FAILED`(500) |
| `AI_` | AI 프로바이더 | 15 | `AI_REAUTH_REQUIRED`(401), `AI_CREDENTIALS_INVALID`(401), `AI_COMPLETION_FAILED`(502), `AI_ATTACHMENT_TOO_LARGE`(413) |

- 도메인 코드는 **도메인 접두사**로 네이밍. 새 도메인 에러는 그 도메인 prefix 를 붙인다.
- **STATUS_MAP 누락 3종**: `MAIL_UPLOAD_BLOCKED_EXTENSION`·`MAIL_BLOCKED_HOST`·`MAIL_OAUTH_ACCOUNT_MISMATCH` 는 `ERROR_CODE`/`ERROR_MESSAGE`(110)에는 있으나 `STATUS_MAP`(107)에는 없어 `getStatusCode` 의 `?? 500` fallback 으로 **500** 이 된다(metrics 8종은 세 파일 모두 등록됨). `STATUS_MAP` 은 `Record<string, number>`(≠`Record<ErrorCode,…>`)라 컴파일러가 누락을 못 잡는다. 새 코드 추가 시 세 파일 정합을 수동 확인한다.

---

## 파일별 상세

### 응답·에러 코어

**`lib/api-response.ts`**
- export: `successResponse(data)` → `{ success:true, data }`, `paginatedResponse(data, {page,limit,total})` → `totalPages` 를 `Math.ceil(total/limit)` 로 자동 계산해 부착, `errorResponse(code,message,details?)`. + OpenAPI용 `successResponseSchema`/`paginatedResponseSchema`/`errorResponseSchema`.
- `errorResponse` 의 `details` 는 **`NODE_ENV !== 'production'` 일 때만** 직렬화(정보 노출 방지).
- 사용처: 거의 모든 `route/*` + `middleware/error-handler.ts`. 테스트: `tests/lib/api-response.test.ts`.

**에러 3파일** — 위 [에러 3파일 세트](#에러-3파일-세트-error-code--error-message--error) 참조. 테스트: `error-code.test.ts`, `error.test.ts`(`error-message` 는 이 둘이 간접 커버).

### HTTP HOF (`with-*`)

**`lib/with-error-handling.ts`**
- `withErrorHandling(handler)`: `isAppError` 면 `c.set('errorCode', …)` 후 `errorResponse(...)` 를 해당 `statusCode` 로, 아니면 `c.set('errorDetail', …)` + (dev) `console.error` + `captureException` 후 `INTERNAL_ERROR`(500).
- `c.set('errorCode'/'errorDetail')` 는 [../logging.md](../logging.md) 의 로그 캡처가 읽는다. 사용처: 사실상 전 `route/*`. 테스트: `with-error-handling.test.ts`.

**`lib/with-auth.ts`**
- `withAuth`(세션 필수), `withAdmin`(추가로 `user.role === 'admin'`), `withApiToken`(`X-API-Token` 헤더 → `validateToken`). 인증 성공 시 `handler(c, user)` 로 user 주입.
- 사용처: `route/{ai,auth,logs,mail,spotify,weather}/*`. 테스트: `with-auth.test.ts`.

**`lib/with-rate-limit.ts`**
- `withRateLimit`: `(c, user)` 를 받는 핸들러를 감싸 `await checkLimit(user.id, pathKey ?? c.req.path)` → `X-RateLimit-Limit/Remaining/Reset` 헤더 부착, 초과 시 `RATE_LIMIT_EXCEEDED`. **user 를 받으므로 auth HOF 뒤에 합성**해야 한다.
- `CheckLimitFn` 은 `RateLimitResult | Promise<RateLimitResult>` 를 모두 받는다 — 공유 스토어가 주입된 리미터의 비동기 `checkLimit` 도 그대로 넘길 수 있다. 라우트의 `deps.checkLimit` 타입은 손으로 적지 않고 `Parameters<typeof withRateLimit>[0]['checkLimit']` 로 유도한다(`route/mail/{message,sync}.ts`).
- `deps.pathKey` 로 버킷 키를 경로 대신 고정한다: mail 발송 3종은 `mail:messages:send` 하나를 공유하고, AI 는 `ai:chat:send`·`ai:chat:completion`·`ai:attachment:upload` 를 쓴다. 사용처: `route/mail/{message,sync}.ts`, `route/ai/{chat,attachment}.ts`. 테스트: `with-rate-limit.test.ts`.
- `enforceRateLimit(c, checkLimit, key, path)`: HOF 없이 같은 검사(헤더 3개 + 초과 시 `RATE_LIMIT_EXCEEDED`)를 한다. `withRateLimit` 도 이것을 쓴다. 사용처: `route/blog/post.ts`(키워드 검색, IP 키) · `route/blog/comment.ts`(작성 · 수정, 사용자 id 키). `CheckLimitFn` 타입도 export 한다.
- 공개 경로(badge·spotify playing)는 이 HOF 를 쓰지 않는다 — 인증된 `user` 가 없어 라우트가 IP 키로 `checkLimit` 을 직접 호출하고 같은 3개 헤더를 손으로 붙인다.

**`lib/client-ip.ts`**
- `getClientIp(c)`: `x-forwarded-for` 첫 값 → `x-real-ip` → `'unknown'`. 사용처: `route/badge.ts` · `route/spotify/playing.ts` · `route/blog/post.ts`. 테스트: `client-ip.test.ts`.

**`lib/with-spotify-auth.ts`**
- `withSpotifyAuth`: `X-Spotify-Key` 헤더가 있으면 위젯키 검증, 없으면 세션 + `accountId` 쿼리 검증(양수 정수) 후 `spotifyAccountService.getById` 로 소유권 확인. `SpotifyAuthResult{spotifyAccountId,userId}` 주입.
- **lib→service 타입 참조**: 이 파일은 예외적으로 `service/domain/spotify/*` 의 서비스 타입을 `import type` 한다(런타임 의존은 `SpotifyAuthDeps` DI 주입). 사용처: `route/spotify/data.ts`. 테스트: `with-spotify-auth.test.ts`.

### 인증·보안 유틸

**`lib/hmac-state.ts`**
- OAuth CSRF state 를 HMAC-SHA256 으로 서명/검증. `createOAuthState(data,secret,ttlMs)` → `payload.sig`, `verifyOAuthState(state,secret)` 는 서명 + `exp` 만료를 검증(`timingSafeEqual`).
- `parseStatePayload` 는 **서명 검증 없이** payload 만 base64url 디코드(비신뢰 파싱 — 검증 필요 경로에 쓰지 말 것). `base64url`/`base64urlEncode`/`base64urlDecode`/`hmacSign`/`hmacVerify` 도 export.
- 사용처: `service/domain/{mail,spotify}/*-oauth-connect.ts`. 테스트: `hmac-state.test.ts`.

**`lib/token-utils.ts`**
- `generateToken()` = `crypto.getRandomValues` 32바이트 → hex(64자), `hashToken(t)` = SHA-256 hex. 도메인 키(디바이스·spotify api/widget·weather)와 API 토큰의 발급/저장 해시에 사용.
- 사용처: `service/domain/{logs,spotify,weather}/*`, `service/shared/api-token.ts`. 테스트: `token-utils.test.ts`.

**`lib/url-validator.ts`**
- `isPrivateAddress(address)`: 호스트/IP 문자열 하나를 판정한다. `localhost`·`0.0.0.0`, IPv4 사설·루프백·링크로컬(`10.`/`172.16-31.`/`192.168.`/`127.`/`0.`/`169.254.`)에 더해 **CGNAT(`100.64.0.0/10`)·멀티캐스트(`224–239.`)·`255.255.255.255`**, IPv6 `::1`·`::`·ULA(`fc`/`fd`)·링크로컬(`fe80–feb`)·멀티캐스트(`ff`)를 차단하고, **IPv4-mapped IPv6**(`::ffff:127.0.0.1`, `::ffff:7f00:1` 두 표기 모두)를 IPv4 로 되돌려 검사한다. 대괄호·대소문자는 정규화한다.
- `isPublicUrl(url)`: https 전용 + 호스트가 `isPrivateAddress` 에 걸리지 않을 것.
- `isPublicUrlResolved(url, lookupFn?)`: `isPublicUrl` 통과 후, 호스트가 IP 리터럴이 아니면 **DNS 조회(`dns/promises` `lookup`, `all: true`)해 해석된 주소가 모두 공인 대역일 때만** 통과 → DNS rebinding 방어. 조회 실패·결과 0건은 거부. `lookupFn`(`AddressLookup`) 으로 조회를 주입할 수 있다(테스트).
- `isAllowedRedirect(url)`: 상대경로(`//` 와 **`/\\`** 로 시작하는 것 제외) 또는 `gumyo.net`/`hyns.dev`(및 서브도메인)만 허용 → 오픈 리다이렉트 방어.
- 사용처: `route/{mail,spotify}/account.ts`, `service/*-oauth-connect.ts`, `service/shared/icon-loader.ts`. 테스트: `url-validator.test.ts`.

**`lib/rate-limit.ts`**
- `createRateLimiter({windowMs,maxRequests}, store?)` → `{checkLimit(key), reset(key)}`.
- **`store` 없음**(기본): 인메모리 `Map` + `setInterval` 만료 청소. 타이머는 **`unref()`** 되어 프로세스 종료를 막지 않는다(서버리스 인스턴스 정리 방해 제거). `checkLimit`/`reset` 은 **동기** 반환.
- **`store` 주입**: `RateLimitStore = { increment(key, windowMs) => Promise<{count, resetAt}>; reset?(key) => Promise<void> }`. 이때 `checkLimit`/`reset` 은 **Promise** 를 반환하며(반환 타입은 제네릭 `TStore` 로 유도), 스토어 호출이 실패하면 `captureException` 후 **인메모리 판정으로 폴백**한다. 결과 형태(`allowed`·`limit`·`remaining`·`resetAt`)와 429 계약은 두 모드가 동일하다.
- 사용처: `compose/mail.ts`(60초/20회, 키 `mail:{userId}:{path}`)·`compose/ai.ts`(60초/30회, 키 `ai:{userId}:{path}`) — 둘 다 `REDIS_URL` 이 있으면 `compose/index.ts` 가 만든 공유 스토어를 주입받고, `checkLimit` 어댑터로 `withRateLimit` 에 넘긴다. `route/index.ts` 는 공개 경로용(60초/60회, 키 `public:{...}`) 리미터를 **스토어 없이** 만들어 badge·spotify playing 라우트에 주입한다. 스토어 구현은 [shared-services.md](./shared-services.md) 의 `rate-limit-store.ts`.
- 테스트: `rate-limit.test.ts`.

**`lib/sensitive-filter.ts`**
- `isSensitiveKey(key)`(password/token/secret/authorization 등 부분일치), `filterSensitiveData(obj)` → 값 `[REDACTED]`. **현재 비-test 미사용**. 테스트: `sensitive-filter.test.ts`.

### 메일

**`lib/mail-utils.ts`**
- 메일 전용 sanitize/포맷 묶음(export 14종). 주요: `deriveThreadId`(References→In-Reply-To→Message-ID 우선순위로 threadId 도출), `extractMessageIdTokens`(`<id>` 토큰 추출·정규화), `encodeMimeWord`/`formatMailAddress`(RFC 2047 헤더 인코딩), `isBlockedHost`(SSRF — 사설IP·`metadata.google.internal` 등 차단, IPv4-in-IPv6·8진/16진 옥텟 파싱 포함), `maskProviderError`(IP·내부 호스트 `[redacted]`), `sanitizeFilename`, `sanitizeQuotedFilename`(quoted-string 안의 파일 이름에서 `"`·`\` 를 `_` 로 — 2026-12-13 첨부 다운로드 ASCII 대체 이름·Gmail 발송 첨부 헤더 공용), `escapeHtml`, `sanitizeHeaderValue`, `sanitizeEmailName`, `htmlToPlainText`(발송 text 파트·Gmail HTML 전용 메일의 `bodyText`), `extractReferencedContentIds`(HTML 의 `cid:` 참조를 원값 + 퍼센트 디코딩 값의 `Set` 으로 — 2026-12-13 첨부 `isInline` 판정·전달 인라인 파트 결정).
- 사용처: `dto/mail/account.ts`, `route/mail/message.ts`, `service/domain/{mail,ai}/*`(양쪽 providers 포함 — AI 프로바이더/커넥션이 `maskProviderError`, AI 첨부가 `sanitizeFilename` 재사용), `service/domain/drive/drive-asset.ts`. 테스트: `mail-utils.test.ts`. `deriveThreadId` 배경 → [../bug/mail-imap-thread-id.md](../bug/mail-imap-thread-id.md).

**`lib/mail-thread.ts`**
- `computeThreadIds(messages)`: message-id/references/in-reply-to 토큰을 **union-find** 로 묶어 각 메시지의 threadId(그룹 최고령 메시지의 message-id)를 `Map<id,string>` 으로 반환. 단건 실시간 도출인 `deriveThreadId`(mail-utils)와 달리 **배치 백필용**.
- 사용처: `scripts/backfill-thread-id.ts`. 테스트: `mail-thread.test.ts`.

### 캘린더 / CalDAV

**`lib/ics-parser.ts`**
- `parseICS(ics)` → `ParsedICS | null`(라인 언폴딩, VEVENT 필드·`RRULE`·`EXDATE` 파싱, `UID`/`SUMMARY`/`DTSTART` 없으면 null, `DTEND` 없으면 종일 24h/일반 1h 보정), `extractUidFromICS`. 인바운드 전용. 사용처: `route/calendar/caldav.ts`. 테스트: `ics-parser.test.ts`.

**`lib/ics.ts`**
- 아웃바운드 생성: `eventsToICS(events,name,domain,tz)`(VCALENDAR 직렬화, CRLF), `getRecurrenceOccurrences`(`rrule` 라이브러리로 반복 전개), `generateIcsUid`(`…@b-calendar`), `generateSubscriptionToken`(32바이트 hex), `generateTimezoneComponent`. 사용처: `route/calendar/{caldav,ics}.ts`, `service/domain/calendar/calendar.ts`. 테스트: `ics.test.ts`.

**`lib/xml.ts`**
- CalDAV XML(`fast-xml-parser`): `buildMultistatus`, `buildCalendarDataResponse`(빌드), `parsePropfind`, `parseReport`(파싱 — `calendar-multiget`/`calendar-query`/`sync-collection`/`free-busy-query` 판별, 파싱 실패 시 안전 기본값). 사용처: `route/calendar/caldav.ts`. 테스트: `xml.test.ts`.

### 이미지 / 배지

**`lib/tailwind-converter.ts`**
- `convertTailwindToCSS(classes)` = `tw-to-css` 의 `twi()` → CSS 문자열 → camelCase 객체(실패 시 `{}`), `mergeStyles(...styles)` = `Object.assign`. 사용처: `compose/shared.ts`(배지). 상세 → [../domains/badge.md](../domains/badge.md). 테스트: `tailwind-converter.test.ts`.

### 인프라 / 관측

**`lib/env.ts`**
- `getEnv()`: `envSchema.safeParse(process.env)` 결과를 모듈 캐시(`cachedEnv`)에 저장, 실패 시 누락 키를 모아 throw. `resetEnvCache()`(테스트용), `Env = z.infer<…>`. **env 접근은 이 파일로 단일화**(직접 `process.env` 금지). 사용처: `compose/index.ts`, `compose/types.ts`.
- 주의: 스키마에 `R2_CUSTOM_DOMAIN` 과 오타형 `R2_CUSTOME_DOMAIN` 이 **둘 다** 정의돼 있다. 변수 전수 목록·의미는 [env.md](./env.md) 소유. 테스트: `env.test.ts`.

**`lib/sentry.ts`**
- `initSentry(dsn)`(모듈 플래그로 1회, `@sentry/bun` 지연 `require`, `tracesSampleRate: 0.1`, `beforeSend: scrubSentryEvent` — 예외 값에서 `stripQueryParams` 로 쿼리 바인딩 값을 지운 뒤 보낸다), `captureException(error)`. 둘 다 try/catch 로 감싸 Sentry 미설치/미초기화여도 무해. **`initSentry` 는 `index.ts` 부트스트랩 최상단에서 `getEnv().SENTRY_DSN` 으로 1회 호출**된다(이전에는 호출 지점이 없어 `captureException` 이 항상 no-op 이었다). 사용처: `middleware/{error-handler,log-capture,request-logger}.ts`, `compose/{logs,ai,drive,mail}.ts`, `service/shared/{storage,font-loader,redis-cache,redis-client}.ts`, 도메인 키·삭제 경로. 테스트: `sentry.test.ts`.

**`lib/discord.ts`**
- `sendDiscordAlert(webhookUrl, payload)`: 서비스·에러코드·severity(·device·설명)를 조합해 웹훅 POST(`content` 1900자 slice). 반환값은 전송 여부(`boolean`).
- **분당 20건 전역 예산**(모듈 스코프 윈도 카운터)을 소비하고, 소진되면 요청을 보내지 않고 `false` 를 반환한다. 본문에 `allowed_mentions: { parse: [] }`(로그 내용의 멘션 방지), `AbortSignal.timeout(3000)`, 응답이 비2xx 면 `EXTERNAL_API_ERROR`(`details.status`) throw — 호출부(`compose/logs.ts` → `service/domain/logs/log-event.ts` 의 `maybeAlert`)가 `captureException` 으로 흡수한다.
- `resetDiscordAlertBudget()` 은 테스트용 예산 초기화. 사용처: `compose/logs.ts`. 상세 → [../logging.md](../logging.md). 테스트: `discord.test.ts`.

**`lib/log-service-name.ts`**
- `serviceNameFromPath(path)`(경로→`b-hub-{도메인}`, `/api/ai` 포함 12분기 + `/api` 폴백 `b-hub-api`), `severityFromStatus(status)`(≥500→40, else 30), `errorCodeFromStatus(status)`(상태→라벨, 미매핑 5xx→`INTERNAL_ERROR`, 그 외→`HTTP_{status}`). 사용처: `middleware/log-capture.ts`. 상세 → [../logging.md](../logging.md). 테스트: `log-service-name.test.ts`.

**`lib/mask-sensitive-path.ts`**
- `maskSensitivePath(path)`: 로그 캡처 시 URL 경로의 토큰 세그먼트를 `[REDACTED]` 로 치환. `/api/spotify/playing/`·`/caldav/` 는 프리픽스 다음 첫 세그먼트를, `/api/calendar/` 는 첫 세그먼트가 비-토큰(`events`/`groups`/`subscription`)이 아닐 때만 마스킹(그 외 경로는 원본 유지). 사용처: `middleware/log-capture.ts`. 테스트: `mask-sensitive-path.test.ts`.

**`lib/hono-types.ts`**
- `HonoVariables`(`user`·`errorCode`·`errorDetail`), `AuthContext = { Variables: HonoVariables }`. `new Hono<AuthContext>()` 및 `c.get/set` 타입 계약. 내부 `AuthUser` = `{id,name,email,role,image}`. 사용처: `index.ts`, `middleware/index.ts`, 다수 `route/*`. 테스트: 타입 전용(없음).

**`lib/sql-utils.ts`**
- `escapeLikePattern(term)`: `\` `%` `_` 이스케이프 → `LIKE` 검색 인젝션/와일드카드 오작동 방지. 사용처: `compose/blog.ts`, `compose/mail.ts`, `page/admin/db.ts`(`likeContains(term) = '%'+escapeLikePattern(term)+'%'` 로 감싸 어드민 검색어 `q` 22곳에 적용). 테스트: `sql-utils.test.ts`, `tests/page/admin/db-search.test.ts`.

**`lib/db-helper.ts`**
- `isDuplicateKeyError(error)`: MySQL unique 키 위반(`ER_DUP_ENTRY`) 판별. 드라이버 오류 객체의 `code` 를 보고, **drizzle 이 `DrizzleQueryError` 로 감싸 원본을 `cause` 에 넣는 경우까지** 확인한다(`lib/db-helper.ts:26-28`). `unknown` 을 받아 좁히므로 `catch (error)` 에서 바로 쓸 수 있다.
  - 사용처: `compose/mail.ts:85`(메일 계정 insert → `null` → `MAIL_ACCOUNT_ALREADY_EXISTS` 409), `compose/drive.ts:135`(자산 insert)·`:227`(자산 update → `null` → `DRIVE_DUPLICATE_FILE` 409). 규약은 **compose 의 `*ServiceDb` 구현이 중복이면 `null` 을 반환**하고, 서비스가 그 `null` 을 도메인 에러로 바꾸는 것이다(드라이버 오류를 서비스 계층으로 올리지 않는다).
  - 테스트: `tests/compose/mail.test.ts`, `tests/compose/drive.test.ts`(둘 다 `code: 'ER_DUP_ENTRY'` 오류를 주입해 `null` 반환·에러 변환 검증).
- `batchInsert(items,inserter,size=100)`, `chunkArray(items,size)`: 비-test 미사용. 테스트: `db-helper.test.ts`.

### 블로그 공개 판정 · 마크다운 (2026-12-16 추가)

**`lib/post-visibility.ts`** — 글이 공개인지 판정하는 규칙의 **유일한 구현**이다. 다른 곳(compose · 어드민 · 서비스 · DTO)에 같은 조건이나 상태 목록을 복제하지 않고 여기서 가져다 쓴다.
- **순수 판정과 SQL 조건을 한 파일에 둔다(의도)**: 같은 상태 표를 JS 판정(`derivePostStatus` · `isPublicPost`)과 SQL 조건(`POST_STATUS_CONDITIONS`)으로 두 번 표현하므로, 한 파일에 있어야 한쪽만 고치는 일을 막기 쉽다. 그 대가로 이 파일을 import 하는 DTO(`dto/blog/post.ts`) · 서비스(`service/domain/blog/{post,comment}.ts`)의 모듈 그래프에 `drizzle-orm` · `db/schema` 가 함께 로드된다. 서비스는 SQL 조건을 호출하지 않으므로 계층 위반은 아니다(Drizzle 쿼리 실행은 여전히 compose · 어드민 db 에서만). 나누게 되면 순수 판정(`post-visibility.ts`)과 SQL 조건(`post-visibility-sql.ts`)이 같은 상태 목록을 import 하게 한다.
- 상태 목록: `POST_LIST_STATUSES`(필터 · 개수용, `all` · `hidden` · `revising` 포함)와 `POST_STATUSES`(`draft` · `scheduled` · `published`, 응답 `status` 값). `PostStatus` 는 `POST_STATUSES` 에서 유도하고 `derivePostStatus` 의 반환이 이 목록 밖으로 나가면 타입 오류다(`satisfies`). DTO 의 `postResponseSchema.status` 도 이 상수를 쓴다.
- 상태 정의: `draft` = `!isPublished`, `published` = `isPublished` 이고 `published_at` 이 있고 `published_at <= now`(경계 포함), 그 밖은 `scheduled`(발행됐지만 `published_at` 이 NULL 인 행 포함 — fail-closed). 공개 = `published` 이고 `!isHide`. 숨김은 상태가 아니라 플래그다.
- `createPublicPostCondition(now)` = `isPublished = 1 AND isHide = 0 AND published_at <= now`(별칭 없는 `posts` 테이블 기준). `createPostStatusCondition(status, now)` 는 `all`(조건 없음) · `published` · `scheduled`(숨기지 않은 발행 글 중 `published_at IS NULL OR published_at > now` — `derivePostStatus` 와 같은 판정이라 개수의 합이 전체와 맞는다) · `draft` · `hidden`(발행 + 숨김) · `revising`(`createRevisingCondition()` = `post_drafts` 에 행이 있음, `EXISTS`).
- `createHasDraftExpression()` 은 `createRevisingCondition()` 을 select 식으로 쓰도록 `1`/`"1"` → `true` 로 읽게 한 것이다. API 목록 · 상세의 `hasDraft`, `adminDb.getAllPosts`, SSR 어드민 Posts 의 작업본 배지가 모두 이 식이라 "작업본 있음" 의 정의가 한 곳이다.
- `createLegacyPublishedCondition(isPublished, now)` 는 admin 의 레거시 `isPublished` 불리언 필터(`true` → `isPublished = 1 AND published_at <= now`, `false` → `isPublished = 0`)이고, `createNotPublishedCondition(now)` 는 "아직 공개 전"(`isPublished = 0 OR published_at IS NULL OR published_at > now`)으로 초안 · 예약 글의 제자리 저장 UPDATE 가드에 쓴다.
- `derivePostStatus(row, now)` · `isPublicPost(row, now)` 는 JS 판정이다. `publishedAt <= now` 만 쓰면 JS 의 `null <= date` 가 true 라 NULL 이 공개로 새므로 반드시 이 함수를 쓴다.
- `resolvePublishedAtOnPublish({ current, requested, now })`: 입력 시각이 있으면 2000-01-01Z 이상 `now + 366일` 이하만 허용(밖이면 `out_of_range`), 이미 공개된 글에 미래 시각이면 `future_on_published`. 입력이 없으면 기존 `published_at` 이 `now` 이하일 때 보존(예전에 공개된 적 있는 초안 포함), 아니면 `now`. 새로 정하는 값은 초 단위로 내린다(`datetime` 이 fsp 없이 반올림하기 때문). 실패는 서비스가 `VALIDATION_ERROR` 로 바꾼다.
- `resolvePublishedAtOnUnpublish({ current, now })`: 미래 값(예약)이면 NULL, 아니면 그대로(첫 공개 시각 보존).
- `formatRevision(postRevision, draftRevision)` = `"3.0"` · `"3.5"` 형식의 불투명 리비전 문자열.

**`lib/markdown-text.ts`** — `createExcerpt` 는 코드 펜스 · 이미지 · URL · HTML 태그 · 블록 마커를 걷어낸 평문을 200자에서 자르고 `…` 를 붙인다. `countReadingMinutes` 는 코드 펜스와 URL 을 뺀 공백 제외 글자 수를 500 으로 나눠 올림(최소 1분).

**`lib/markdown-images.ts`** — `extractMarkdownImageUrls` 는 `![alt](url "title")` · `![alt](<url>)` · `<img src>`(따옴표 유무 · 대소문자 무관)를 문서 순서로 모은다. `toR2Key(url, publicBaseUrl)` 은 호스트가 같을 때만 베이스 경로를 떼어 R2 키를 돌려준다(쿼리 · 해시 무시, URL 디코딩 안 함).

**`lib/site-tool-icon.ts`** — 허용 아이콘 20종(`box` · `mail` · `flame` · `calendar` · `clover` · `image` · `file-text` · `link` · `globe` · `wrench` · `code` · `terminal` · `book-open` · `database` · `cloud` · `music` · `map` · `shield` · `briefcase` · `scroll-text`).

### 미사용/중복 (테스트 전용)

**`lib/pagination.ts`** — `paginationQuerySchema`(page/limit), `calcOffset`, `calcTotalPages`, `buildPagination`. 비-test 미사용(`dto/common.ts` 에 동일 스키마 중복). 테스트: `pagination.test.ts`.

### 정적 콘텐츠

**`lib/privacy-policy.ts`** / **`lib/terms-of-service.ts`** — `PRIVACY_POLICY` / `TERMS_OF_SERVICE` 정적 콘텐츠 상수(`title`/`lastUpdated`/`sections`). 사용처: `page/policy.tsx`. 테스트: `tests/page/policy.test.ts`.

---

## 관련 문서

- 계층·compose·부트스트랩(에러/응답/HOF 사용 패턴): [../architecture.md](../architecture.md)
- 전역 불변 규칙(에러 3파일·응답 헬퍼·env 접근): [../memory/stack-and-invariants.md](../memory/stack-and-invariants.md)
- 로깅 시스템(`log-service-name`·`discord`·`sentry`·`with-error-handling` 연계): [../logging.md](../logging.md)
- 어드민 SSR 패턴: [../hono-reference.md](../hono-reference.md)
- 환경변수 전수: [env.md](./env.md) · 공유 서비스: [shared-services.md](./shared-services.md) · 엔드포인트: [api-endpoints.md](./api-endpoints.md)
- 배지 도메인(`tailwind-converter`·`url-validator` 소비): [../domains/badge.md](../domains/badge.md)
- 메일 threadId 배경: [../bug/mail-imap-thread-id.md](../bug/mail-imap-thread-id.md)
