# 엔드포인트별 접근 권한

`tools/compare` 에서 `bun run src/permissions.ts --write-docs` 로 만든 표다. 직접 고치지 않는다. 역할 정의는 `src/access.rs` 에 있다.

| 엔드포인트 | 누가 쓸 수 있나 |
| --- | --- |
| `DELETE /api/admin/api-tokens/:id` | admin |
| `DELETE /api/admin/sessions/:id` | admin |
| `DELETE /api/ai/admin/providers/:id` | admin |
| `DELETE /api/ai/attachments/:attachmentId` | 로그인 |
| `DELETE /api/ai/prompts/:promptId` | 로그인 |
| `DELETE /api/ai/providers/:providerId` | 로그인 |
| `DELETE /api/ai/sessions/:sessionId` | 로그인 |
| `DELETE /api/auth/token` | 로그인 |
| `DELETE /api/auth/token/:id` | 로그인 |
| `DELETE /api/blog/admin/categories/:id` | admin, editor |
| `DELETE /api/blog/admin/comments/:id` | admin, editor |
| `DELETE /api/blog/admin/images/:id` | admin, editor |
| `DELETE /api/blog/admin/messages/:id` | admin, editor |
| `DELETE /api/blog/admin/posts/:id` | admin, editor |
| `DELETE /api/blog/admin/tags/:id` | admin, editor |
| `DELETE /api/blog/admin/users/:id` | admin |
| `DELETE /api/blog/comments/:id` | 로그인 |
| `DELETE /api/blog/images/:id` | admin, editor |
| `DELETE /api/blog/messages/:id` | admin, editor |
| `DELETE /api/blog/posts/:id/draft` | admin, editor |
| `DELETE /api/calendar/events/:uid` | 로그인 |
| `DELETE /api/calendar/groups/:id` | 로그인 |
| `DELETE /api/drive/admin/assets/:assetId` | admin |
| `DELETE /api/drive/assets/:assetId` | 로그인 |
| `DELETE /api/drive/folders/:folderId` | 로그인 |
| `DELETE /api/iidx/account/link` | 로그인 |
| `DELETE /api/iidx/blocks/:handle` | 로그인 |
| `DELETE /api/iidx/board/comments/:id` | 로그인 |
| `DELETE /api/iidx/board/posts/:id` | 로그인 |
| `DELETE /api/iidx/profiles/:handle/follow` | 로그인 |
| `DELETE /api/logs/:id/resolve` | admin, operator |
| `DELETE /api/logs/device-keys/:id` | admin, operator |
| `DELETE /api/mail/accounts/:accountId` | 로그인 |
| `DELETE /api/mail/admin/uploads/:id` | admin |
| `DELETE /api/mail/drafts/:id` | 로그인 |
| `DELETE /api/mail/uploads/:uploadId` | 로그인 |
| `DELETE /api/metrics/tokens/:id` | admin, operator |
| `DELETE /api/rbms/auth/token/current` | 로그인 |
| `DELETE /api/rbms/fe/account/link` | 로그인 |
| `DELETE /api/rbms/fe/me/ai/credentials/:provider` | 로그인 |
| `DELETE /api/rbms/fe/me/ai/goals/:goalId` | 로그인 |
| `DELETE /api/rbms/fe/me/ai/training-charts/:id` | 로그인 |
| `DELETE /api/rbms/fe/me/folders/:folderId` | 로그인 |
| `DELETE /api/rbms/fe/tokens/:tokenId` | 로그인 |
| `DELETE /api/resume/:id` | 로그인 |
| `DELETE /api/resume/admin/:id` | admin |
| `DELETE /api/spotify/accounts/:accountId` | 로그인 |
| `DELETE /api/spotify/admin/keys/:id` | admin |
| `DELETE /api/spotify/keys/:id` | 로그인 |
| `DELETE /api/spotify/widget-tokens/:id` | 로그인 |
| `DELETE /api/trip/admin/users/:userId/ban` | admin |
| `DELETE /api/trip/ai/keys/:provider` | 로그인 |
| `DELETE /api/trip/comments/:id` | 로그인 |
| `DELETE /api/trip/developer-tokens/:id` | 로그인 |
| `DELETE /api/trip/me/blocks/:userId` | 로그인 |
| `DELETE /api/trip/posts/:id` | 로그인 |
| `DELETE /api/trip/trips/:id` | 로그인 |
| `DELETE /api/trip/trips/:id/days/:dayId` | 로그인 |
| `DELETE /api/trip/trips/:id/days/:dayId/checks` | 로그인 |
| `DELETE /api/trip/trips/:id/invites/:inviteId` | 로그인 |
| `DELETE /api/trip/trips/:id/members/:userId` | 로그인 |
| `DELETE /api/trip/v1/trips/:id` | 키·토큰 |
| `DELETE /api/weather/admin/cache` | admin, operator |
| `DELETE /api/weather/admin/keys/:id` | admin, operator |
| `DELETE /api/weather/keys/:id` | 로그인 |
| `DELETE /caldav/:token/:uid` | 공개 |
| `DELETE /caldav/:token/default/:uid` | 공개 |
| `GET /` | 공개 |
| `GET /.well-known/caldav` | 키·토큰 |
| `GET /.well-known/caldav/` | 키·토큰 |
| `GET /admin` | admin, editor, operator |
| `GET /admin/ai/prompts` | admin |
| `GET /admin/ai/providers` | admin |
| `GET /admin/ai/sessions` | admin |
| `GET /admin/api/logs` | admin, operator |
| `GET /admin/api/tokens` | admin |
| `GET /admin/blog/categories` | admin, editor |
| `GET /admin/blog/comments` | admin, editor |
| `GET /admin/blog/images` | admin, editor |
| `GET /admin/blog/posts` | admin, editor |
| `GET /admin/blog/tags` | admin, editor |
| `GET /admin/blog/tools` | admin, editor |
| `GET /admin/blog/tools/:id/edit` | admin, editor |
| `GET /admin/calendar/deleted` | admin |
| `GET /admin/calendar/events` | admin |
| `GET /admin/calendar/groups` | admin |
| `GET /admin/calendar/subscriptions` | admin |
| `GET /admin/drive/assets` | admin |
| `GET /admin/drive/folders` | admin |
| `GET /admin/drive/lifecycle-logs` | admin |
| `GET /admin/login` | 공개 |
| `GET /admin/login/logout` | 공개 |
| `GET /admin/login/social/:provider` | 공개 |
| `GET /admin/logs` | admin, operator |
| `GET /admin/mail/accounts` | admin |
| `GET /admin/mail/messages` | admin |
| `GET /admin/mail/sync-logs` | admin |
| `GET /admin/mail/sync-sessions` | admin |
| `GET /admin/mail/uploads` | admin |
| `GET /admin/messages` | admin, editor |
| `GET /admin/messages/:id` | admin, editor |
| `GET /admin/messages/follows` | admin, editor |
| `GET /admin/metrics/tokens` | admin, operator |
| `GET /admin/resumes` | admin |
| `GET /admin/resumes/:id` | admin |
| `GET /admin/sessions` | admin |
| `GET /admin/spotify/accounts` | admin |
| `GET /admin/spotify/keys` | admin |
| `GET /admin/spotify/widget-tokens` | admin |
| `GET /admin/styles.css` | 공개 |
| `GET /admin/theme` | 공개 |
| `GET /admin/users` | admin |
| `GET /admin/users/:id` | admin |
| `GET /admin/weather/cache` | admin, operator |
| `GET /admin/weather/keys` | admin, operator |
| `GET /admin/weather/logs` | admin, operator |
| `GET /api/admin/api-tokens` | admin |
| `GET /api/admin/dashboard` | admin, editor, operator |
| `GET /api/admin/requests` | admin, operator |
| `GET /api/admin/sessions` | admin |
| `GET /api/admin/users` | admin |
| `GET /api/admin/users/:id` | admin |
| `GET /api/ai/:provider/models` | 로그인 |
| `GET /api/ai/admin/prompts` | admin |
| `GET /api/ai/admin/providers` | admin |
| `GET /api/ai/admin/sessions` | admin |
| `GET /api/ai/prompts` | 로그인 |
| `GET /api/ai/providers` | 로그인 |
| `GET /api/ai/sessions` | 로그인 |
| `GET /api/ai/sessions/:sessionId/messages` | 로그인 |
| `GET /api/auth/account-info` | 공개 |
| `GET /api/auth/admin/get-user` | admin |
| `GET /api/auth/admin/list-users` | admin |
| `GET /api/auth/error` | 공개 |
| `GET /api/auth/get-session` | 공개 |
| `GET /api/auth/list-accounts` | 로그인 |
| `GET /api/auth/list-sessions` | 로그인 |
| `GET /api/auth/ok` | 공개 |
| `GET /api/auth/sso/:site` | 공개 |
| `GET /api/auth/token` | 로그인 |
| `GET /api/badge/fonts` | 공개 |
| `GET /api/badge/image` | 공개 |
| `GET /api/blog/admin/categories` | admin, editor |
| `GET /api/blog/admin/comments` | admin, editor |
| `GET /api/blog/admin/follows` | admin, editor |
| `GET /api/blog/admin/images` | admin, editor |
| `GET /api/blog/admin/messages` | admin, editor |
| `GET /api/blog/admin/messages/:id` | admin, editor |
| `GET /api/blog/admin/posts` | admin, editor |
| `GET /api/blog/admin/posts/:id` | admin, editor |
| `GET /api/blog/admin/posts/counts` | admin, editor |
| `GET /api/blog/admin/site-links` | admin, editor |
| `GET /api/blog/admin/site-settings` | admin, editor |
| `GET /api/blog/admin/users` | admin |
| `GET /api/blog/categories` | 공개 |
| `GET /api/blog/comments` | 공개 |
| `GET /api/blog/images` | admin, editor |
| `GET /api/blog/images/:id` | admin, editor |
| `GET /api/blog/lifecycle/purge-messages` | 키·토큰 |
| `GET /api/blog/messages` | 공개 |
| `GET /api/blog/messages/user/:userId` | 공개 |
| `GET /api/blog/messages/user/:userId/profile` | 공개 |
| `GET /api/blog/posts` | 공개 |
| `GET /api/blog/posts/:id` | 공개 |
| `GET /api/blog/posts/:id/related` | 공개 |
| `GET /api/blog/posts/:id/thumbnail` | 공개 |
| `GET /api/blog/posts/facets` | 공개 |
| `GET /api/blog/posts/feed` | 공개 |
| `GET /api/blog/site-links` | 공개 |
| `GET /api/blog/site-settings` | 공개 |
| `GET /api/blog/tags` | 공개 |
| `GET /api/blog/tools` | 공개 |
| `GET /api/calendar/:icsToken` | 공개 |
| `GET /api/calendar/admin/deleted-events` | admin |
| `GET /api/calendar/admin/events` | admin |
| `GET /api/calendar/admin/groups` | admin |
| `GET /api/calendar/admin/subscriptions` | admin |
| `GET /api/calendar/events` | 로그인 |
| `GET /api/calendar/events/detail/:uid` | 로그인 |
| `GET /api/calendar/events/range` | 로그인 |
| `GET /api/calendar/events/search` | 로그인 |
| `GET /api/calendar/groups` | 로그인 |
| `GET /api/calendar/subscription` | 로그인 |
| `GET /api/drive/admin/assets` | admin |
| `GET /api/drive/admin/folders` | admin |
| `GET /api/drive/admin/lifecycle-logs` | admin |
| `GET /api/drive/assets` | 로그인 |
| `GET /api/drive/assets/:assetId` | 로그인 |
| `GET /api/drive/assets/:assetId/download` | 로그인 |
| `GET /api/drive/assets/:assetId/download-url` | 로그인 |
| `GET /api/drive/folders` | 로그인 |
| `GET /api/drive/folders/:folderId` | 로그인 |
| `GET /api/drive/lifecycle/auto-promote` | 키·토큰 |
| `GET /api/drive/lifecycle/clean-uploads` | 키·토큰 |
| `GET /api/drive/lifecycle/evict-local` | 키·토큰 |
| `GET /api/drive/lifecycle/evict-r2` | 키·토큰 |
| `GET /api/drive/quota` | 로그인 |
| `GET /api/drive/usage` | 로그인 |
| `GET /api/health` | 공개 |
| `GET /api/health/ready` | 공개 |
| `GET /api/iidx/account` | 로그인 |
| `GET /api/iidx/auth/callback` | 공개 |
| `GET /api/iidx/auth/get-session` | 공개 |
| `GET /api/iidx/auth/start` | 공개 |
| `GET /api/iidx/blocks` | 로그인 |
| `GET /api/iidx/board/mine` | 로그인 |
| `GET /api/iidx/board/posts` | 공개 |
| `GET /api/iidx/board/posts/:id` | 공개 |
| `GET /api/iidx/board/posts/:id/comments` | 공개 |
| `GET /api/iidx/catalog` | 공개 |
| `GET /api/iidx/catalog/state` | 공개 |
| `GET /api/iidx/extension/session` | 공개 |
| `GET /api/iidx/files/*` | 공개 |
| `GET /api/iidx/import/status` | 로그인 |
| `GET /api/iidx/preferences/display` | 로그인 |
| `GET /api/iidx/profiles/:handle` | 공개 |
| `GET /api/iidx/profiles/:handle/records` | 공개 |
| `GET /api/iidx/profiles/me` | 로그인 |
| `GET /api/iidx/records` | 로그인 |
| `GET /api/iidx/sitemap` | 공개 |
| `GET /api/iidx/users` | 공개 |
| `GET /api/jobs` | admin, operator |
| `GET /api/lazy/auth/github` | 공개 |
| `GET /api/lazy/auth/github/callback` | 공개 |
| `GET /api/lazy/catalog` | 공개 |
| `GET /api/lazy/health` | 공개 |
| `GET /api/lazy/profile` | 로그인 |
| `GET /api/logs` | admin, operator |
| `GET /api/logs/:id` | admin, operator |
| `GET /api/logs/device-keys` | admin, operator |
| `GET /api/logs/purge` | 키·토큰 |
| `GET /api/logs/stats` | admin, operator |
| `GET /api/luck/episodes` | 공개 |
| `GET /api/luck/results/:episode` | 공개 |
| `GET /api/luck/results/latest` | 공개 |
| `GET /api/mail/accounts` | 로그인 |
| `GET /api/mail/accounts/:accountId` | 로그인 |
| `GET /api/mail/accounts/connect/google` | 로그인 |
| `GET /api/mail/accounts/connect/google/callback` | 로그인 |
| `GET /api/mail/admin/accounts` | admin |
| `GET /api/mail/admin/accounts/:id` | admin |
| `GET /api/mail/admin/sync-logs` | admin |
| `GET /api/mail/admin/sync-sessions` | admin |
| `GET /api/mail/admin/uploads` | admin |
| `GET /api/mail/admin/uploads/summary` | admin |
| `GET /api/mail/folders` | 로그인 |
| `GET /api/mail/messages` | 로그인 |
| `GET /api/mail/messages/:messageId` | 로그인 |
| `GET /api/mail/messages/:messageId/attachments/:attachmentId` | 로그인 |
| `GET /api/mail/messages/search` | 로그인 |
| `GET /api/mail/messages/senders` | 로그인 |
| `GET /api/mail/messages/thread` | 로그인 |
| `GET /api/mail/providers` | 로그인 |
| `GET /api/mail/sync/logs` | 로그인 |
| `GET /api/mail/sync/status` | 로그인 |
| `GET /api/mail/uploads` | 로그인 |
| `GET /api/me/overview` | 로그인 |
| `GET /api/metrics/archive` | 키·토큰 |
| `GET /api/metrics/devices` | admin, operator |
| `GET /api/metrics/logs` | admin, operator |
| `GET /api/metrics/series` | admin, operator |
| `GET /api/metrics/tokens` | admin, operator |
| `GET /api/rbms/admin/ai/limits` | admin |
| `GET /api/rbms/admin/builds` | admin |
| `GET /api/rbms/admin/chart-blocklist` | admin |
| `GET /api/rbms/admin/chart-patterns/coverage` | admin |
| `GET /api/rbms/admin/traces/usage` | admin |
| `GET /api/rbms/auth/callback` | 공개 |
| `GET /api/rbms/auth/get-session` | 공개 |
| `GET /api/rbms/auth/me` | 로그인 |
| `GET /api/rbms/auth/start` | 공개 |
| `GET /api/rbms/charts/:hash/best` | 공개 |
| `GET /api/rbms/charts/:hash/ranking` | 공개 |
| `GET /api/rbms/charts/:hash/replays` | 공개 |
| `GET /api/rbms/courses/:courseHash` | 공개 |
| `GET /api/rbms/courses/:courseHash/ranking` | 공개 |
| `GET /api/rbms/fe/account` | 로그인 |
| `GET /api/rbms/fe/activity/recent` | 공개 |
| `GET /api/rbms/fe/charts/:hash/leaderboard` | 공개 |
| `GET /api/rbms/fe/charts/search` | 공개 |
| `GET /api/rbms/fe/courses` | 공개 |
| `GET /api/rbms/fe/courses/:courseHash/catalog` | 공개 |
| `GET /api/rbms/fe/leaderboards/players` | 공개 |
| `GET /api/rbms/fe/me/ai/credentials` | 로그인 |
| `GET /api/rbms/fe/me/ai/credentials/:provider/models` | 로그인 |
| `GET /api/rbms/fe/me/ai/gauge-advice` | 로그인 |
| `GET /api/rbms/fe/me/ai/goals` | 로그인 |
| `GET /api/rbms/fe/me/ai/goals/:goalId/plan` | 로그인 |
| `GET /api/rbms/fe/me/ai/judge-habit` | 로그인 |
| `GET /api/rbms/fe/me/ai/plays/:scoreId/coach` | 로그인 |
| `GET /api/rbms/fe/me/ai/plays/:scoreId/compare` | 로그인 |
| `GET /api/rbms/fe/me/ai/practice-folder` | 로그인 |
| `GET /api/rbms/fe/me/ai/profile` | 로그인 |
| `GET /api/rbms/fe/me/ai/recommend` | 로그인 |
| `GET /api/rbms/fe/me/ai/report` | 로그인 |
| `GET /api/rbms/fe/me/ai/settings` | 로그인 |
| `GET /api/rbms/fe/me/ai/training-charts` | 로그인 |
| `GET /api/rbms/fe/me/ai/training-charts/:id` | 로그인 |
| `GET /api/rbms/fe/me/ai/training-charts/:id/removal` | 로그인 |
| `GET /api/rbms/fe/me/ai/usage` | 로그인 |
| `GET /api/rbms/fe/me/ai/weekly` | 로그인 |
| `GET /api/rbms/fe/me/dans` | 로그인 |
| `GET /api/rbms/fe/me/dashboard/calendar` | 로그인 |
| `GET /api/rbms/fe/me/dashboard/courses` | 로그인 |
| `GET /api/rbms/fe/me/dashboard/overview` | 로그인 |
| `GET /api/rbms/fe/me/dashboard/replays` | 로그인 |
| `GET /api/rbms/fe/me/dashboard/rivals` | 로그인 |
| `GET /api/rbms/fe/me/dashboard/tables/:tableId/progress` | 로그인 |
| `GET /api/rbms/fe/me/folders` | 로그인 |
| `GET /api/rbms/fe/me/folders/:folderId` | 로그인 |
| `GET /api/rbms/fe/me/folders/containing/:hash` | 로그인 |
| `GET /api/rbms/fe/me/settings` | 로그인 |
| `GET /api/rbms/fe/me/traces/sharing` | 로그인 |
| `GET /api/rbms/fe/players/:playerId/play-days` | 공개 |
| `GET /api/rbms/fe/players/:playerId/rating` | 공개 |
| `GET /api/rbms/fe/players/:playerId/recent` | 공개 |
| `GET /api/rbms/fe/players/:playerId/stats` | 공개 |
| `GET /api/rbms/fe/stats/summary` | 공개 |
| `GET /api/rbms/fe/tables` | 공개 |
| `GET /api/rbms/fe/tables/:tableId` | 공개 |
| `GET /api/rbms/fe/tables/:tableId/records` | 로그인 |
| `GET /api/rbms/fe/tokens` | 로그인 |
| `GET /api/rbms/health` | 공개 |
| `GET /api/rbms/players/:playerId` | 공개 |
| `GET /api/rbms/players/:playerId/folders` | 본인 |
| `GET /api/rbms/players/:playerId/folders/:folderId` | 본인 |
| `GET /api/rbms/players/:playerId/rival-overtakes` | 본인 |
| `GET /api/rbms/players/:playerId/rivals` | 공개 |
| `GET /api/rbms/players/:playerId/scores` | 공개 |
| `GET /api/rbms/players/:playerId/settings/:name` | 본인 |
| `GET /api/rbms/replays/:id` | 공개 |
| `GET /api/rbms/tables` | 공개 |
| `GET /api/rbms/tables/:tableId` | 공개 |
| `GET /api/rbms/tables/:tableId/data.json` | 공개 |
| `GET /api/rbms/tables/:tableId/header.json` | 공개 |
| `GET /api/rbms/training/:id/chart.zip` | 공개 |
| `GET /api/rbms/version` | 공개 |
| `GET /api/resume` | 로그인 |
| `GET /api/resume/:id` | 로그인 |
| `GET /api/resume/admin` | admin |
| `GET /api/resume/admin/:id` | admin |
| `GET /api/resume/public/web` | 공개 |
| `GET /api/spotify/accounts` | 로그인 |
| `GET /api/spotify/accounts/:accountId` | 로그인 |
| `GET /api/spotify/accounts/connect` | 로그인 |
| `GET /api/spotify/accounts/connect/callback` | 로그인 |
| `GET /api/spotify/admin/accounts` | admin |
| `GET /api/spotify/admin/keys` | admin |
| `GET /api/spotify/admin/widget-tokens` | admin |
| `GET /api/spotify/keys` | 로그인 |
| `GET /api/spotify/now-playing` | 로그인 |
| `GET /api/spotify/playing/:token` | 공개 |
| `GET /api/spotify/playing/:token/data` | 공개 |
| `GET /api/spotify/playing/:token/widget` | 공개 |
| `GET /api/spotify/playlists` | 로그인 |
| `GET /api/spotify/widget-tokens` | 로그인 |
| `GET /api/trip/admin/reports` | admin |
| `GET /api/trip/ai/conversations/:id` | 로그인 |
| `GET /api/trip/ai/keys` | 로그인 |
| `GET /api/trip/ai/models` | 로그인 |
| `GET /api/trip/auth/get-session` | 공개 |
| `GET /api/trip/auth/start` | 공개 |
| `GET /api/trip/boards` | 공개 |
| `GET /api/trip/boards/:key` | 공개 |
| `GET /api/trip/capabilities` | 공개 |
| `GET /api/trip/developer-tokens` | 로그인 |
| `GET /api/trip/explore` | 공개 |
| `GET /api/trip/home` | 공개 |
| `GET /api/trip/me/blocks` | 로그인 |
| `GET /api/trip/me/invites/waiting` | 로그인 |
| `GET /api/trip/me/profile` | 로그인 |
| `GET /api/trip/posts` | 공개 |
| `GET /api/trip/posts/:id` | 공개 |
| `GET /api/trip/posts/:id/comments` | 공개 |
| `GET /api/trip/posts/:id/like` | 공개 |
| `GET /api/trip/profiles/:username` | 공개 |
| `GET /api/trip/profiles/:username/liked-trips` | 공개 |
| `GET /api/trip/profiles/:username/posts` | 공개 |
| `GET /api/trip/profiles/:username/trips` | 공개 |
| `GET /api/trip/shared/:slug` | 공개 |
| `GET /api/trip/sitemap` | 공개 |
| `GET /api/trip/trips` | 로그인 |
| `GET /api/trip/trips/:id` | 로그인 |
| `GET /api/trip/trips/:id/like` | 공개 |
| `GET /api/trip/trips/:id/members` | 로그인 |
| `GET /api/trip/trips/:id/template` | 로그인 |
| `GET /api/trip/trips/:id/user-state` | 로그인 |
| `GET /api/trip/trips/favorites` | 로그인 |
| `GET /api/trip/v1/openapi.json` | 공개 |
| `GET /api/trip/v1/token` | 키·토큰 |
| `GET /api/trip/v1/trips` | 키·토큰 |
| `GET /api/trip/v1/trips/:id` | 키·토큰 |
| `GET /api/weather/admin/cache` | admin, operator |
| `GET /api/weather/admin/keys` | admin, operator |
| `GET /api/weather/admin/logs` | admin, operator |
| `GET /api/weather/current` | 키·토큰 |
| `GET /api/weather/keys` | 로그인 |
| `GET /api/weather/locations` | 키·토큰 |
| `GET /api/weather/locations/:keyword` | 키·토큰 |
| `GET /api/weather/locations/convert` | 키·토큰 |
| `GET /api/weather/short-term` | 키·토큰 |
| `GET /api/weather/ultra-short` | 키·토큰 |
| `GET /api/weather/version` | 키·토큰 |
| `GET /caldav/:token` | 공개 |
| `GET /caldav/:token/` | 공개 |
| `GET /caldav/:token/:uid` | 공개 |
| `GET /caldav/:token/default` | 공개 |
| `GET /caldav/:token/default/` | 공개 |
| `GET /caldav/:token/default/:uid` | 공개 |
| `GET /favicon.ico` | 공개 |
| `GET /manage` | 로그인 |
| `GET /manage/ai/providers` | 로그인 |
| `GET /manage/calendar/events` | 로그인 |
| `GET /manage/calendar/events/:uid` | 로그인 |
| `GET /manage/calendar/groups` | 로그인 |
| `GET /manage/calendar/subscription` | 로그인 |
| `GET /manage/drive/assets` | 로그인 |
| `GET /manage/drive/assets/:id` | 로그인 |
| `GET /manage/drive/folders` | 로그인 |
| `GET /manage/login` | 공개 |
| `GET /manage/login/logout` | 공개 |
| `GET /manage/login/social/:provider` | 공개 |
| `GET /manage/mail/accounts` | 로그인 |
| `GET /manage/mail/messages` | 로그인 |
| `GET /manage/mail/messages/:id` | 로그인 |
| `GET /manage/mail/sync` | 로그인 |
| `GET /manage/resume` | 로그인 |
| `GET /manage/resume/:id` | 로그인 |
| `GET /manage/spotify/accounts` | 로그인 |
| `GET /manage/spotify/keys` | 로그인 |
| `GET /manage/spotify/widget-tokens` | 로그인 |
| `GET /manage/styles.css` | 공개 |
| `GET /manage/theme` | 공개 |
| `GET /manage/tokens` | 로그인 |
| `GET /manage/weather/keys` | 로그인 |
| `GET /policy` | 공개 |
| `MKCALENDAR /caldav/:token/*` | 공개 |
| `OPTIONS /caldav/:token` | 공개 |
| `OPTIONS /caldav/:token/*` | 공개 |
| `PATCH /api/admin/users/:id` | admin |
| `PATCH /api/ai/admin/providers/:id` | admin |
| `PATCH /api/ai/prompts/:promptId` | 로그인 |
| `PATCH /api/ai/providers/:providerId` | 로그인 |
| `PATCH /api/ai/sessions/:sessionId` | 로그인 |
| `PATCH /api/blog/admin/categories/:id` | admin, editor |
| `PATCH /api/blog/admin/comments/:id` | admin, editor |
| `PATCH /api/blog/admin/posts/:id` | admin, editor |
| `PATCH /api/blog/admin/tags/:id` | admin, editor |
| `PATCH /api/blog/comments/:id` | 로그인 |
| `PATCH /api/calendar/admin/subscriptions/:id` | admin |
| `PATCH /api/calendar/events/:uid` | 로그인 |
| `PATCH /api/calendar/groups/:id` | 로그인 |
| `PATCH /api/calendar/subscription` | 로그인 |
| `PATCH /api/drive/assets/:assetId` | 로그인 |
| `PATCH /api/drive/folders/:folderId` | 로그인 |
| `PATCH /api/iidx/board/posts/:id` | 로그인 |
| `PATCH /api/iidx/preferences/display` | 로그인 |
| `PATCH /api/iidx/profiles/me` | 로그인 |
| `PATCH /api/iidx/records` | 로그인 |
| `PATCH /api/logs/:id/resolve` | admin, operator |
| `PATCH /api/mail/accounts/:accountId` | 로그인 |
| `PATCH /api/mail/accounts/:accountId/connection` | 로그인 |
| `PATCH /api/mail/admin/accounts/:id` | admin |
| `PATCH /api/rbms/fe/me/ai/credentials/:provider` | 로그인 |
| `PATCH /api/rbms/fe/me/folders/:folderId` | 로그인 |
| `PATCH /api/resume/:id` | 로그인 |
| `PATCH /api/resume/admin/:id` | admin |
| `PATCH /api/resume/web` | admin |
| `PATCH /api/spotify/accounts/:accountId` | 로그인 |
| `PATCH /api/spotify/admin/widget-tokens/:id` | admin |
| `PATCH /api/spotify/widget-tokens/:id/active` | 로그인 |
| `PATCH /api/trip/me/profile` | 로그인 |
| `PATCH /api/trip/posts/:id` | 로그인 |
| `PATCH /api/trip/trips/:id/members/:userId` | 로그인 |
| `PATCH /api/weather/keys/:id/limit` | admin, operator |
| `POST /admin/ai/providers/:id/delete` | admin |
| `POST /admin/ai/providers/:id/status` | admin |
| `POST /admin/api/tokens/:id/revoke` | admin |
| `POST /admin/blog/categories` | admin, editor |
| `POST /admin/blog/categories/:id/hide` | admin, editor |
| `POST /admin/blog/comments/:id/delete` | admin, editor |
| `POST /admin/blog/comments/:id/hide` | admin, editor |
| `POST /admin/blog/images/:id/delete` | admin, editor |
| `POST /admin/blog/posts/:id/comments` | admin, editor |
| `POST /admin/blog/posts/:id/delete` | admin, editor |
| `POST /admin/blog/posts/:id/hide` | admin, editor |
| `POST /admin/blog/posts/:id/notice` | admin, editor |
| `POST /admin/blog/posts/:id/publish` | admin, editor |
| `POST /admin/blog/tags` | admin, editor |
| `POST /admin/blog/tags/:id/delete` | admin, editor |
| `POST /admin/blog/tools` | admin, editor |
| `POST /admin/blog/tools/:id/delete` | admin, editor |
| `POST /admin/blog/tools/:id/down` | admin, editor |
| `POST /admin/blog/tools/:id/hide` | admin, editor |
| `POST /admin/blog/tools/:id/up` | admin, editor |
| `POST /admin/blog/tools/:id/update` | admin, editor |
| `POST /admin/calendar/subscriptions/:id/revoke` | admin |
| `POST /admin/drive/assets/:id/delete` | admin |
| `POST /admin/login/logout` | 공개 |
| `POST /admin/logs/:id/resolve` | admin, operator |
| `POST /admin/mail/accounts/:id/sync` | admin |
| `POST /admin/mail/accounts/:id/toggle` | admin |
| `POST /admin/mail/uploads/:id/delete` | admin |
| `POST /admin/messages/:id/delete` | admin, editor |
| `POST /admin/messages/:id/restore` | admin, editor |
| `POST /admin/metrics/tokens` | admin, operator |
| `POST /admin/metrics/tokens/:id/revoke` | admin, operator |
| `POST /admin/resumes/:id/delete` | admin |
| `POST /admin/resumes/:id/visibility` | admin |
| `POST /admin/sessions/:id/revoke` | admin |
| `POST /admin/sessions/user/:userId/revoke-all` | admin |
| `POST /admin/spotify/keys/:id/revoke` | admin |
| `POST /admin/spotify/widget-tokens/:id/toggle` | admin |
| `POST /admin/users/:id/ban` | admin |
| `POST /admin/users/:id/quota` | admin |
| `POST /admin/users/:id/role` | admin |
| `POST /admin/users/:id/sessions/:sid/revoke` | admin |
| `POST /admin/users/:id/sessions/revoke-all` | admin |
| `POST /admin/weather/cache/:nx/:ny/drop` | admin, operator |
| `POST /admin/weather/keys/:id/revoke` | admin, operator |
| `POST /api/ai/:provider/models/refresh` | 로그인 |
| `POST /api/ai/attachments` | 로그인 |
| `POST /api/ai/completions` | 로그인 |
| `POST /api/ai/completions/stream` | 로그인 |
| `POST /api/ai/prompts` | 로그인 |
| `POST /api/ai/providers` | 로그인 |
| `POST /api/ai/sessions` | 로그인 |
| `POST /api/ai/sessions/:sessionId/messages` | 로그인 |
| `POST /api/ai/sessions/:sessionId/messages/stream` | 로그인 |
| `POST /api/auth/admin/ban-user` | admin |
| `POST /api/auth/admin/create-user` | admin |
| `POST /api/auth/admin/has-permission` | 공개 |
| `POST /api/auth/admin/impersonate-user` | admin |
| `POST /api/auth/admin/list-user-sessions` | admin |
| `POST /api/auth/admin/remove-user` | admin |
| `POST /api/auth/admin/revoke-user-session` | admin |
| `POST /api/auth/admin/revoke-user-sessions` | admin |
| `POST /api/auth/admin/set-role` | admin |
| `POST /api/auth/admin/set-user-password` | admin |
| `POST /api/auth/admin/stop-impersonating` | 로그인 |
| `POST /api/auth/admin/unban-user` | admin |
| `POST /api/auth/admin/update-user` | admin |
| `POST /api/auth/get-access-token` | 공개 |
| `POST /api/auth/link-social` | 로그인 |
| `POST /api/auth/refresh-token` | 공개 |
| `POST /api/auth/revoke-other-sessions` | 로그인 |
| `POST /api/auth/revoke-session` | 로그인 |
| `POST /api/auth/revoke-sessions` | 로그인 |
| `POST /api/auth/sign-in/social` | 공개 |
| `POST /api/auth/sign-out` | 공개 |
| `POST /api/auth/token` | 로그인 |
| `POST /api/auth/unlink-account` | 로그인 |
| `POST /api/auth/update-session` | 로그인 |
| `POST /api/auth/update-user` | 로그인 |
| `POST /api/blog/admin/messages/:id/restore` | admin, editor |
| `POST /api/blog/categories` | admin, editor |
| `POST /api/blog/comments` | 로그인 |
| `POST /api/blog/images/complete` | 공개 |
| `POST /api/blog/images/prepare` | admin, editor |
| `POST /api/blog/lifecycle/purge-messages` | 키·토큰 |
| `POST /api/blog/messages` | admin, editor |
| `POST /api/blog/posts` | admin, editor |
| `POST /api/blog/posts/:id/publish` | admin, editor |
| `POST /api/blog/posts/:id/unpublish` | admin, editor |
| `POST /api/blog/posts/:id/view` | 공개 |
| `POST /api/blog/tags` | admin, editor |
| `POST /api/calendar/events` | 로그인 |
| `POST /api/calendar/events/create` | 로그인 |
| `POST /api/calendar/groups` | 로그인 |
| `POST /api/calendar/subscription` | 로그인 |
| `POST /api/calendar/subscription/regenerate` | 로그인 |
| `POST /api/calendar/subscription/regenerate-ics` | 로그인 |
| `POST /api/drive/assets` | 로그인 |
| `POST /api/drive/assets/:assetId/complete` | 키·토큰 |
| `POST /api/drive/assets/:assetId/gdrive-token` | 키·토큰 |
| `POST /api/drive/assets/:assetId/status` | 키·토큰 |
| `POST /api/drive/assets/prepare` | 로그인 |
| `POST /api/drive/folders` | 로그인 |
| `POST /api/drive/items/delete` | 로그인 |
| `POST /api/drive/items/move` | 로그인 |
| `POST /api/drive/items/visibility` | 로그인 |
| `POST /api/drive/lifecycle/auto-promote` | 키·토큰 |
| `POST /api/drive/lifecycle/clean-uploads` | 키·토큰 |
| `POST /api/drive/lifecycle/evict-local` | 키·토큰 |
| `POST /api/drive/lifecycle/evict-r2` | 키·토큰 |
| `POST /api/iidx/account` | 로그인 |
| `POST /api/iidx/account/link` | 로그인 |
| `POST /api/iidx/auth/sign-in/email` | 공개 |
| `POST /api/iidx/auth/sign-out` | 공개 |
| `POST /api/iidx/auth/sign-up/email` | 공개 |
| `POST /api/iidx/board/posts` | 로그인 |
| `POST /api/iidx/board/posts/:id/comments` | 로그인 |
| `POST /api/iidx/cache/refresh` | 로그인 |
| `POST /api/iidx/catalog/sync` | admin |
| `POST /api/iidx/import/records` | 로그인 |
| `POST /api/iidx/uploads` | 로그인 |
| `POST /api/jobs/:domain/:name` | 키·토큰 |
| `POST /api/logs` | 키·토큰 |
| `POST /api/logs/batch` | 키·토큰 |
| `POST /api/logs/device-keys` | admin, operator |
| `POST /api/logs/purge` | admin, operator |
| `POST /api/logs/resolve` | admin, operator |
| `POST /api/mail/accounts` | 로그인 |
| `POST /api/mail/accounts/:accountId/test` | 로그인 |
| `POST /api/mail/accounts/test` | 로그인 |
| `POST /api/mail/admin/accounts/:id/sync` | admin |
| `POST /api/mail/drafts` | 로그인 |
| `POST /api/mail/messages/:messageId/forward` | 로그인 |
| `POST /api/mail/messages/:messageId/reply` | 로그인 |
| `POST /api/mail/messages/delete` | 로그인 |
| `POST /api/mail/messages/mark-all-read` | 로그인 |
| `POST /api/mail/messages/mark-read` | 로그인 |
| `POST /api/mail/messages/mark-unread` | 로그인 |
| `POST /api/mail/messages/move` | 로그인 |
| `POST /api/mail/messages/send` | 로그인 |
| `POST /api/mail/messages/star` | 로그인 |
| `POST /api/mail/messages/unstar` | 로그인 |
| `POST /api/mail/sync` | 로그인 |
| `POST /api/mail/sync/historical` | 로그인 |
| `POST /api/mail/uploads` | 로그인 |
| `POST /api/metrics/archive` | 키·토큰 |
| `POST /api/metrics/ingest` | 키·토큰 |
| `POST /api/metrics/ingest/batch` | 키·토큰 |
| `POST /api/metrics/tokens` | admin, operator |
| `POST /api/rbms/admin/builds` | admin |
| `POST /api/rbms/admin/chart-patterns/recompute` | admin |
| `POST /api/rbms/admin/traces/recompute` | admin |
| `POST /api/rbms/auth/login` | 공개 |
| `POST /api/rbms/auth/register` | 공개 |
| `POST /api/rbms/auth/sign-out` | 공개 |
| `POST /api/rbms/charts/:hash/replays` | 로그인 |
| `POST /api/rbms/charts/:hash/traces` | 로그인 |
| `POST /api/rbms/courses` | 로그인 |
| `POST /api/rbms/fe/account` | 로그인 |
| `POST /api/rbms/fe/account/link` | 로그인 |
| `POST /api/rbms/fe/auth/login` | 공개 |
| `POST /api/rbms/fe/auth/register` | 공개 |
| `POST /api/rbms/fe/me/ai/credentials/:provider/validate` | 로그인 |
| `POST /api/rbms/fe/me/ai/gauge-advice` | 로그인 |
| `POST /api/rbms/fe/me/ai/goals` | 로그인 |
| `POST /api/rbms/fe/me/ai/goals/:goalId/plan` | 로그인 |
| `POST /api/rbms/fe/me/ai/judge-habit` | 로그인 |
| `POST /api/rbms/fe/me/ai/plays/:scoreId/coach` | 로그인 |
| `POST /api/rbms/fe/me/ai/plays/:scoreId/compare` | 로그인 |
| `POST /api/rbms/fe/me/ai/practice-folder` | 로그인 |
| `POST /api/rbms/fe/me/ai/practice-folder/preview` | 로그인 |
| `POST /api/rbms/fe/me/ai/recommend` | 로그인 |
| `POST /api/rbms/fe/me/ai/record-query` | 로그인 |
| `POST /api/rbms/fe/me/ai/record-query/run` | 로그인 |
| `POST /api/rbms/fe/me/ai/report` | 로그인 |
| `POST /api/rbms/fe/me/ai/training-charts` | 로그인 |
| `POST /api/rbms/fe/me/ai/weekly` | 로그인 |
| `POST /api/rbms/fe/me/folders` | 로그인 |
| `POST /api/rbms/fe/me/folders/:folderId/items` | 로그인 |
| `POST /api/rbms/fe/me/folders/:folderId/items/remove` | 로그인 |
| `POST /api/rbms/fe/tokens` | 로그인 |
| `POST /api/rbms/match/ticket` | 로그인 |
| `POST /api/rbms/scores` | 로그인 |
| `POST /api/rbms/tables` | admin |
| `POST /api/resume` | 로그인 |
| `POST /api/spotify/keys` | 로그인 |
| `POST /api/spotify/widget-tokens` | 로그인 |
| `POST /api/trip/admin/posts/:id/restore` | admin |
| `POST /api/trip/admin/reports/:id/ban` | admin |
| `POST /api/trip/admin/reports/:id/dismiss` | admin |
| `POST /api/trip/admin/reports/:id/hide` | admin |
| `POST /api/trip/admin/reports/:id/reopen` | admin |
| `POST /api/trip/ai/jobs` | 로그인 |
| `POST /api/trip/ai/jobs/:id/retry` | 로그인 |
| `POST /api/trip/ai/proposals/:id/apply` | 로그인 |
| `POST /api/trip/ai/proposals/:id/decision` | 로그인 |
| `POST /api/trip/auth/sign-out` | 공개 |
| `POST /api/trip/developer-tokens` | 로그인 |
| `POST /api/trip/me/invites/accept` | 로그인 |
| `POST /api/trip/me/welcome` | 로그인 |
| `POST /api/trip/posts` | 로그인 |
| `POST /api/trip/posts/:id/comments` | 로그인 |
| `POST /api/trip/posts/:id/view` | 공개 |
| `POST /api/trip/reports` | 로그인 |
| `POST /api/trip/trips` | 로그인 |
| `POST /api/trip/trips/:id/members` | 로그인 |
| `POST /api/trip/trips/from-template` | 로그인 |
| `POST /api/trip/uploads` | 로그인 |
| `POST /api/trip/v1/trips` | 키·토큰 |
| `POST /api/weather/keys` | 로그인 |
| `POST /manage/ai/providers` | 로그인 |
| `POST /manage/ai/providers/:id/delete` | 로그인 |
| `POST /manage/calendar/events` | 로그인 |
| `POST /manage/calendar/events/:uid/delete` | 로그인 |
| `POST /manage/calendar/events/:uid/update` | 로그인 |
| `POST /manage/calendar/groups` | 로그인 |
| `POST /manage/calendar/groups/:id/delete` | 로그인 |
| `POST /manage/calendar/groups/:id/update` | 로그인 |
| `POST /manage/calendar/subscription` | 로그인 |
| `POST /manage/calendar/subscription/regenerate` | 로그인 |
| `POST /manage/calendar/subscription/regenerate-ics` | 로그인 |
| `POST /manage/drive/assets/:id/delete` | 로그인 |
| `POST /manage/drive/assets/:id/update` | 로그인 |
| `POST /manage/drive/folders` | 로그인 |
| `POST /manage/drive/folders/:id/delete` | 로그인 |
| `POST /manage/drive/folders/:id/update` | 로그인 |
| `POST /manage/mail/accounts` | 로그인 |
| `POST /manage/mail/accounts/:id/delete` | 로그인 |
| `POST /manage/mail/accounts/:id/test` | 로그인 |
| `POST /manage/mail/accounts/:id/update` | 로그인 |
| `POST /manage/mail/messages/:id/forward` | 로그인 |
| `POST /manage/mail/messages/:id/reply` | 로그인 |
| `POST /manage/mail/messages/delete` | 로그인 |
| `POST /manage/mail/messages/mark-all-read` | 로그인 |
| `POST /manage/mail/messages/mark-read` | 로그인 |
| `POST /manage/mail/messages/mark-unread` | 로그인 |
| `POST /manage/mail/messages/move` | 로그인 |
| `POST /manage/mail/messages/send` | 로그인 |
| `POST /manage/mail/messages/star` | 로그인 |
| `POST /manage/mail/messages/unstar` | 로그인 |
| `POST /manage/mail/messages/uploads/delete` | 로그인 |
| `POST /manage/mail/sync` | 로그인 |
| `POST /manage/mail/sync/historical` | 로그인 |
| `POST /manage/resume` | 로그인 |
| `POST /manage/resume/:id/delete` | 로그인 |
| `POST /manage/resume/:id/update` | 로그인 |
| `POST /manage/spotify/accounts/:id/delete` | 로그인 |
| `POST /manage/spotify/accounts/:id/update` | 로그인 |
| `POST /manage/spotify/keys` | 로그인 |
| `POST /manage/spotify/keys/:id/delete` | 로그인 |
| `POST /manage/spotify/widget-tokens` | 로그인 |
| `POST /manage/spotify/widget-tokens/:id/delete` | 로그인 |
| `POST /manage/spotify/widget-tokens/:id/toggle` | 로그인 |
| `POST /manage/tokens` | 로그인 |
| `POST /manage/tokens/:id/delete` | 로그인 |
| `POST /manage/weather/keys` | 로그인 |
| `POST /manage/weather/keys/:id/delete` | 로그인 |
| `POST /upload` | 공개 |
| `POST /upload-blog-image` | 공개 |
| `PROPFIND /` | 키·토큰 |
| `PROPFIND /.well-known/caldav` | 키·토큰 |
| `PROPFIND /.well-known/caldav/` | 키·토큰 |
| `PROPFIND /caldav/:token` | 공개 |
| `PROPFIND /caldav/:token/` | 공개 |
| `PROPFIND /caldav/:token/default` | 공개 |
| `PROPFIND /caldav/:token/default/` | 공개 |
| `PROPFIND /calendar/dav/*` | 키·토큰 |
| `PROPFIND /principals/` | 키·토큰 |
| `PROPFIND /principals/*` | 키·토큰 |
| `PROPPATCH /caldav/:token` | 공개 |
| `PROPPATCH /caldav/:token/` | 공개 |
| `PROPPATCH /caldav/:token/*` | 공개 |
| `PUT /api/blog/admin/site-links` | admin, editor |
| `PUT /api/blog/admin/site-settings` | admin, editor |
| `PUT /api/blog/posts/:id` | admin, editor |
| `PUT /api/blog/posts/:id/draft` | admin, editor |
| `PUT /api/calendar/events/:uid` | 로그인 |
| `PUT /api/calendar/groups/order` | 로그인 |
| `PUT /api/iidx/account/password` | 로그인 |
| `PUT /api/iidx/blocks/:handle` | 로그인 |
| `PUT /api/iidx/profiles/:handle/follow` | 로그인 |
| `PUT /api/lazy/profile` | 로그인 |
| `PUT /api/mail/accounts/order` | 로그인 |
| `PUT /api/mail/drafts/:id` | 로그인 |
| `PUT /api/rbms/admin/ai/limits` | admin |
| `PUT /api/rbms/admin/chart-blocklist` | admin |
| `PUT /api/rbms/admin/chart-patterns/:md5` | admin |
| `PUT /api/rbms/fe/account/password` | 로그인 |
| `PUT /api/rbms/fe/me/ai/credentials/:provider` | 로그인 |
| `PUT /api/rbms/fe/me/ai/settings` | 로그인 |
| `PUT /api/rbms/fe/me/dans/display` | 로그인 |
| `PUT /api/rbms/fe/me/folders/:folderId/items` | 로그인 |
| `PUT /api/rbms/fe/me/folders/order` | 로그인 |
| `PUT /api/rbms/fe/me/traces/sharing` | 로그인 |
| `PUT /api/rbms/players/:playerId/rivals` | 본인 |
| `PUT /api/rbms/players/:playerId/settings/:name` | 본인 |
| `PUT /api/trip/admin/users/:userId/ban` | admin |
| `PUT /api/trip/ai/keys/:provider` | 로그인 |
| `PUT /api/trip/me/blocks/:userId` | 로그인 |
| `PUT /api/trip/me/username` | 로그인 |
| `PUT /api/trip/posts/:id/accepted-comment` | 로그인 |
| `PUT /api/trip/posts/:id/like` | 로그인 |
| `PUT /api/trip/trips/:id/basics` | 로그인 |
| `PUT /api/trip/trips/:id/bookings` | 로그인 |
| `PUT /api/trip/trips/:id/bookings/:bookingId/check` | 로그인 |
| `PUT /api/trip/trips/:id/content` | 로그인 |
| `PUT /api/trip/trips/:id/day-order` | 로그인 |
| `PUT /api/trip/trips/:id/days` | 로그인 |
| `PUT /api/trip/trips/:id/days/:dayId/memo` | 로그인 |
| `PUT /api/trip/trips/:id/favorite` | 로그인 |
| `PUT /api/trip/trips/:id/flights` | 로그인 |
| `PUT /api/trip/trips/:id/info-sections` | 로그인 |
| `PUT /api/trip/trips/:id/like` | 로그인 |
| `PUT /api/trip/trips/:id/lodgings` | 로그인 |
| `PUT /api/trip/trips/:id/schedule-items/:itemId/check` | 로그인 |
| `PUT /api/trip/trips/:id/schedule-kinds` | 로그인 |
| `PUT /api/trip/trips/:id/share` | 로그인 |
| `PUT /api/trip/trips/:id/sidebar` | 로그인 |
| `PUT /api/trip/v1/trips/:id` | 키·토큰 |
| `PUT /caldav/:token/:uid` | 공개 |
| `PUT /caldav/:token/default/:uid` | 공개 |
| `REPORT /caldav/:token` | 공개 |
| `REPORT /caldav/:token/` | 공개 |
| `REPORT /caldav/:token/default` | 공개 |
| `REPORT /caldav/:token/default/` | 공개 |

## trender

위의 표에는 trender 가 없다. 도구가 원본에 등록된 경로를 읽는데 원본에는 trender 가 없기 때문이다. 아래 표는 `src/routes/trender/mod.rs` 를 보고 손으로 적었고, 권한은 `src/routes/trender/` 의 `cargo test` 가 확인한다. 도구로 위의 표를 다시 만들면 이 절이 지워지므로, 도구에 trender 를 더하기 전까지는 다시 넣는다.

| 엔드포인트 | 누가 쓸 수 있나 |
| --- | --- |
| `DELETE /api/trender/articles/:id/bookmark` | 로그인 |
| `DELETE /api/trender/reports/:id/bookmark` | 로그인 |
| `GET /api/trender/articles` | 공개 |
| `GET /api/trender/articles/:id` | 공개 |
| `GET /api/trender/bookmarks` | 로그인 |
| `GET /api/trender/marks` | 로그인 |
| `GET /api/trender/reports` | 공개 |
| `GET /api/trender/reports/:id` | 공개 |
| `GET /api/trender/sources` | 공개 |
| `GET /api/trender/sources/status` | admin, operator |
| `GET /api/trender/summary` | 공개 |
| `POST /api/trender/ingest` | 키·토큰 |
| `POST /api/trender/ingest/check` | 키·토큰 |
| `PUT /api/trender/articles/:id/bookmark` | 로그인 |
| `PUT /api/trender/articles/:id/view` | 로그인 |
| `PUT /api/trender/reports/:id/bookmark` | 로그인 |

수집 요청 두 개의 "키·토큰" 은 `TRENDER_WEBHOOK_SECRET` 으로 만든 서명이다. 이전 사용자의 이름과 기록을 주는 엔드포인트는 없다.
