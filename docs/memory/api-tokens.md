# API 토큰

작성: 2026-12-28. 사용자가 발급한 토큰으로 프로그램이 hub 의 API 를 부르는 방법, 토큰의 권한, 요청 한도를 적는다. 코드는 `src/api_grant.rs`(주소와 권한의 표), `src/api_token.rs`(발급과 확인), `src/api_limit.rs`(한도), `src/middleware/program.rs`(확인하는 순서)에 있다.

```bash
curl https://api.gumyo.net/api/calendar/groups -H 'Authorization: Bearer hub_...'
```

## 1. 권한

권한의 이름은 `범위:자원:동작` 이다. 자원과 동작은 역할이 쓰는 것과 같다(`src/access.rs`).

| 범위 | 뜻 | 예 |
| --- | --- | --- |
| `own` | 토큰 주인 본인의 것. 사람은 로그인만 하면 되므로 역할에는 없고 토큰에만 있다 | `own:calendar:read` |
| `all` | 모두의 것을 관리하는 기능. 주인의 역할에도 같은 권한이 있어야 한다 | `all:post:write` |

- 요청할 때마다 토큰의 권한과 주인의 **지금** 역할을 함께 본다. 역할이 빠지거나, 차단되거나, 토큰을 폐기하면 다음 요청부터 막힌다. 저장해 두는 시간은 없다.
- 역할이 늘어도 토큰의 권한은 늘지 않는다. 권한을 바꾸려면 새로 발급한다.
- 발급할 때 주인의 역할에 없는 권한은 고를 수 없다. 고를 수 있는 것과 그것이 여는 주소는 `GET /api/auth/token/permissions` 가 준다.
- 토큰의 권한은 핸들러 안의 `Permitted` 와 `Requester::can` 에도 적용된다. 관리자의 토큰이라도 `all:post:read` 가 없으면 공개하지 않은 글이 보이지 않는다.
- 쿠키와 토큰이 함께 오면 토큰만 본다.
- `own:drive:write` 로 파일을 공개로 바꿀 수 있다. `own:mail:send` 는 메일을 실제로 보내므로 `own:mail:write` 와 나눴다.
- `POST /api/memo/mcp` 는 `own:memo:read` 로 열리고, 고치는 도구는 `own:memo:write`, 휴지통에 넣는 도구는 `own:memo:delete` 가 더 있어야 한다. 없으면 그 도구는 목록에 나오지 않고 부를 수도 없다.
- `POST /api/memo/mutations` 에 지우는 일이 하나라도 있으면 `own:memo:delete` 도 있어야 한다. 없으면 아무것도 하지 않고 거절한다.

## 2. 토큰으로 부를 수 있는 주소

`src/api_grant.rs` 의 표에 있는 주소만 된다. 표에 없으면 403 `API_TOKEN_NOT_ACCEPTED` 다. 주소를 새로 만들면 토큰으로는 부를 수 없는 것이 기본이다. 열려면 표에 한 줄을 더한다. 표의 주소가 실제로 있는지는 `cargo test program` 이 모두 불러 확인한다.

### 본인의 것

| 권한 | 주소 |
| --- | --- |
| `own:calendar:read` | `GET /api/calendar/events`<br>`GET /api/calendar/events/range`<br>`GET /api/calendar/events/search`<br>`GET /api/calendar/events/detail/{uid}`<br>`GET /api/calendar/groups` |
| `own:calendar:write` | `POST /api/calendar/events`<br>`POST /api/calendar/events/create`<br>`PUT /api/calendar/events/{uid}`<br>`PATCH /api/calendar/events/{uid}`<br>`POST /api/calendar/groups`<br>`PUT /api/calendar/groups/order`<br>`PATCH /api/calendar/groups/{id}` |
| `own:calendar:delete` | `DELETE /api/calendar/events/{uid}`<br>`DELETE /api/calendar/groups/{id}` |
| `own:drive:read` | `GET /api/drive/assets`<br>`GET /api/drive/assets/{id}`<br>`GET /api/drive/assets/{id}/download`<br>`GET /api/drive/assets/{id}/download-url`<br>`GET /api/drive/folders`<br>`GET /api/drive/folders/{id}`<br>`GET /api/drive/quota`<br>`GET /api/drive/usage` |
| `own:drive:write` | `POST /api/drive/assets`<br>`POST /api/drive/assets/prepare`<br>`PATCH /api/drive/assets/{id}`<br>`POST /api/drive/folders`<br>`PATCH /api/drive/folders/{id}`<br>`POST /api/drive/items/move`<br>`POST /api/drive/items/visibility` |
| `own:drive:delete` | `DELETE /api/drive/assets/{id}`<br>`DELETE /api/drive/folders/{id}`<br>`POST /api/drive/items/delete` |
| `own:memo:read` | `GET /api/memo/bootstrap`<br>`GET /api/memo/pages/{id}/automations`<br>`GET /api/memo/databases/{id}`<br>`POST /api/memo/properties/{id}/type`<br>`POST /api/memo/sources/{id}/query`<br>`GET /api/memo/pages/{id}/values/{propertyId}`<br>`POST /api/memo/formulas/check`<br>`GET /api/memo/sources/{id}/templates`<br>`GET /api/memo/sources/{id}/csv`<br>`GET /api/memo/my-tasks`<br>`GET /api/memo/schedules`<br>`GET /api/memo/notifications`<br>`GET /api/memo/changes`<br>`GET /api/memo/files`<br>`GET /api/memo/files/{id}`<br>`GET /api/memo/pages`<br>`POST /api/memo/pages/query`<br>`POST /api/memo/pages/export`<br>`GET /api/memo/quick-notes/lookup`<br>`GET /api/memo/search`<br>`GET /api/memo/settings`<br>`GET /api/memo/tags`<br>`GET /api/memo/pages/{id}`<br>`GET /api/memo/pages/{id}/backlinks`<br>`GET /api/memo/pages/{id}/blocks`<br>`GET /api/memo/pages/{id}/markdown`<br>`GET /api/memo/pages/{id}/history`<br>`GET /api/memo/pages/{id}/access`<br>`GET /api/memo/pages/{id}/threads`<br>`GET /api/memo/threads/{id}`<br>`GET /api/memo/pages/{id}/versions`<br>`GET /api/memo/pages/{id}/versions/{versionId}/markdown`<br>`GET /api/memo/pages/{id}/views`<br>`GET /api/memo/mcp`<br>`POST /api/memo/mcp`<br>`GET /api/memo/publications`<br>`GET /api/memo/publications/slug-check`<br>`POST /api/memo/passages`<br>`GET /api/memo/rag/settings` |
| `own:memo:write` | `POST /api/memo/mutations`<br>`POST /api/memo/automations/{id}/run`<br>`POST /api/memo/files/prepare`<br>`PATCH /api/memo/files/{id}`<br>`POST /api/memo/pages`<br>`POST /api/memo/pages/import`<br>`PATCH /api/memo/pages/{id}`<br>`POST /api/memo/pages/{id}/move`<br>`POST /api/memo/pages/{id}/restore`<br>`POST /api/memo/pages/{id}/archive`<br>`POST /api/memo/pages/{id}/unarchive`<br>`POST /api/memo/pages/{id}/versions`<br>`POST /api/memo/pages/{id}/versions/{versionId}/restore`<br>`POST /api/memo/pages/{id}/duplicate`<br>`POST /api/memo/public/{slug}/duplicate`<br>`POST /api/memo/pages/{id}/convert`<br>`PUT /api/memo/pages/{id}/state`<br>`POST /api/memo/quick-notes`<br>`PATCH /api/memo/settings`<br>`PATCH /api/memo/tags/{id}`<br>`POST /api/memo/pages/{id}/blocks`<br>`PATCH /api/memo/pages/{id}/blocks/{blockId}`<br>`POST /api/memo/pages/{id}/blocks/{blockId}/convert`<br>`DELETE /api/memo/pages/{id}/blocks/{blockId}`<br>`POST /api/memo/pages/{id}/blocks/move`<br>`PUT /api/memo/pages/{id}/markdown`<br>`PATCH /api/memo/pages/{id}/markdown`<br>`PATCH /api/memo/pages/{id}/values`<br>`PATCH /api/memo/pages/{id}/values/{propertyId}`<br>`POST /api/memo/sources/{id}/csv`<br>`POST /api/memo/schedules/{id}/complete`<br>`POST /api/memo/schedules/{id}/snooze`<br>`PUT /api/memo/pages/{id}/recurrence`<br>`DELETE /api/memo/pages/{id}/recurrence`<br>`POST /api/memo/notifications/read`<br>`POST /api/memo/notifications/archive`<br>`POST /api/memo/databases/{id}/sources`<br>`PATCH /api/memo/sources/{id}`<br>`POST /api/memo/sources/{id}/move`<br>`POST /api/memo/sources/{id}/restore`<br>`POST /api/memo/sources/{id}/properties`<br>`PATCH /api/memo/sources/{id}/values`<br>`PATCH /api/memo/properties/{id}`<br>`PUT /api/memo/properties/{id}/type`<br>`POST /api/memo/properties/{id}/restore`<br>`POST /api/memo/properties/{id}/duplicate`<br>`POST /api/memo/properties/{id}/options`<br>`PATCH /api/memo/options/{id}`<br>`POST /api/memo/views`<br>`PATCH /api/memo/views/{id}`<br>`POST /api/memo/views/{id}/duplicate`<br>`PUT /api/memo/views/{id}/preference`<br>`DELETE /api/memo/views/{id}/preference`<br>`POST /api/memo/pages/{id}/threads`<br>`PATCH /api/memo/threads/{id}`<br>`POST /api/memo/threads/{id}/comments`<br>`PATCH /api/memo/comments/{id}`<br>`PUT /api/memo/comments/{id}/reactions/{emoji}`<br>`DELETE /api/memo/comments/{id}/reactions/{emoji}` |
| `own:memo:delete` | `DELETE /api/memo/files/{id}`<br>`POST /api/memo/tags/delete`<br>`POST /api/memo/pages/{id}/trash`<br>`DELETE /api/memo/sources/{id}`<br>`DELETE /api/memo/properties/{id}`<br>`DELETE /api/memo/options/{id}`<br>`DELETE /api/memo/views/{id}`<br>`DELETE /api/memo/threads/{id}`<br>`DELETE /api/memo/comments/{id}` |
| `own:memo:share` | `PUT /api/memo/pages/{id}/publication`<br>`DELETE /api/memo/pages/{id}/publication`<br>`PUT /api/memo/pages/{id}/access/{userId}`<br>`DELETE /api/memo/pages/{id}/access/{userId}`<br>`PUT /api/memo/pages/{id}/inheritance`<br>`POST /api/memo/pages/{id}/invites`<br>`DELETE /api/memo/invites/{id}` |
| `own:mail:read` | `GET /api/mail/accounts`<br>`GET /api/mail/accounts/{id}`<br>`GET /api/mail/folders`<br>`GET /api/mail/messages`<br>`GET /api/mail/messages/search`<br>`GET /api/mail/messages/thread`<br>`GET /api/mail/messages/senders`<br>`GET /api/mail/messages/{id}`<br>`GET /api/mail/messages/{id}/attachments/{attachment_id}`<br>`GET /api/mail/sync/status`<br>`GET /api/mail/sync/logs`<br>`GET /api/mail/uploads` |
| `own:mail:write` | `POST /api/mail/messages/mark-read`<br>`POST /api/mail/messages/mark-all-read`<br>`POST /api/mail/messages/mark-unread`<br>`POST /api/mail/messages/star`<br>`POST /api/mail/messages/unstar`<br>`POST /api/mail/messages/move`<br>`POST /api/mail/drafts`<br>`PUT /api/mail/drafts/{id}`<br>`POST /api/mail/uploads`<br>`POST /api/mail/sync`<br>`POST /api/mail/sync/historical` |
| `own:mail:send` | `POST /api/mail/messages/send`<br>`POST /api/mail/messages/{id}/reply`<br>`POST /api/mail/messages/{id}/forward` |
| `own:mail:delete` | `POST /api/mail/messages/delete`<br>`DELETE /api/mail/drafts/{id}`<br>`DELETE /api/mail/uploads/{id}` |
| `own:ai:read` | `GET /api/ai/providers`<br>`GET /api/ai/{provider}/models`<br>`GET /api/ai/prompts`<br>`GET /api/ai/sessions`<br>`GET /api/ai/sessions/{id}/messages` |
| `own:ai:write` | `POST /api/ai/completions`<br>`POST /api/ai/completions/stream`<br>`POST /api/ai/sessions`<br>`PATCH /api/ai/sessions/{id}`<br>`POST /api/ai/sessions/{id}/messages`<br>`POST /api/ai/sessions/{id}/messages/stream`<br>`POST /api/ai/attachments`<br>`POST /api/ai/prompts`<br>`PATCH /api/ai/prompts/{id}` |
| `own:ai:delete` | `DELETE /api/ai/sessions/{id}`<br>`DELETE /api/ai/attachments/{id}`<br>`DELETE /api/ai/prompts/{id}` |
| `own:resume:read` | `GET /api/resume`<br>`GET /api/resume/{id}` |
| `own:resume:write` | `POST /api/resume`<br>`PATCH /api/resume/{id}` |
| `own:resume:delete` | `DELETE /api/resume/{id}` |
| `own:spotify:read` | `GET /api/spotify/accounts`<br>`GET /api/spotify/accounts/{id}`<br>`GET /api/spotify/now-playing`<br>`GET /api/spotify/playlists` |
| `own:trender:read` | `GET /api/trender/marks`<br>`GET /api/trender/bookmarks` |
| `own:trender:write` | `PUT /api/trender/articles/{id}/bookmark`<br>`DELETE /api/trender/articles/{id}/bookmark`<br>`PUT /api/trender/articles/{id}/view`<br>`PUT /api/trender/reports/{id}/bookmark`<br>`DELETE /api/trender/reports/{id}/bookmark` |
| `own:comment:write` | `POST /api/blog/comments`<br>`PATCH /api/blog/comments/{id}` |
| `own:comment:delete` | `DELETE /api/blog/comments/{id}` |

### 관리 기능

| 권한 | 역할 | 주소 |
| --- | --- | --- |
| `all:dashboard:read` | admin, editor, operator | `GET /api/admin/dashboard` |
| `all:post:read` | admin, editor | `GET /api/blog/admin/posts`<br>`GET /api/blog/admin/posts/counts`<br>`GET /api/blog/admin/posts/{id}` |
| `all:post:write` | admin, editor | `POST /api/blog/posts`<br>`PUT /api/blog/posts/{id}`<br>`PUT /api/blog/posts/{id}/draft`<br>`DELETE /api/blog/posts/{id}/draft`<br>`POST /api/blog/posts/{id}/publish`<br>`POST /api/blog/posts/{id}/unpublish`<br>`PATCH /api/blog/admin/posts/{id}` |
| `all:post:delete` | admin, editor | `DELETE /api/blog/admin/posts/{id}` |
| `all:taxonomy:read` | admin, editor | `GET /api/blog/admin/categories` |
| `all:taxonomy:write` | admin, editor | `POST /api/blog/categories`<br>`POST /api/blog/tags`<br>`PATCH /api/blog/admin/categories/{id}`<br>`PATCH /api/blog/admin/tags/{id}` |
| `all:taxonomy:delete` | admin, editor | `DELETE /api/blog/admin/categories/{id}`<br>`DELETE /api/blog/admin/tags/{id}` |
| `all:image:read` | admin, editor | `GET /api/blog/images`<br>`GET /api/blog/images/{id}`<br>`GET /api/blog/admin/images` |
| `all:image:write` | admin, editor | `POST /api/blog/images/prepare` |
| `all:image:delete` | admin, editor | `DELETE /api/blog/images/{id}`<br>`DELETE /api/blog/admin/images/{id}` |
| `all:comment:read` | admin, editor | `GET /api/blog/admin/comments` |
| `all:comment:write` | admin, editor | `PATCH /api/blog/admin/comments/{id}` |
| `all:comment:delete` | admin, editor | `DELETE /api/blog/admin/comments/{id}` |
| `all:site:read` | admin, editor | `GET /api/blog/admin/site-links`<br>`GET /api/blog/admin/site-settings` |
| `all:site:write` | admin, editor | `PUT /api/blog/admin/site-links`<br>`PUT /api/blog/admin/site-settings` |
| `all:site:delete` | admin, editor | `PUT /api/blog/admin/site-links`<br>`PUT /api/blog/admin/site-settings` |
| `all:message:read` | admin, editor | `GET /api/blog/admin/messages`<br>`GET /api/blog/admin/messages/{id}`<br>`GET /api/blog/admin/follows` |
| `all:message:write` | admin, editor | `POST /api/blog/messages`<br>`POST /api/blog/admin/messages/{id}/restore` |
| `all:message:delete` | admin, editor | `DELETE /api/blog/messages/{id}`<br>`DELETE /api/blog/admin/messages/{id}` |
| `all:memo:write` | admin | `GET /api/memo/rag/model`<br>`PUT /api/memo/rag/model` |
| `all:memo:index` | admin | `POST /api/memo/rag/work`<br>`PUT /api/memo/rag/results` |
| `all:resume:write` | admin | `PATCH /api/resume/web` |
| `all:trender:read` | admin, operator | `GET /api/trender/sources/status` |
| `all:trender:write` | admin | `POST /api/trender/ingest`<br>`POST /api/trender/ingest/check` |
| `all:log:read` | admin, operator | `GET /api/logs`<br>`GET /api/logs/stats`<br>`GET /api/logs/{id}`<br>`GET /api/admin/requests`<br>`GET /api/jobs` |
| `all:log:write` | admin, operator | `POST /api/logs/resolve`<br>`PATCH /api/logs/{id}/resolve`<br>`DELETE /api/logs/{id}/resolve` |
| `all:log:delete` | admin, operator | `POST /api/logs/purge` |
| `all:metrics:read` | admin, operator | `GET /api/metrics/devices`<br>`GET /api/metrics/logs`<br>`GET /api/metrics/series` |
| `all:weather:read` | admin, operator | `GET /api/weather/admin/cache`<br>`GET /api/weather/admin/logs` |
| `all:weather:delete` | admin, operator | `DELETE /api/weather/admin/cache` |
| `all:rbms:write` | admin | `GET /api/rbms/admin/chart-blocklist`<br>`PUT /api/rbms/admin/chart-blocklist`<br>`GET /api/rbms/admin/traces/usage`<br>`POST /api/rbms/admin/traces/recompute`<br>`PUT /api/rbms/admin/chart-patterns/{md5}`<br>`GET /api/rbms/admin/chart-patterns/coverage`<br>`POST /api/rbms/admin/chart-patterns/recompute` |

### 권한 없이

아래는 원래 공개된 주소다. 토큰을 보내도 되고, 이때도 토큰과 한도를 확인한다.

- `GET /api/health`
- `GET /api/health/ready`
- `GET /api/badge/fonts`
- `GET /api/badge/image`
- `GET /api/image`
- `GET /api/blog/posts`
- `GET /api/blog/posts/facets`
- `GET /api/blog/posts/feed`
- `GET /api/blog/posts/{id}`
- `GET /api/blog/posts/{id}/related`
- `GET /api/blog/posts/{id}/thumbnail`
- `POST /api/blog/posts/{id}/view`
- `GET /api/blog/categories`
- `GET /api/blog/tags`
- `GET /api/blog/comments`
- `GET /api/blog/messages`
- `GET /api/blog/messages/user/{id}`
- `GET /api/blog/messages/user/{id}/profile`
- `GET /api/blog/site-links`
- `GET /api/blog/site-settings`
- `GET /api/blog/tools`
- `GET /api/resume/public/web`
- `GET /api/trender/articles`
- `GET /api/trender/articles/{id}`
- `GET /api/trender/reports`
- `GET /api/trender/reports/{id}`
- `GET /api/trender/sources`
- `GET /api/trender/summary`

### 열지 않은 것

- 로그인과 세션, 사용자와 역할, 요청 한도, API 토큰의 발급과 폐기. 토큰으로 더 큰 권한을 얻는 길이 된다.
- 다른 열쇠를 만들거나 보여 주는 주소: 기기 키, 날씨와 Spotify 키, 위젯 토큰, metrics 토큰, 캘린더 구독 주소, AI 연결의 변경, 메일 계정의 변경.
- 다른 사용자의 메일, 일정, 파일, AI 대화, 이력서를 보는 관리 주소.
- 앱(trip, iidx, lazy, luck)과 게임의 사용자 주소. 앱마다 로그인과 토큰이 따로 있다.
- `/api/me/overview`. 여러 기능의 자료가 섞여 있어 권한 하나로 나눌 수 없다.

## 3. 요청 한도

| 항목 | 값 |
| --- | --- |
| 기본값 | 사용자마다 1분에 60회. 공개 주소의 한도와 같다(`DEFAULT_PER_MINUTE`) |
| 세는 단위 | 사용자. 토큰을 여러 개 만들어도 함께 센다. 권한이 없어 거절된 요청도 센다 |
| 바꾸는 사람 | admin 만. 기본값과 사용자마다의 값을 1~10,000 으로 정하고 다음 요청부터 적용된다 |
| admin | 한도가 없다. admin 이 아니게 되면 그때부터 한도가 생긴다 |
| 넘으면 | 429 `RATE_LIMIT_EXCEEDED` 와 `Retry-After` |
| 응답 | `x-ratelimit-limit`, `x-ratelimit-remaining`, `x-ratelimit-reset`. 한도가 없으면 붙지 않는다 |

- 메일 보내기처럼 기능마다 따로 있던 한도는 그대로 적용된다. admin 도 같다.
- 정한 값은 DB 에 있다. 요청의 수는 다른 한도와 같이 서버의 메모리에서 센다. 서버를 다시 시작하면 0 부터 세고, 서버가 여러 대면 저마다 센다. 지금은 한 대이고 배포하는 동안만 잠깐 두 대다. 여러 대로 늘리면 실제 한도는 그 배수가 되므로 그때 세는 곳을 DB 나 Redis 로 옮긴다.
- 화면에서 쿠키로 부르는 요청은 세지 않는다.

| 주소 | 하는 일 |
| --- | --- |
| `GET /api/admin/api-limits` | 기본값, 고를 수 있는 가장 큰 값, 따로 정한 사용자의 목록 |
| `PUT /api/admin/api-limits/default` | 기본값을 바꾼다. 본문은 `{ "perMinute": 120 }` |
| `PUT /api/admin/api-limits/users/{id}` | 한 사용자의 값을 정한다. 본문은 같다 |
| `DELETE /api/admin/api-limits/users/{id}` | 기본값으로 되돌린다 |

## 4. 저장

- 토큰은 발급할 때 한 번만 보인다. DB 에는 해시와, 목록에서 알아보기 위한 마지막 네 글자만 있다. 로그와 요청 기록에는 남지 않는다.
- 새 토큰은 `hub_` 로 시작한다. 이 글자로 시작하는 토큰만 이 문서의 규칙을 따른다. 게임과 trip 의 토큰, 업로드 토큰은 영향을 받지 않는다.
- 해시는 `hub_` 뒤의 글자로 만든다. 권한을 모르는 옛 이미지로 되돌리면 새 토큰은 모르는 토큰이 된다. 전체를 해시로 저장하면 옛 이미지가 권한을 좁힌 관리자 토큰을 제한 없는 것으로 받는다.
- 이 기능 전에 만든 토큰은 `permissions` 가 NULL 이고 전처럼 게임의 관리 주소만 연다(`all:rbms:write`). 발급할 때 `permissions` 를 보내지 않아도 같다.

## 5. 답

| 상태 | 코드 | 뜻 |
| --- | --- | --- |
| 401 | `API_TOKEN_INVALID` | 없거나, 폐기했거나, 만료됐거나, 주인이 차단된 토큰 |
| 403 | `API_TOKEN_PERMISSION_MISSING` | 토큰에 권한이 없다. 문구에 필요한 권한의 이름이 있다 |
| 403 | `FORBIDDEN` | 토큰에는 있지만 주인의 역할에 이제 없다 |
| 403 | `API_TOKEN_NOT_ACCEPTED` | 토큰으로 부를 수 없는 주소 |
| 429 | `RATE_LIMIT_EXCEEDED` | 1분의 한도를 넘었다 |

게임의 관리 주소(`all:rbms:write`)는 게임의 오류 모양으로 답한다.
