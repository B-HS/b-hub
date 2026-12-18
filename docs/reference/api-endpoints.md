# API 엔드포인트 전수 인벤토리

> 기준: 2026-12-16 (feat/blog-redesign-api @ 블로그 재디자인 API H1 ~ H4 + 주변 API(H3) 반영, 이전 2026-12-13 메일 계정 순서 · 점검 수정 BE-2 · BE-3) 코드 검증. 다루는 코드: `index.ts`, `route/index.ts`, `route/**`, `page/index.ts`, `page/home.tsx`, `page/policy.tsx`, `page/well-known.ts`, `page/admin/index.ts`, `page/admin/guard.ts`, `middleware/index.ts`, `middleware/require-*.ts`, `lib/with-auth.ts`, `lib/with-spotify-auth.ts`, `lib/rate-limit.ts`, `lib/with-rate-limit.ts`, `lib/cron-auth.ts`, `vercel.json`

## 범위

> **4차(성능) 배치의 표면 변화**: 라우트 추가·삭제·경로·인증 변경은 없고, **성공 응답 본문도 바이트 단위로 불변**이다. 바뀐 것은 아래 3곳의 응답 헤더(+조건부 304)뿐이다 — `GET /api/badge/image`(`CDN-Cache-Control` 추가), `GET /api/weather/locations`(`ETag`·`Cache-Control` 추가 + `If-None-Match` 일치 시 304), `GET /api/calendar/:icsToken`(`ETag` 추가 + `If-None-Match` 일치 시 304). 배치 범위·제외 항목은 [../acknowledge/2026-09-06-consumer-repos-and-compat.md](../acknowledge/2026-09-06-consumer-repos-and-compat.md) 의 "2026-09-07 4차 배치 착수 결정".

- b-hub 단일 Hono 앱에 등록된 **모든 HTTP 라우트의 평면 인벤토리**(도메인·경로·인증·핸들러 파일)를 소유한다.
- 요청/응답 스키마·서비스 로직·에러코드 등 도메인 상세는 [../domains/](../domains/) 와 이 디렉터리의 다른 레퍼런스가 소유한다 — 여기서는 중복하지 않고 링크한다.
- 마운트 합성 규칙: `index.ts` 가 `app.route('/api', api)`(API), `app.route('/caldav', caldav)`(CalDAV), `app.route('', createPage(...))`(페이지/well-known/admin)를 마운트한다. `route/index.ts` 의 `createRouter` 가 각 라우트 팩토리를 `/api` 하위 접두사에 마운트한다. 전체 Path = 마운트 접두사 + 라우트 팩토리 내부 경로.
- 전역 미들웨어(`middleware/index.ts` `createMiddleware`)는 CORS(`/api/*`)·보안헤더·로그캡처·에러핸들러만 건다. **인증은 전역이 아니라 라우트별 HOF/미들웨어로** 강제된다.

## 인증 표기 범례

| 표기 | 의미 | 근거 |
|------|------|------|
| `없음` | 공개 (인증 HOF·미들웨어 없음) | 핸들러에 인증 래퍼 없음 |
| `세션` | better-auth 세션 | `withAuth`(`lib/with-auth.ts`) 또는 핸들러 내 `getSession` |
| `어드민` | 세션 + `role==='admin'` | `withAdmin` 또는 핸들러 내 `getSession`+role 검사(blog는 로컬 `requireAdmin` 헬퍼) |
| `weather-key` | `X-Weather-Key` 헤더 | `middleware/require-weather-key.ts`(`requireWeatherKey`/`requireWeatherKeyNoLog`) |
| `device-key` | `X-Device-Key` 헤더 | `middleware/require-device-key.ts`(`requireDeviceKey`) |
| `metrics-token(client\|admin)` | `Authorization: Bearer` 또는 `X-Metrics-Token` 헤더 + scope 검사 | `middleware/require-metrics-token.ts`(`requireMetricsToken`) |
| `spotify-key\|세션` | `X-Spotify-Key` 헤더 **또는** 세션+`accountId` 쿼리 | `lib/with-spotify-auth.ts`(`withSpotifyAuth`) |
| `widget-token` | URL 경로 토큰 | `spotifyWidgetTokenService.validate(token)` |
| `구독토큰` | URL 경로 구독/ICS 토큰 | `getSubscriptionByToken`/`getSubscriptionByIcsToken` |
| `업로드토큰` | 본문 HMAC `uploadToken` | 서비스가 서명 검증(실패 시 `UNAUTHORIZED`) |
| `cron-secret` | `Authorization: Bearer`/`x-cron-secret` == `UPLOAD_SERVER_SECRET`(상수 시간 비교 `isSecretMatch`) | `lib/cron-auth.ts` `verifyCronAuth` — drive lifecycle·metrics archive 는 주입, `route/logs/purge.ts` 는 주입값 없으면 `getEnv()` 폴백 |
| `IP rate limit`(추가 게이트) | `x-forwarded-for` 첫 값 → `x-real-ip` → `unknown` | `lib/rate-limit.ts` `createRateLimiter`(60초/60회, `route/index.ts` 에서 생성·주입). `GET /api/badge/image`·`GET /api/spotify/playing/:token*` 에 적용. 블로그 키워드 검색(`GET /api/blog/posts?keyword=`, 비admin)은 `composeBlog` 의 리미터(60초/30회, `REDIS_URL` 이면 공유)로 같은 IP 키를 쓴다. `X-RateLimit-*` 헤더 + 초과 시 429 |

> `X-API-Token`(`withApiToken`/`requireApiToken`)은 정의·테스트만 있고 **어떤 라우트에도 연결돼 있지 않다**(발급·관리는 세션으로). 상세: [../domains/auth.md](../domains/auth.md).

---

## 메타 / 헬스

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| GET | `/api/health` | 없음 | 헬스 체크(`{status,timestamp}`) | `route/health.ts` |
| GET | `/docs` | 없음 | OpenAPI 스펙 JSON — **비프로덕션만 등록**(`NODE_ENV!=='production'`) | `index.ts` |
| GET | `/swagger` | 없음 | Swagger UI — **비프로덕션만 등록** | `index.ts` |

파일 카운트: `route/health.ts` = 1. `index.ts` 인라인 = 2(조건부).

---

## auth (인증)

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| GET·POST | `/api/auth/*` | 없음 | better-auth OAuth·세션 핸들러 위임(`auth.handler`) | `route/auth/oauth.ts` |
| GET | `/api/auth/token` | 세션 | API 토큰 목록 조회 | `route/auth/token.ts` |
| POST | `/api/auth/token` | 세션 | API 토큰 발급 | `route/auth/token.ts` |
| DELETE | `/api/auth/token` | 세션 | API 토큰 삭제 | `route/auth/token.ts` |

파일 카운트: `route/auth/oauth.ts` = 1(`route.on(['POST','GET'],'/*')`), `route/auth/token.ts` = 3. 상세: [../domains/auth.md](../domains/auth.md).

---

## badge

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| GET | `/api/badge/image` | 없음 + IP rate limit | 동적 뱃지 PNG 생성(쿼리 파라미터 기반). IP 분당 60회 초과 시 429, `width*height > 2,000,000` 이면 400. `X-RateLimit-*` 헤더 포함. 200 응답에 `Cache-Control` 과 **같은 값의 `CDN-Cache-Control`**(`public, max-age=31536000, immutable`) 동봉(4차 P-15) | `route/badge.ts` |
| GET | `/api/badge/fonts` | 없음 | 사용 가능한 폰트 목록 | `route/badge.ts` |

파일 카운트: `route/badge.ts` = 2. 상세: [../domains/badge.md](../domains/badge.md).

---

## weather

마운트: `/weather/keys`(key), `/weather/mock`(mock — **`NODE_ENV !== 'production'` 일 때만 마운트**), `/weather`(weather), `/weather/locations`(location).

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| GET | `/api/weather/current` | weather-key | 현재 날씨(초단기실황) | `route/weather/weather.ts` |
| GET | `/api/weather/ultra-short` | weather-key | 초단기예보 | `route/weather/weather.ts` |
| GET | `/api/weather/short-term` | weather-key | 단기예보 | `route/weather/weather.ts` |
| GET | `/api/weather/version` | weather-key | 예보 버전 조회 | `route/weather/weather.ts` |
| GET | `/api/weather/locations` | weather-key | 전체 위치 목록. 4차 P-17: 프로세스 내 1회 계산한 `ETag`(본문 sha256 앞 32자, 큰따옴표 포함)와 `Cache-Control: private, max-age=3600` 을 붙이고, 요청 `If-None-Match` 가 그 값과 **완전히 같으면 본문 없이 304** | `route/weather/location.ts` |
| GET | `/api/weather/locations/convert` | weather-key | 좌표 변환(위경도↔격자) | `route/weather/location.ts` |
| GET | `/api/weather/locations/:keyword` | weather-key | 위치 검색 | `route/weather/location.ts` |
| GET | `/api/weather/keys` | 세션 | Weather API 키 목록 | `route/weather/key.ts` |
| POST | `/api/weather/keys` | 세션 | Weather API 키 발급 | `route/weather/key.ts` |
| DELETE | `/api/weather/keys/:id` | 세션 | Weather API 키 삭제 | `route/weather/key.ts` |
| PATCH | `/api/weather/keys/:id/limit` | 어드민 | 키 일일 한도 수정 | `route/weather/key.ts` |
| GET | `/api/weather/mock/current` | weather-key | 현재 날씨 Mock(요청 로깅 없음, 비프로덕션 전용) | `route/weather/mock.ts` |
| GET | `/api/weather/mock/ultra-short` | weather-key | 초단기예보 Mock | `route/weather/mock.ts` |
| GET | `/api/weather/mock/short-term` | weather-key | 단기예보 Mock | `route/weather/mock.ts` |
| GET | `/api/weather/mock/version` | weather-key | 예보 버전 Mock | `route/weather/mock.ts` |

파일 카운트: `weather.ts` = 4, `location.ts` = 3, `key.ts` = 4, `mock.ts` = 4. 상세: [../domains/weather.md](../domains/weather.md).

---

## blog

마운트: `/blog/posts`(post **및** thumbnail 이중 마운트), `/blog/comments`, `/blog/categories`, `/blog/tags`, `/blog/messages`, `/blog/tools`, `/blog/site-links`, `/blog/site-settings`, `/blog/images`, `/blog/admin`.

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| GET | `/api/blog/posts` | 없음(admin 세션이면 필터 해제) | 게시글 목록(페이지네이션). 정렬 `published_at DESC, postId DESC`. 비admin 은 공개 글(`isPublished=1`·`isHide=0`·`published_at <= 요청 시각`)만, `status`·`isPublished`·`isHide` 는 무시. admin 은 `status`(`all`·`published`·`scheduled`·`draft`·`hidden`·`revising`) 또는 레거시 불리언으로 거른다. `scheduled` 는 `published_at` 이 NULL 인 발행 글도 포함한다(상태 표시와 같은 판정). 공개 범위 강제는 서비스 한 곳에서 한다(라우트는 쿼리를 그대로 넘김). `keyword` 가 있으면 비admin 은 IP 당 분당 30회(초과 429 `RATE_LIMIT_EXCEEDED`, `X-RateLimit-*` 헤더, 2026-12-18) | `route/blog/post.ts` |
| GET | `/api/blog/posts/feed` | 없음 | 공개 글 경량 피드(사이트맵 · RSS 용, 세션을 읽지 않음). `/:id` 보다 먼저 등록 | `route/blog/post.ts` |
| GET | `/api/blog/posts/:id` | 없음(admin 세션이면 비공개도 조회) | 게시글 상세 `{ post, prev, next }`. 비admin 이 공개가 아닌 글(초안 · 예약 · 숨김)을 요청하면 404. 조회수는 공개 글일 때만 +1 | `route/blog/post.ts` |
| POST | `/api/blog/posts` | 어드민 | 게시글 생성(기본 초안, `isPublished` 면 발행 · 예약). 응답 `{ postId, status, publishedAt, revision }` | `route/blog/post.ts` |
| PUT | `/api/blog/posts/:id` | 어드민 | 레거시 수정 · 플래그 변경(본행에 직접 씀, `revision` 이 있을 때만 충돌 검사). `tagIds` 는 최대 50개(넘으면 400) | `route/blog/post.ts` |
| PUT | `/api/blog/posts/:id/draft` | 어드민 | 임시저장. 초안 · 예약 글은 본행을 제자리에서, 공개 글은 `post_drafts` 작업본에만 쓴다. **예약 글은 발행과 같은 엄격 검증**(제목 · 본문 · 카테고리가 비면 400 `VALIDATION_ERROR`, 아무것도 쓰지 않음). 충돌 시 409 `BLOG_POST_CONFLICT` | `route/blog/post.ts` |
| DELETE | `/api/blog/posts/:id/draft` | 어드민 | 작업본 버리기(멱등) | `route/blog/post.ts` |
| POST | `/api/blog/posts/:id/publish` | 어드민 | 발행 · 예약 · 예약 시각 변경 · 지금 발행 · 변경 발행(작업본 반영) | `route/blog/post.ts` |
| POST | `/api/blog/posts/:id/unpublish` | 어드민 | 발행 취소 · 예약 취소 | `route/blog/post.ts` |
| GET | `/api/blog/posts/:id/thumbnail` | 없음 | 게시글 OG 썸네일 PNG 생성(조회수 미증가). **공개 글만**: 초안 · 예약 · 숨김 · 없는 글 · 숫자 아닌 id 는 쿠키와 무관하게 404 JSON. `Cache-Control: public, max-age=3600`(발행 취소 · 숨김 뒤 오래 남지 않게 1시간) | `route/blog/thumbnail.ts` |
| GET | `/api/blog/comments` | 없음(세션을 읽음) | 댓글 목록(postId 쿼리). 비admin 은 글이 없거나 공개가 아니면 404 `BLOG_POST_NOT_FOUND`. 비밀 댓글 원문은 작성자 본인과 admin 에게만 | `route/blog/comment.ts` |
| POST | `/api/blog/comments` | 세션 | 댓글 작성. 검사 순서: 세션 없음 401 → 쓰기 한도(비admin, 사용자당 분당 5회 · 하루 50회, 수정과 같은 예산, 초과 429 `RATE_LIMIT_EXCEEDED`) → 글이 없거나(비admin 이면) 공개가 아님 404 `BLOG_POST_NOT_FOUND` → `is_comment=false` 403 `FORBIDDEN` | `route/blog/comment.ts` |
| PATCH | `/api/blog/comments/:id` | 세션 | 댓글 수정(작성자 본인). 작성과 같은 쓰기 한도(비admin, 초과 429). 응답 `{ success, postId }`. 비admin 은 글이 공개가 아니면 404 `BLOG_COMMENT_NOT_FOUND` | `route/blog/comment.ts` |
| DELETE | `/api/blog/comments/:id` | 세션 | 댓글 삭제(작성자 본인). 응답 `{ success, postId }`. 비admin 은 글이 공개가 아니면 404 `BLOG_COMMENT_NOT_FOUND` | `route/blog/comment.ts` |
| GET | `/api/blog/categories` | 없음 | 카테고리 목록(숨김 제외, 항목마다 공개 글 수 `postCount`) | `route/blog/category.ts` |
| POST | `/api/blog/categories` | 어드민 | 카테고리 생성 | `route/blog/category.ts` |
| GET | `/api/blog/tags` | 없음(admin 세션이면 전체) | 태그 목록(항목마다 공개 글 수 `postCount`). 비admin 은 공개 글이 하나 이상 붙은 태그만, admin 은 `postCount` 0 인 태그까지 전부 | `route/blog/tag.ts` |
| POST | `/api/blog/tags` | 어드민 | 태그 생성 | `route/blog/tag.ts` |
| GET | `/api/blog/tools` | 없음 | 사이트 TOOLS 공개 목록(`site_tools` 의 `section = 'tools'` 만, 숨김 제외, `sort_order`·`id` 오름차순, 세션을 읽지 않음) | `route/blog/tool.ts` |
| GET | `/api/blog/site-links` | 없음 | 사이트 링크 공개 목록 `{ about, tools }`(숨김 제외, 구역마다 `sort_order`·`id` 오름차순, 세션을 읽지 않음) | `route/blog/site-link.ts` |
| GET | `/api/blog/site-settings` | 없음 | 사이트 설정 공개 조회 `{ profile, about, tools }`(`profile` 은 행이 없으면 null, 링크는 `/site-links` 와 같은 규칙, 세션을 읽지 않음) | `route/blog/site-settings.ts` |
| GET | `/api/blog/messages/user/:userId` | 없음 | 사용자별 메시지(소셜 피드) 조회. 이미지는 작성 순서 | `route/blog/message.ts` |
| GET | `/api/blog/messages/user/:userId/profile` | 없음 | 사용자 프로필 조회(`email` 없음) | `route/blog/message.ts` |
| POST | `/api/blog/messages` | 어드민 | 메시지 작성 | `route/blog/message.ts` |
| DELETE | `/api/blog/messages/:id` | 어드민 | 메시지 삭제 | `route/blog/message.ts` |
| GET | `/api/blog/images` | 어드민 | 이미지 에셋 목록 | `route/blog/image.ts` |
| POST | `/api/blog/images/prepare` | 어드민 | 업로드 준비(assetId/uploadToken 발급) | `route/blog/image.ts` |
| DELETE | `/api/blog/images/:id` | 어드민 | 이미지 삭제 | `route/blog/image.ts` |
| POST | `/api/blog/images/complete` | 업로드토큰 | 업로드 완료 콜백(upload-server 전용, HMAC 검증) | `route/blog/image.ts` |
| GET | `/api/blog/admin/users` | 어드민 | 전체 사용자 조회 | `route/blog/admin.ts` |
| DELETE | `/api/blog/admin/users/:id` | 어드민 | 사용자 삭제 | `route/blog/admin.ts` |
| GET | `/api/blog/admin/posts` | 어드민 | 전체 게시글 조회(행마다 `publishedAt`·`status`·`hasDraft`) | `route/blog/admin.ts` |
| GET | `/api/blog/admin/posts/counts` | 어드민 | 상태별 글 수 `{ published, scheduled, draft, hidden, revising }`(`scheduled` 는 `published_at` NULL 인 발행 글 포함, 앞 네 값의 합 = 전체 글 수). `/posts/:id` 보다 먼저 등록 | `route/blog/admin.ts` |
| GET | `/api/blog/admin/posts/:id` | 어드민 | 편집 화면용 조회 `{ post, draft, revision }`(조회수 미증가) | `route/blog/admin.ts` |
| DELETE | `/api/blog/admin/posts/:id` | 어드민 | 게시글 삭제(작업본은 FK cascade) | `route/blog/admin.ts` |
| PATCH | `/api/blog/admin/posts/:id` | 어드민 | 게시글 숨김 토글(`PUT /posts/:id` 와 같은 서비스 · 규칙) | `route/blog/admin.ts` |
| GET | `/api/blog/admin/comments` | 어드민 | 전체 댓글 조회 | `route/blog/admin.ts` |
| DELETE | `/api/blog/admin/comments/:id` | 어드민 | 댓글 삭제. 응답 `{ commentId, postId }` | `route/blog/admin.ts` |
| PATCH | `/api/blog/admin/comments/:id` | 어드민 | 댓글 숨김 토글. 응답 `{ commentId, isHide, postId }` | `route/blog/admin.ts` |
| GET | `/api/blog/admin/site-links` | 어드민 | 사이트 링크 편집용 조회 `{ about, tools, version }`(숨김 포함, 항목마다 `isHide`) | `route/blog/admin.ts` |
| PUT | `/api/blog/admin/site-links` | 어드민 | 두 구역 전체 저장 `{ version, about, tools }`. `version` 불일치 · 없는 id 409 `BLOG_SITE_LINK_CONFLICT`, 중복 id 400. 응답은 GET 과 같은 모양 | `route/blog/admin.ts` |
| GET | `/api/blog/admin/site-settings` | 어드민 | 사이트 설정 편집용 조회 `{ version, profile, about, tools }`(링크는 숨김 포함, `version` 은 프로필 + 링크 전체의 해시) | `route/blog/admin.ts` |
| PUT | `/api/blog/admin/site-settings` | 어드민 | 프로필과 두 구역 링크를 한 트랜잭션으로 저장 `{ version, profile, about, tools }`. `version` 불일치 · 없는 링크 id 409 `BLOG_SITE_LINK_CONFLICT`, 검증 실패 · 중복 id 400(어느 쪽이든 아무것도 쓰지 않음). 응답은 GET 과 같은 모양 | `route/blog/admin.ts` |

파일 카운트: `post.ts` = 9, `thumbnail.ts` = 1, `comment.ts` = 4, `category.ts` = 2, `tag.ts` = 2, `tool.ts` = 1, `site-link.ts` = 1, `message.ts` = 4, `image.ts` = 4, `admin.ts` = 12. 상세: [../domains/blog.md](../domains/blog.md).

---

## mail

마운트: `/mail/accounts`, `/mail/folders`, `/mail/messages`, `/mail/drafts`, `/mail/sync`, `/mail/uploads`. 전 경로 `세션`(`withAuth`).

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| GET | `/api/mail/accounts` | 세션 | 메일 계정 목록(`sort_order asc, id asc`) | `route/mail/account.ts` |
| PUT | `/api/mail/accounts/order` | 세션 | 메일 계정 순서 저장. 바디 `{ accountIds }`(1..10개·중복 없음)가 사용자 계정 id 집합과 다르면 404 `MAIL_ACCOUNT_NOT_FOUND`. `/:accountId` 계열보다 먼저 등록 | `route/mail/account.ts` |
| GET | `/api/mail/accounts/:accountId` | 세션 | 메일 계정 상세 | `route/mail/account.ts` |
| POST | `/api/mail/accounts` | 세션 | 메일 계정 연결. 같은 사용자·이메일 중복이면 409 `MAIL_ACCOUNT_ALREADY_EXISTS` | `route/mail/account.ts` |
| PATCH | `/api/mail/accounts/:accountId` | 세션 | 메일 계정 수정(`displayName: null` 이면 이름 지움 — 2026-12-13 K-6) | `route/mail/account.ts` |
| DELETE | `/api/mail/accounts/:accountId` | 세션 | 메일 계정 삭제 | `route/mail/account.ts` |
| POST | `/api/mail/accounts/:accountId/test` | 세션 | 연결 테스트 | `route/mail/account.ts` |
| GET | `/api/mail/accounts/connect/google` | 세션 | Gmail OAuth 연결 시작(302 리다이렉트) | `route/mail/account.ts` |
| GET | `/api/mail/accounts/connect/google/callback` | 세션 | Gmail OAuth 콜백(302 리다이렉트) | `route/mail/account.ts` |
| GET | `/api/mail/folders` | 세션 | 폴더 목록(accountId 쿼리) | `route/mail/folder.ts` |
| GET | `/api/mail/messages` | 세션 | 메시지 목록(페이지네이션) | `route/mail/message.ts` |
| GET | `/api/mail/messages/search` | 세션 | 메일 검색(제목·본문 + 구조화 필터·관련도 정렬). q optional, `from/toAddress`·`hasAttachment`·`isRead`·`isStarred`·`dateFrom/To`·`folderId`·`excludeJunk`(기본 true) | `route/mail/message.ts` |
| GET | `/api/mail/messages/thread` | 세션 | 스레드 조회 | `route/mail/message.ts` |
| GET | `/api/mail/messages/senders` | 세션 | 발신자 목록 | `route/mail/message.ts` |
| GET | `/api/mail/messages/:messageId` | 세션 | 메시지 상세. 안읽음이면 읽음 처리, `?markRead=false` 면 건너뜀(`'true'`·`'false'` 외 400, 생략=`true` — 2026-12-13 K-2). `attachments[]` 에 `contentId: string \| null`, `isInline` 은 본문이 `cid:` 로 참조하는 파트만 true(K-3) | `route/mail/message.ts` |
| POST | `/api/mail/messages/mark-read` | 세션 | 읽음 표시 | `route/mail/message.ts` |
| POST | `/api/mail/messages/mark-all-read` | 세션 | 메일함/계정 전체 읽음 | `route/mail/message.ts` |
| POST | `/api/mail/messages/mark-unread` | 세션 | 안읽음 표시 | `route/mail/message.ts` |
| POST | `/api/mail/messages/star` | 세션 | 별표 | `route/mail/message.ts` |
| POST | `/api/mail/messages/unstar` | 세션 | 별표 해제 | `route/mail/message.ts` |
| POST | `/api/mail/messages/move` | 세션 | 폴더 이동. 찾은 메일에 대상 폴더와 다른 계정 메일이 섞이면 404 `MAIL_FOLDER_NOT_FOUND`(2026-12-13) | `route/mail/message.ts` |
| POST | `/api/mail/messages/delete` | 세션 | 삭제 | `route/mail/message.ts` |
| POST | `/api/mail/messages/send` | 세션 | 메일 발송(rate-limit) | `route/mail/message.ts` |
| POST | `/api/mail/messages/:messageId/reply` | 세션 + rate limit | 답장. send 와 같은 예산(`mail:messages:send`, 60초/20회). `X-RateLimit-*` 헤더, 초과 시 429. Gmail 은 원문 스레드로 발송, 제목에 이미 `Re:`·`회신:`·`답장:` 이 있으면 접두를 다시 붙이지 않음(2026-12-13 K-5) | `route/mail/message.ts` |
| POST | `/api/mail/messages/:messageId/forward` | 세션 + rate limit | 전달. 위와 같은 예산·헤더·429. 본문 = `bodyHtml`(없으면 '') + Forwarded 머리 + 원문, 원문 첨부 동반(cid 참조 파트는 같은 Content-ID), 조립한 본문 바이트 + 업로드 + 원문 첨부 합계 25MB 초과 시 413 `MAIL_UPLOAD_TOO_LARGE`(2026-12-13 K-4, 본문 바이트는 같은 날 보완). 제목의 기존 `Fwd:`·`FW:`·`전달:` 은 유지(K-5) | `route/mail/message.ts` |
| GET | `/api/mail/messages/:messageId/attachments/:attachmentId` | 세션 | 첨부파일 다운로드. `Content-Disposition: attachment; filename="<ASCII 대체>"; filename*=UTF-8''<인코딩>` | `route/mail/message.ts` |
| POST | `/api/mail/drafts` | 세션 | 임시보관 메일 생성(로컬 전용, `isDraft=true`, 계정 drafts 폴더에 저장) | `route/mail/draft.ts` |
| PUT | `/api/mail/drafts/:id` | 세션 | 임시보관 메일 수정(부분 업데이트). 선택 `accountId`: 소유 확인(아니면 404 `MAIL_ACCOUNT_NOT_FOUND`) 뒤 그 계정 drafts 폴더로 옮기고 보낸 사람을 그 계정으로 바꿈(2026-12-13 K-7) | `route/mail/draft.ts` |
| DELETE | `/api/mail/drafts/:id` | 세션 | 임시보관 메일 삭제(발송 후 정리 포함) | `route/mail/draft.ts` |
| POST | `/api/mail/sync` | 세션 | Incremental 동기화(rate-limit) | `route/mail/sync.ts` |
| POST | `/api/mail/sync/historical` | 세션 | Historical 배치 동기화 | `route/mail/sync.ts` |
| GET | `/api/mail/sync/status` | 세션 | 동기화 상태 조회 | `route/mail/sync.ts` |
| POST | `/api/mail/uploads` | 세션 | 첨부/인라인 이미지 업로드(multipart) | `route/mail/upload.ts` |
| DELETE | `/api/mail/uploads/:uploadId` | 세션 | 업로드 파일 삭제 | `route/mail/upload.ts` |

파일 카운트: `account.ts` = 9, `folder.ts` = 1, `message.ts` = 16, `draft.ts` = 3, `sync.ts` = 3, `upload.ts` = 2. 상세: [../domains/mail.md](../domains/mail.md).

2026-12-13(BE-3) 동작 변화(요청·응답 모양 불변): `mark-read`·`mark-unread`·`star`·`unstar`·`move`·`delete` 는 존재하고 소유한 id 만 처리하고 하나도 없을 때만 404 `MAIL_MESSAGE_NOT_FOUND` 다(이전에는 하나라도 없으면 전체 404). `move`·`delete` 뒤 폴더 카운트를 다시 센다. `mark-all-read` 는 DB 를 먼저 확정한 뒤 원격에 반영한다.

---

## spotify

마운트: `/spotify/accounts`, `/spotify/keys`, `/spotify`(data), `/spotify/playing`, `/spotify/widget-tokens`.

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| GET | `/api/spotify/accounts` | 세션 | Spotify 계정 목록 | `route/spotify/account.ts` |
| GET | `/api/spotify/accounts/connect` | 세션 | Spotify OAuth 연결 시작(302) | `route/spotify/account.ts` |
| GET | `/api/spotify/accounts/connect/callback` | 세션 | Spotify OAuth 콜백(302) | `route/spotify/account.ts` |
| GET | `/api/spotify/accounts/:accountId` | 세션 | 계정 상세 | `route/spotify/account.ts` |
| PATCH | `/api/spotify/accounts/:accountId` | 세션 | 계정 수정 | `route/spotify/account.ts` |
| DELETE | `/api/spotify/accounts/:accountId` | 세션 | 계정 삭제 | `route/spotify/account.ts` |
| GET | `/api/spotify/keys` | 세션 | Spotify API 키 목록 | `route/spotify/key.ts` |
| POST | `/api/spotify/keys` | 세션 | Spotify API 키 발급 | `route/spotify/key.ts` |
| DELETE | `/api/spotify/keys/:id` | 세션 | Spotify API 키 삭제 | `route/spotify/key.ts` |
| GET | `/api/spotify/now-playing` | spotify-key\|세션 | 현재 재생 트랙 | `route/spotify/data.ts` |
| GET | `/api/spotify/playlists` | spotify-key\|세션 | 플레이리스트 목록 | `route/spotify/data.ts` |
| GET | `/api/spotify/playing/:token` | widget-token + IP rate limit | 위젯 SVG(now-playing 렌더). 토큰+IP 분당 60회 초과 시 429, `X-RateLimit-*` 헤더 | `route/spotify/playing.ts` |
| GET | `/api/spotify/playing/:token/widget` | widget-token + IP rate limit | 위젯 HTML. 위와 동일 한도 | `route/spotify/playing.ts` |
| GET | `/api/spotify/playing/:token/data` | widget-token + IP rate limit | 위젯 데이터 JSON(CORS `*`). 위와 동일 한도 | `route/spotify/playing.ts` |
| GET | `/api/spotify/widget-tokens` | 세션 | 위젯 토큰 목록 | `route/spotify/widget-token.ts` |
| POST | `/api/spotify/widget-tokens` | 세션 | 위젯 토큰 발급 | `route/spotify/widget-token.ts` |
| DELETE | `/api/spotify/widget-tokens/:id` | 세션 | 위젯 토큰 삭제 | `route/spotify/widget-token.ts` |
| PATCH | `/api/spotify/widget-tokens/:id/active` | 세션 | 위젯 토큰 활성 토글 | `route/spotify/widget-token.ts` |

> `/api/spotify/playing/*` 은 `securityExcludePaths`(`index.ts`)에 포함돼 보안헤더가 제외된다.

파일 카운트: `account.ts` = 6, `key.ts` = 3, `data.ts` = 2, `playing.ts` = 3, `widget-token.ts` = 4. 상세: [../domains/spotify.md](../domains/spotify.md).

---

## resume

마운트: `/resume`. 공개 web 이력서 조회 제외 전 경로 `세션`(핸들러 내 `getSession`).

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| GET | `/api/resume/public/web` | 없음(공개) | 최신 웹 이력서(web) 조회 — resume.gumyo.net 소비 | `route/resume/resume.ts` |
| PATCH | `/api/resume/web` | 어드민 | 웹 이력서(web) 수정 — resume.gumyo.net 인라인 편집 | `route/resume/resume.ts` |
| GET | `/api/resume` | 세션 | 내 이력서 목록(페이지네이션) | `route/resume/resume.ts` |
| GET | `/api/resume/:id` | 세션 | 이력서 상세 | `route/resume/resume.ts` |
| POST | `/api/resume` | 세션 | 이력서 생성 | `route/resume/resume.ts` |
| PATCH | `/api/resume/:id` | 세션 | 이력서 수정 | `route/resume/resume.ts` |
| DELETE | `/api/resume/:id` | 세션 | 이력서 삭제 | `route/resume/resume.ts` |

파일 카운트: `resume.ts` = 7. 상세: [../domains/resume.md](../domains/resume.md).

---

## calendar

마운트: `/calendar/events`, `/calendar/groups`, `/calendar/subscription`, `/calendar`(ics). events/groups/subscription 은 `세션`(핸들러 내 `getSession`), ics 는 URL 토큰.

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| GET | `/api/calendar/events` | 세션 | 월별 이벤트 조회 | `route/calendar/event.ts` |
| GET | `/api/calendar/events/range` | 세션 | 기간 범위 이벤트 조회 | `route/calendar/event.ts` |
| GET | `/api/calendar/events/detail/:uid` | 세션 | 이벤트 상세 | `route/calendar/event.ts` |
| POST | `/api/calendar/events` | 세션 | 이벤트 생성(201). `dtend < dtstart` 400, 남의/없는 `groupId` 404 `CALENDAR_GROUP_NOT_FOUND` | `route/calendar/event.ts` |
| POST | `/api/calendar/events/create` | 세션 | 이벤트 생성(매퍼 바디, 201). 같은 400/404 검사 | `route/calendar/event.ts` |
| PUT | `/api/calendar/events/:uid` | 세션 | 이벤트 전체 수정. 같은 400/404 검사 | `route/calendar/event.ts` |
| PATCH | `/api/calendar/events/:uid` | 세션 | 이벤트 부분 수정. 날짜를 둘 다 보낸 경우 역전이면 400, 남의 `groupId` 404 | `route/calendar/event.ts` |
| DELETE | `/api/calendar/events/:uid` | 세션 | 이벤트 삭제(204) | `route/calendar/event.ts` |
| GET | `/api/calendar/groups` | 세션 | 캘린더 그룹 목록 | `route/calendar/group.ts` |
| POST | `/api/calendar/groups` | 세션 | 그룹 생성(201) | `route/calendar/group.ts` |
| PATCH | `/api/calendar/groups/:id` | 세션 | 그룹 수정. 갱신 후 행을 못 읽으면 404 `CALENDAR_GROUP_NOT_FOUND`(응답 `data` 가 `null` 이 되지 않음) | `route/calendar/group.ts` |
| DELETE | `/api/calendar/groups/:id` | 세션 | 그룹 삭제(204) | `route/calendar/group.ts` |
| GET | `/api/calendar/subscription` | 세션 | 구독 정보(caldav/ics URL) 조회 | `route/calendar/subscription.ts` |
| POST | `/api/calendar/subscription` | 세션 | 구독 생성 | `route/calendar/subscription.ts` |
| POST | `/api/calendar/subscription/regenerate` | 세션 | CalDAV 토큰 재발급 | `route/calendar/subscription.ts` |
| POST | `/api/calendar/subscription/regenerate-ics` | 세션 | ICS 토큰 재발급 | `route/calendar/subscription.ts` |
| GET | `/api/calendar/:icsToken` | 구독토큰 | ICS 피드 다운로드(`.ics`). 4차 P-18: `DTSTAMP:` 줄을 제외한 본문 해시로 약한 `ETag`(`W/"<32자>"`)를 붙이고, `If-None-Match` 에 그 값(`*`·`W/` 접두 포함)이 있으면 **본문 없이 304**(`ETag`·`Cache-Control` 만 재전송). 200 응답의 본문·`Content-Type`·`Content-Disposition`·`Cache-Control` 은 불변 | `route/calendar/ics.ts` |

파일 카운트: `event.ts` = 8, `group.ts` = 4, `subscription.ts` = 4, `ics.ts` = 1. 상세: [../domains/calendar.md](../domains/calendar.md).

### CalDAV (`/caldav`, 최상위 마운트)

`app.route('/caldav', caldav)` 로 `/api` 밖에 마운트된다. 데이터 접근 경로(PROPFIND/REPORT/GET/PUT/DELETE)는 `구독토큰`(URL `:token` → `resolveToken`→`getSubscriptionByToken`)으로 인증하지만, OPTIONS·PROPPATCH·MKCALENDAR 핸들러는 토큰을 검증하지 않고 정적/no-op 응답(capability·207 no-op·201)만 반환한다. `securityExcludePaths` 에 `/caldav/` 포함. `route.use('*', ...)` 는 전용 에러 핸들러(엔드포인트 아님). 총 **24개** 라우트 등록(`route.on`/`route.get`/`route.put`/`route.delete`).

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| OPTIONS | `/caldav/:token`, `/caldav/:token/*` | 없음(토큰 미검증) | DAV capability(`DAV`/`Allow` 헤더, 정적) | `route/calendar/caldav.ts` |
| PROPFIND | `/caldav/:token`, `/caldav/:token/` | 구독토큰 | principal PROPFIND(207) | `route/calendar/caldav.ts` |
| PROPFIND | `/caldav/:token/default`, `/caldav/:token/default/` | 구독토큰 | calendar collection PROPFIND(207) | `route/calendar/caldav.ts` |
| REPORT | `/caldav/:token`, `/caldav/:token/`, `/caldav/:token/default`, `/caldav/:token/default/` | 구독토큰 | multiget/query/sync-collection/free-busy | `route/calendar/caldav.ts` |
| PROPPATCH | `/caldav/:token`, `/caldav/:token/`, `/caldav/:token/*` | 없음(토큰 미검증) | PROPPATCH no-op(207) | `route/calendar/caldav.ts` |
| MKCALENDAR | `/caldav/:token/*` | 없음(토큰 미검증) | MKCALENDAR(201) | `route/calendar/caldav.ts` |
| GET | `/caldav/:token`, `/caldav/:token/`, `/caldav/:token/default`, `/caldav/:token/default/` | 구독토큰 | 전체 캘린더 ICS 반환 | `route/calendar/caldav.ts` |
| GET | `/caldav/:token/default/:uid` | 구독토큰 | 이벤트 단건 ICS(ETag) | `route/calendar/caldav.ts` |
| PUT | `/caldav/:token/default/:uid` | 구독토큰 | 이벤트 upsert(201/204, ICS 파싱) | `route/calendar/caldav.ts` |
| DELETE | `/caldav/:token/default/:uid` | 구독토큰 | 이벤트 삭제(204) | `route/calendar/caldav.ts` |
| GET | `/caldav/:token/:uid` | 구독토큰 | 이벤트 단건 ICS(default 없는 경로) | `route/calendar/caldav.ts` |
| PUT | `/caldav/:token/:uid` | 구독토큰 | 이벤트 upsert(default 없는 경로) | `route/calendar/caldav.ts` |
| DELETE | `/caldav/:token/:uid` | 구독토큰 | 이벤트 삭제(default 없는 경로) | `route/calendar/caldav.ts` |

> 위 표는 핸들러 단위로 경로 변형을 묶었다. 등록 수 = OPTIONS 2 + PROPFIND 4 + REPORT 4 + PROPPATCH 3 + MKCALENDAR 1 + GET 4 + (default/:uid) GET·PUT·DELETE 3 + (:token/:uid) GET·PUT·DELETE 3 = **24**.

---

## drive

마운트: `/drive`(asset), `/drive/folders`(folder), `/drive/lifecycle`(lifecycle).

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| POST | `/api/drive/assets` | 세션 | 파일 업로드(multipart, 직접) | `route/drive/asset.ts` |
| POST | `/api/drive/assets/prepare` | 세션 | 업로드 사전 등록(preparing). body `driveAssetPrepareSchema` 검증 | `route/drive/asset.ts` |
| POST | `/api/drive/assets/:assetId/status` | upload-server secret + 업로드토큰 | 업로드 상태 갱신(upload-server). 응답 `{ id, uploadStatus, s3Key }` | `route/drive/asset.ts` |
| POST | `/api/drive/assets/:assetId/complete` | upload-server 시크릿 + 업로드토큰 | 업로드 완료 콜백. `sizeBytes` 실측값으로 쿼터 재검증(초과 413) · 해시 중복 409 | `route/drive/asset.ts` |
| POST | `/api/drive/assets/:assetId/gdrive-token` | upload-server secret + 업로드토큰 | Google Drive access token 발급(upload-server, `requireUploadServer` 게이트) | `route/drive/asset.ts` |
| GET | `/api/drive/assets` | 세션 | 파일 목록(페이지네이션) | `route/drive/asset.ts` |
| GET | `/api/drive/assets/:assetId` | 세션 | 파일 상세 + 다운로드 URL | `route/drive/asset.ts` |
| PATCH | `/api/drive/assets/:assetId` | 세션 | 파일 수정(공개설정/폴더이동) | `route/drive/asset.ts` |
| DELETE | `/api/drive/assets/:assetId` | 세션 | 파일 삭제 | `route/drive/asset.ts` |
| GET | `/api/drive/assets/:assetId/download` | 세션 | 파일 스트림 다운로드(L3 gdrive → L1 R2 폴백) | `route/drive/asset.ts` |
| GET | `/api/drive/quota` | 세션 | 저장 공간 사용량 | `route/drive/asset.ts` |
| POST | `/api/drive/folders` | 세션 | 폴더 생성(201) | `route/drive/folder.ts` |
| GET | `/api/drive/folders` | 세션 | 폴더 목록 | `route/drive/folder.ts` |
| GET | `/api/drive/folders/:folderId` | 세션 | 폴더 상세 + breadcrumb | `route/drive/folder.ts` |
| PATCH | `/api/drive/folders/:folderId` | 세션 | 폴더 수정(이름/이동) | `route/drive/folder.ts` |
| DELETE | `/api/drive/folders/:folderId` | 세션 | 폴더 삭제 | `route/drive/folder.ts` |
| GET·POST | `/api/drive/lifecycle/evict-r2` | cron-secret | R2 stale 축출 — **Vercel cron**(`0 3 * * *`) | `route/drive/lifecycle.ts` |
| GET·POST | `/api/drive/lifecycle/evict-local` | cron-secret | 로컬 FIFO 축출(cron 미등록) | `route/drive/lifecycle.ts` |
| GET·POST | `/api/drive/lifecycle/auto-promote` | cron-secret | 계층 자동 승격 — **Vercel cron**(`0 5 * * *`) | `route/drive/lifecycle.ts` |

파일 카운트: `asset.ts` = 11, `folder.ts` = 5, `lifecycle.ts` = 3. 상세: [../domains/drive.md](../domains/drive.md).

---

## logs

마운트: `/logs/device-keys`(device-key), `/logs`(log-event).

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| POST | `/api/logs` | device-key | 로그 이벤트 수집(디바이스). 본문 1MB 초과 413 `LOG_BATCH_TOO_LARGE` | `route/logs/log-event.ts` |
| POST | `/api/logs/batch` | device-key | 로그 배치 수집(최대 50건). 본문 1MB 초과 413 `LOG_BATCH_TOO_LARGE` | `route/logs/log-event.ts` |
| GET | `/api/logs` | 어드민 | 로그 이벤트 목록 조회 | `route/logs/log-event.ts` |
| GET | `/api/logs/purge` | cron-secret | **Vercel Cron**(`40 4 * * *`) — 정책 삭제 + 보존 삭제(`weather_api_log`·`mail_sync_logs`·완료 `mail_sync_sessions`) | `route/logs/purge.ts` |
| POST | `/api/logs/purge` | 어드민 | 보관기간 경과 로그 정리(수동, 정책 삭제만) | `route/logs/log-event.ts` |
| PATCH | `/api/logs/:id/resolve` | 어드민 | 로그 이벤트 해소 처리 | `route/logs/log-event.ts` |
| GET | `/api/logs/device-keys` | 어드민 | 디바이스 키 목록 | `route/logs/device-key.ts` |
| POST | `/api/logs/device-keys` | 어드민 | 디바이스 키 발급 | `route/logs/device-key.ts` |
| DELETE | `/api/logs/device-keys/:id` | 어드민 | 디바이스 키 폐기 | `route/logs/device-key.ts` |

파일 카운트: `log-event.ts` = 5, `device-key.ts` = 3. 상세: [../domains/logs.md](../domains/logs.md) · [../logging.md](../logging.md).

---

## ai

마운트: `/ai/providers`(connection), `/ai/prompts`(prompt), `/ai/attachments`(attachment), `/ai/sessions`(session), `/ai`(chat), `/ai`(model). 전 경로 `세션`. chat send·completion·attachment 업로드는 사용자당 rate limit.

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| GET | `/api/ai/providers` | 세션 | AI 프로바이더 연결 목록(자격증명 제외) | `route/ai/connection.ts` |
| POST | `/api/ai/providers` | 세션 | 연결(등록·재인증) — 저장 전 verify | `route/ai/connection.ts` |
| PATCH | `/api/ai/providers/:providerId` | 세션 | 연결 수정(displayName/status) | `route/ai/connection.ts` |
| DELETE | `/api/ai/providers/:providerId` | 세션 | 연결 삭제 | `route/ai/connection.ts` |
| GET | `/api/ai/:provider/models` | 세션 | 캐시된 모델 목록(캐시 전용, 자동 갱신 없음) | `route/ai/model.ts` |
| POST | `/api/ai/:provider/models/refresh` | 세션 | 모델 fetch 후 캐시 교체 | `route/ai/model.ts` |
| GET | `/api/ai/prompts` | 세션 | 프롬프트 템플릿 목록 | `route/ai/prompt.ts` |
| POST | `/api/ai/prompts` | 세션 | 프롬프트 생성 | `route/ai/prompt.ts` |
| PATCH | `/api/ai/prompts/:promptId` | 세션 | 프롬프트 수정 | `route/ai/prompt.ts` |
| DELETE | `/api/ai/prompts/:promptId` | 세션 | 프롬프트 삭제 | `route/ai/prompt.ts` |
| GET | `/api/ai/sessions` | 세션 | 채팅 세션 목록 | `route/ai/session.ts` |
| POST | `/api/ai/sessions` | 세션 | 세션 생성(연결 검증) | `route/ai/session.ts` |
| PATCH | `/api/ai/sessions/:sessionId` | 세션 | 세션 수정 | `route/ai/session.ts` |
| DELETE | `/api/ai/sessions/:sessionId` | 세션 | 세션 삭제 | `route/ai/session.ts` |
| GET | `/api/ai/sessions/:sessionId/messages` | 세션 | 세션 메시지 목록 | `route/ai/session.ts` |
| POST | `/api/ai/sessions/:sessionId/messages` | 세션 + rate limit | 메시지 전송·응답 생성 | `route/ai/chat.ts` |
| POST | `/api/ai/sessions/:sessionId/messages/stream` | 세션 + rate limit | 메시지 전송·SSE 스트리밍 응답(delta/done/error) | `route/ai/chat.ts` |
| POST | `/api/ai/completions` | 세션 + rate limit | 세션 없는 단발 completion(도메인 융합) | `route/ai/chat.ts` |
| POST | `/api/ai/completions/stream` | 세션 + rate limit | 단발 completion SSE 스트리밍(delta/done/error) | `route/ai/chat.ts` |
| POST | `/api/ai/attachments` | 세션 + rate limit | 이미지 업로드(vision, R2). 본문 21MB(20MB + 멀티파트 여유) 초과 시 413 `AI_ATTACHMENT_TOO_LARGE` | `route/ai/attachment.ts` |
| DELETE | `/api/ai/attachments/:attachmentId` | 세션 | 이미지 삭제 | `route/ai/attachment.ts` |

파일 카운트: `connection.ts` = 4, `model.ts` = 2, `prompt.ts` = 4, `session.ts` = 5, `chat.ts` = 4, `attachment.ts` = 2. 상세: [../domains/ai.md](../domains/ai.md).

---

## metrics

마운트: `/metrics/ingest`(ingest), `/metrics/tokens`(token), `/metrics`(query), `/metrics`(archive). 더 구체적인 접두사(`/metrics/ingest`·`/metrics/tokens`)를 `/metrics` 앞에 등록한다.

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| POST | `/api/metrics/ingest` | metrics-token(client)+rate limit | 단건 수집(본문 128KB 또는 payload 직렬화 64KB 초과 시 413 `METRICS_PAYLOAD_TOO_LARGE`). 응답 `{count}` | `route/metrics/ingest.ts` |
| POST | `/api/metrics/ingest/batch` | metrics-token(client)+rate limit | 배치 수집(1~50건, 초과 시 413 `METRICS_BATCH_TOO_LARGE`. 본문 4MB 상한도 같은 코드). 응답 `{count}` | `route/metrics/ingest.ts` |
| GET | `/api/metrics/tokens` | metrics-token(admin) | metrics 토큰 목록 | `route/metrics/token.ts` |
| POST | `/api/metrics/tokens` | metrics-token(admin) | 토큰 발급(평문 `{id,token}` 1회) | `route/metrics/token.ts` |
| DELETE | `/api/metrics/tokens/:id` | metrics-token(admin) | 토큰 폐기(없으면 404) | `route/metrics/token.ts` |
| GET | `/api/metrics/devices` | metrics-token(admin) | 디바이스 목록(online 계산) | `route/metrics/query.ts` |
| GET | `/api/metrics/logs` | metrics-token(admin) | 수집 로그 목록(`paginatedResponse`) | `route/metrics/query.ts` |
| GET | `/api/metrics/series` | metrics-token(admin) | payload 수치 필드 시계열(디바이스 미존재 404) | `route/metrics/query.ts` |
| GET·POST | `/api/metrics/archive` | cron-secret | 핫 보관(7일) 경과 로그를 R2 아카이브 후 삭제 — **Vercel cron**(`20 4 * * *`) | `route/metrics/archive.ts` |

파일 카운트: `ingest.ts` = 2, `token.ts` = 3, `query.ts` = 3, `archive.ts` = 1. 상세: [../domains/metrics.md](../domains/metrics.md).

---

## 페이지 / well-known (최상위 마운트, `/api` 밖)

`app.route('', createPage(...))`. `home`·`policy`·`well-known` 은 공개. `securityExcludeExactPaths` 에 `/`·`/policy`, `securityExcludePaths` 에 `/.well-known/caldav` 포함.

| Method | 전체 Path | 인증 | 설명 | 핸들러 파일 |
|--------|-----------|------|------|-------------|
| GET | `/` | 없음 | 홈(SSR 랜딩) | `page/home.tsx` |
| GET | `/favicon.ico` | 없음 | 파비콘 | `page/home.tsx` |
| GET | `/policy` | 없음 | 개인정보처리방침·이용약관(SSR) | `page/policy.tsx` |
| GET | `/.well-known/caldav`, `/.well-known/caldav/` | 없음 | CalDAV 디스커버리 → `/caldav/{token}/` 301 | `page/well-known.ts` |
| PROPFIND | `/.well-known/caldav`, `/.well-known/caldav/` | 없음 | CalDAV 디스커버리(PROPFIND) | `page/well-known.ts` |
| PROPFIND | `/` | 없음 | Basic-auth 토큰 → caldav 301 fallback | `page/well-known.ts` |
| PROPFIND | `/principals/`, `/principals/*` | 없음 | principals PROPFIND fallback | `page/well-known.ts` |
| PROPFIND | `/calendar/dav/*` | 없음 | 클라이언트 dav 경로 fallback | `page/well-known.ts` |

파일 카운트: `home.tsx` = 2, `policy.tsx` = 1, `well-known.ts` = 8.

### 어드민 SSR (`/admin/*`)

`page/admin/index.ts` 가 `/admin` 하위로 로그인·대시보드 및 16개 도메인 페이지를 마운트한다(ai 는 providers·sessions·prompts 3개 마운트). 각 서브앱은 `app.use('*', requireAdminPage(...))`(`page/admin/guard.ts`)로 `어드민` 게이팅, **SSR(JSX) + 폼 POST → 303** 패턴(CSR 없음). 개별 페이지·폼 POST 경로는 이 문서가 소유하지 않는다 — [../admin-features.md](../admin-features.md) 로 위임.

| 대표 경로(마운트 접두사) | 핸들러 |
|--------------------------|--------|
| `GET /admin/styles.css` | `page/admin/index.ts`(디자인토큰 CSS, 게이트 없음) |
| `/admin/login` | `page/admin/login.tsx` |
| `/admin`(대시보드) | `page/admin/dashboard.tsx` |
| `/admin/{users,sessions,api/tokens,api/logs,logs,blog,messages,weather,mail,spotify,resumes,calendar,drive,ai/providers,ai/sessions,ai/prompts}` | `page/admin/pages/*` |
| `/admin/blog/tools`(Blog 그룹의 TOOLS 관리, `blog` 와 별도 파일) | `page/admin/pages/tools.tsx` |

---

## Vercel cron (`vercel.json`)

`vercel.json` `crons` 에 등록된 스케줄 호출 대상(경로는 `rewrites` 로 `/api` Hono 앱에 전달):

| 경로 | 스케줄 | 대응 핸들러 |
|------|--------|-------------|
| `/api/drive/lifecycle/evict-r2` | `0 3 * * *` | `route/drive/lifecycle.ts` (GET·POST `/evict-r2`) |
| `/api/drive/lifecycle/auto-promote` | `0 5 * * *` | `route/drive/lifecycle.ts` (GET·POST `/auto-promote`) |
| `/api/metrics/archive` | `20 4 * * *` | `route/metrics/archive.ts` (GET·POST `/archive`) |
| `/api/logs/purge` | `40 4 * * *` | `route/logs/purge.ts` (**GET 전용** — 같은 경로의 어드민 POST 를 흡수하지 않도록) |

---

## 파일별 라우트 카운트 (자기검증)

| 파일 | 카운트 | 파일 | 카운트 |
|------|:---:|------|:---:|
| `route/health.ts` | 1 | `route/mail/account.ts` | 9 |
| `route/auth/oauth.ts` | 1 | `route/mail/folder.ts` | 1 |
| `route/auth/token.ts` | 3 | `route/mail/message.ts` | 16 |
| `route/badge.ts` | 2 | `route/mail/sync.ts` | 3 |
| `route/weather/weather.ts` | 4 | `route/mail/upload.ts` | 2 |
| `route/weather/location.ts` | 3 | `route/spotify/account.ts` | 6 |
| `route/weather/key.ts` | 4 | `route/spotify/key.ts` | 3 |
| `route/weather/mock.ts` | 4 | `route/spotify/data.ts` | 2 |
| `route/blog/post.ts` | 9 | `route/spotify/playing.ts` | 3 |
| `route/blog/thumbnail.ts` | 1 | `route/spotify/widget-token.ts` | 4 |
| `route/blog/comment.ts` | 4 | `route/resume/resume.ts` | 7 |
| `route/blog/category.ts` | 2 | `route/calendar/event.ts` | 8 |
| `route/blog/tag.ts` | 2 | `route/calendar/group.ts` | 4 |
| `route/blog/message.ts` | 4 | `route/calendar/subscription.ts` | 4 |
| `route/blog/image.ts` | 4 | `route/calendar/ics.ts` | 1 |
| `route/blog/admin.ts` | 12 | `route/calendar/caldav.ts` | 24 |
| `route/drive/asset.ts` | 11 | `route/logs/log-event.ts` | 5 |
| `route/drive/folder.ts` | 5 | `route/logs/device-key.ts` | 3 |
| `route/drive/lifecycle.ts` | 3 | `route/ai/connection.ts` | 4 |
| `route/ai/model.ts` | 2 | `route/ai/prompt.ts` | 4 |
| `route/ai/session.ts` | 5 | `route/ai/chat.ts` | 4 |
| `route/ai/attachment.ts` | 2 | `route/mail/draft.ts` | 3 |
| `route/metrics/ingest.ts` | 2 | `route/metrics/token.ts` | 3 |
| `route/metrics/query.ts` | 3 | `route/metrics/archive.ts` | 1 |
| `route/logs/purge.ts` | 1 | `route/blog/tool.ts` | 1 |
| `route/blog/site-link.ts` | 1 | | |

- API(`/api/*`) 라우트 등록 합계 = **197**(2026-12-17 사이트 설정으로 +3: 신규 `route/blog/site-settings.ts` 1(`GET /site-settings`), `route/blog/admin.ts` 12 → 14(`GET·PUT /site-settings`). 그 이전 194 — 2026-12-17 사이트 링크로 +3: 신규 `route/blog/site-link.ts` 1(`GET /site-links`), `route/blog/admin.ts` 10 → 12(`GET·PUT /site-links`). 그 이전 191 — 2026-12-16 블로그 재디자인 API 로 +8: `route/blog/post.ts` 4 → 9(`GET /feed`·`PUT /:id/draft`·`DELETE /:id/draft`·`POST /:id/publish`·`POST /:id/unpublish`), `route/blog/admin.ts` 8 → 10(`GET /posts/counts`·`GET /posts/:id`), 신규 `route/blog/tool.ts` 1(`GET /tools`). 그 이전 183 — 2026-12-13 `route/mail/account.ts` 에 `PUT /order` 1개 추가. 그 이전 182 — 4차 배치는 라우트 증감 없음. 2026-09-07 3차 배치에서 `route/logs/purge.ts` 의 크론 GET 1개 추가. 그 이전 181 = 기존 172 + metrics 9 — heartbeat-check 는 2026-07-22 사용자 결정으로 제거, archive 는 같은 날 추가). CalDAV(`/caldav/*`) = **24**. 페이지/well-known = **11**(`home` 2 + `policy` 1 + `well-known` 8). 메타(`index.ts` 인라인) = **2**(비프로덕션). 어드민(`/admin/*`)은 위임(카운트 제외).
