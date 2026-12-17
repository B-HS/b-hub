# metrics 도메인

> 기준: 2026-09-07 (fix/audit-batch4-performance @ 4차 배치 커밋분) 코드 검증. 다루는 코드: `route/metrics/ingest.ts`, `route/metrics/token.ts`, `route/metrics/query.ts`, `service/domain/metrics/token.ts`, `service/domain/metrics/log.ts`, `dto/metrics/token.ts`, `dto/metrics/ingest.ts`, `dto/metrics/query.ts`, `compose/metrics.ts`, `compose/types.ts`, `compose/index.ts`, `middleware/require-metrics-token.ts`, `db/schema.ts`(`metrics_token`), `db/mongo.ts`, `route/index.ts`, `index.ts`, `page/admin/pages/metrics.tsx`, `lib/error-code.ts`, `lib/error-message.ts`, `lib/error.ts`

## 개요

- 시스템 모니터링 대시보드(클라이언트 프로젝트명 **machboard**)의 수집 API 도메인. 클라이언트(Tauri 데스크톱/headless 데몬/ESP32)가 시스템 정보 JSON 을 주기 전송하면 저장·조회·시계열을 제공한다. 온라인/오프라인 판정은 조회 시점에 계산한다(별도 감시 크론·푸시 알림 없음 — 2026-07-22 사용자 결정으로 하트비트 크론+Discord 알림은 도입 직후 제거).
- **저장소가 하이브리드**다: 토큰 메타(별칭·scope·만료·폐기)는 **MySQL**(`metrics_token`), 수집 로그 본문과 디바이스 레지스트리는 **MongoDB**(`MONGODB_URI`, DB명 고정 `metrics`). 한 도메인이 관계형·문서형 두 저장소를 함께 쓰는 유일한 케이스다.
- **`MONGODB_URI` 미설정 시 graceful 비활성**: `composeMetrics` 가 `{}` 를 반환해 `metricsTokenService`/`metricsLogService` 가 미주입되고, metrics 라우트만 `SERVICE_NOT_CONFIGURED`(503, `stub`)로 실패한다. 앱 전체는 정상 부팅한다(ai 도메인의 `AI_ENCRYPTION_KEY` 패턴과 동일).
- 클라이언트 측 수집 계약(엔드포인트·헤더·필드·재시도)은 [../metrics-client-contract.md](../metrics-client-contract.md)가 정본이며, 여기서는 서버 파일 맵·엔드포인트·흐름·함정만 담는다.

### scope 체계

- 토큰 `scope` 는 `client`(수집 전용) / `admin`(수집 + 조회 + 토큰 관리) 2종(`METRICS_TOKEN_SCOPE`, `dto/metrics/token.ts`). 기본값 `client`.
- 수집(`/ingest`·`/ingest/batch`)은 `client` scope 로 충분하고, 조회·토큰 API(`/tokens`·`/devices`·`/logs`·`/series`)는 `admin` scope 를 요구한다(client 토큰이면 403 `METRICS_TOKEN_FORBIDDEN`). 인증은 `requireMetricsToken({ scope, checkRateLimit? })` 미들웨어가 강제한다.
- 최초 admin 토큰은 어드민 SSR(`/admin/metrics/tokens`)에서 발급한다([../admin-features.md](../admin-features.md) §5.5). 평문은 발급 1회만 표시(sha256 해시 저장).

## 데이터 모델

- **MySQL** `metrics_token`(`MetricsToken`/`NewMetricsToken`): `token`(sha256 해시, unique) · `alias` · `scope`(기본 `client`) · `daily_limit`(기본 20000) · `expires_at`(nullable) · `last_used_at` · `revoked_at` · `created_at`. 인덱스 `idx_metrics_token_scope`. 컬럼 전수는 [../reference/db-schema.md](../reference/db-schema.md) §metrics.
- **MongoDB**(비-Drizzle, `db/mongo.ts`, DB `metrics`):
  - `metrics_logs`(`MetricsLogDoc`): `tokenId`·`tokenAlias`·`deviceId`·`hostname`/`os`/`arch`/`agentVersion`(nullable)·`payload`(자유 JSON)·`receivedAt`. 인덱스 `{receivedAt:1}` **TTL 90일** + `{tokenId,receivedAt}` + `{deviceId,receivedAt}`.
  - `metrics_devices`(`MetricsDeviceDoc`): `deviceId`(unique)·`tokenId`·`tokenAlias`·메타(nullable)·`intervalSec`(nullable)·`firstSeenAt`·`lastSeenAt`. 인덱스 `{deviceId}` unique.
  - 인덱스는 런타임이 아니라 **`bun run mongo:indexes`**(`scripts/ensure-mongo-indexes.ts` → `ensureMetricsIndexes`)로 보장한다. 초기엔 콜드스타트 fire-and-forget 생성이었으나 Vercel freeze 에 잘려 클라이언트가 닫힌 채 방치되는 사고(TopologyClosed 전면 500)를 유발해 제거했다. 싱글턴 재생성용 `resetMongo`·종료용 `closeMongo` 제공.

## 파일 맵

| 파일 | 역할 |
|---|---|
| `route/metrics/ingest.ts` | HTTP 경계 — `createMetricsIngestRoute`. 단건 POST `/` + 배치 POST `/batch`(둘 다 `requireMetricsToken` client scope + rate limit + `bodyLimit`). **본문 상한**: 단건 128KB → 413 `METRICS_PAYLOAD_TOO_LARGE`, 배치 4MB → 413 `METRICS_BATCH_TOO_LARGE`. payload 직렬화 **바이트 길이**(`Buffer.byteLength`) 64KB 초과 413, 배치 50건 초과 413 |
| `route/metrics/token.ts` | HTTP 경계 — `createMetricsTokenRoute`. 토큰 GET/POST/DELETE, 전부 `requireMetricsToken` **admin scope**. POST 응답 `{ id, token }`(평문 1회) |
| `route/metrics/query.ts` | HTTP 경계 — `createMetricsQueryRoute`. GET `/devices`·`/logs`(`paginatedResponse`)·`/series`, 전부 admin scope. series 는 디바이스 미존재 시 404 |
| `route/metrics/archive.ts` | HTTP 경계 — `createMetricsArchiveRoute`. GET+POST `/archive`, `verifyCronAuth`(cron 인증). `archiveOldLogs` 호출 → 아카이브 요약 |
| `service/domain/metrics/token.ts` | 도메인 로직 — `createMetricsTokenService`(create·validate·checkRateLimit·revoke·listAll), `MetricsTokenServiceDb`. 토큰은 `hashToken`(sha256) 저장, `expiresInDays`→`expiresAt`, validate 시 폐기·만료면 null·`lastUsedAt` fire-and-forget 갱신(**직전 갱신이 5분 이상 지났을 때만** — `LAST_USED_UPDATE_INTERVAL_MS`). rate limit = rolling 24h Mongo 이벤트 수 < `dailyLimit` |
| `service/domain/metrics/log.ts` | 도메인 로직 — `createMetricsLogService`(ingest·list·listDevices·getDevice·series), `MetricsLogServiceDb`. online 판정 = `now - lastSeenAt < max(3×intervalSec, 5분)`. ingest 는 `receivedAt` 서버시각 + 디바이스별 최신 이벤트를 모아 `upsertDevices`(복수) 1회 호출. 인계 타입 `MetricsDeviceUpsert` |
| `dto/metrics/token.ts` | Zod — `METRICS_TOKEN_SCOPE`(client/admin), `metricsTokenCreateSchema`(alias 1~100·scope enum def client·expiresInDays 1~3650 opt·dailyLimit opt), `metricsTokenResponseSchema` |
| `dto/metrics/ingest.ts` | Zod — `METRICS_PAYLOAD_MAX_BYTES`(65536)·`METRICS_BATCH_MAX`(50), `metricsIngestSchema`(deviceId 1~64 필수·메타 opt·intervalSec opt·payload record), `metricsIngestBatchSchema`(events min 1) |
| `dto/metrics/query.ts` | Zod — `metricsLogListQuerySchema`(deviceId/tokenId/from/to/limit≤200 def50/offset), `metricsSeriesQuerySchema`(deviceId 필수·field dot-path regex·from/to·limit≤2000 def500), 응답 스키마 2종 |
| `compose/metrics.ts` | DI — `composeMetrics`가 `MONGODB_URI` 없으면 `{}` 반환. `tokenDb` 는 Drizzle(단 `countEventsSince` 는 Mongo 카운트), `logDb` 는 Mongo 구현. `buildSeriesPipeline`·`buildDeviceUpsertOperations`(디바이스 upsert `bulkWrite` 오퍼레이션 생성) export |
| `compose/types.ts` | `ComposeMetricsArgs = ComposeCoreArgs`(`{ db, env }`) |
| `compose/index.ts` | `const metrics = composeMetrics(core)` + return 객체에 `...metrics` 스프레드 병합 |
| `middleware/require-metrics-token.ts` | 토큰 인증 — `Authorization: Bearer` 또는 `X-Metrics-Token` 헤더. validate 실패 401, admin 요구인데 client 토큰이면 403, `checkRateLimit:true` 옵션 시 429. 통과 시 `metricsTokenId`/`metricsTokenAlias` 컨텍스트 세팅 |
| `db/schema.ts` | `metrics_token`(`MetricsToken`/`NewMetricsToken`) 테이블 정의 |
| `db/mongo.ts` | `mongodb` v7 싱글턴 `getMongo(uri)`(+`resetMongo(stale?)`·`closeMongo`·`isMongoClientClosed`·`ensureMetricsIndexes`), `MetricsLogDoc`·`MetricsDeviceDoc`. 서버리스용 옵션(serverSelection/connect 8s, maxPoolSize 5) |
| `lib/cron-auth.ts` | `verifyCronAuth(c, secret)` — Bearer/`x-cron-secret` == secret 검증. metrics archive + drive lifecycle cron 공용 |
| `route/index.ts` | `/metrics/ingest`·`/metrics/tokens`·`/metrics`(query)·`/metrics`(archive)로 마운트(`stub` 래핑, 더 구체적인 접두사 먼저) |
| `page/admin/pages/metrics.tsx` | 어드민 SSR — 토큰 목록/발급/폐기(`/admin/metrics/tokens`). 미구성 시 안내 렌더 |
| `lib/error-code.ts` · `lib/error-message.ts` · `lib/error.ts` | `METRICS_TOKEN_INVALID`(401)·`METRICS_TOKEN_FORBIDDEN`(403)·`METRICS_TOKEN_NOT_FOUND`(404)·`METRICS_TOKEN_RATE_LIMIT`(429)·`METRICS_PAYLOAD_TOO_LARGE`(413)·`METRICS_BATCH_TOO_LARGE`(413)·`METRICS_DEVICE_NOT_FOUND`(404)·`METRICS_INGEST_FAILED`(500) 코드·메시지·상태 |

## API 엔드포인트

`route/index.ts`에서 `/metrics/ingest`·`/metrics/tokens`·`/metrics`로 마운트되고, `index.ts`에서 라우터 전체가 `/api`로 마운트된다. 인증 표기 `metrics-token(client|admin)` = `requireMetricsToken`(Bearer/`X-Metrics-Token`).

| Method | Path | 인증 | 설명 |
|--------|------|------|------|
| POST | `/api/metrics/ingest` | metrics-token(client)+rate limit | 단건 수집. **본문 128KB 초과** 또는 payload 직렬화 바이트 길이 64KB 초과 시 413 `METRICS_PAYLOAD_TOO_LARGE`. 응답 `{ count }` |
| POST | `/api/metrics/ingest/batch` | metrics-token(client)+rate limit | 배치 수집(events 1~50, 50 초과 413 `METRICS_BATCH_TOO_LARGE`). **본문 4MB 초과 시에도 같은 코드**. 응답 `{ count }` |
| GET | `/api/metrics/tokens` | metrics-token(admin) | 토큰 목록 조회 |
| POST | `/api/metrics/tokens` | metrics-token(admin) | 토큰 발급. 평문 토큰은 응답 `{ id, token }`로 1회만 반환 |
| DELETE | `/api/metrics/tokens/:id` | metrics-token(admin) | 토큰 폐기(`revoked_at` 기록). 없으면 404 `METRICS_TOKEN_NOT_FOUND` |
| GET | `/api/metrics/devices` | metrics-token(admin) | 디바이스 목록(각 행 `online` 계산 포함) |
| GET | `/api/metrics/logs` | metrics-token(admin) | 수집 로그 목록/필터(deviceId·tokenId·from·to·limit·offset). `paginatedResponse` |
| GET | `/api/metrics/series` | metrics-token(admin) | payload 수치 필드 시계열. 디바이스 미존재 시 404 `METRICS_DEVICE_NOT_FOUND` |
| GET·POST | `/api/metrics/archive` | cron-secret(`UPLOAD_SERVER_SECRET`) | 핫 보관(7일) 경과 로그 R2 아카이브 후 삭제. Vercel cron(`20 4 * * *`) |

## 핵심 흐름

- **수집**: 클라이언트가 `Authorization: Bearer <token>` 또는 `X-Metrics-Token` 으로 POST `/api/metrics/ingest`(단건)·`/api/metrics/ingest/batch`(≤50) → `requireMetricsToken`(client scope 검증 + rolling 24h rate limit) → **본문 상한 검사**(`bodyLimit` — 단건 128KB `METRICS_PAYLOAD_TOO_LARGE`, 배치 4MB `METRICS_BATCH_TOO_LARGE`. 둘 다 `errorResponse` 봉투로 413) → DTO 검증 → payload 크기 검사(`Buffer.byteLength(JSON.stringify(payload))` >64KB 413) → `metricsLogService.ingest` 가 `receivedAt` 서버시각으로 `metrics_logs` insert + 디바이스별 최신 이벤트로 `metrics_devices` upsert.
    - 본문 상한은 DTO 파싱 **이전**에 걸리므로, 거대한 본문이 메모리에 전부 올라오기 전에 끊긴다. 기존 64KB payload 상한은 그대로 남아 있어 정상 클라이언트(dashboard·ESP32)에는 변화가 없다.
- **디바이스 메타 보존**: 디바이스 upsert 는 null 메타를 `$set` 이 아니라 `$setOnInsert` 로 보내 **기존 메타를 null 로 덮지 않는다**(간헐적으로 메타 없는 이벤트가 와도 최초 등록값 유지).
- **디바이스 upsert 는 배치 1회다**(감사 P-21): 서비스가 배치 안 디바이스별 최신 이벤트를 모아 `upsertDevices(rows)` 를 한 번 부르고, compose 가 `buildDeviceUpsertOperations` 로 각 행을 `updateOne`(`upsert: true`) 오퍼레이션으로 바꿔 **`devices.bulkWrite(operations)`** 한 번에 보낸다. 이전에는 디바이스 수만큼 `updateOne` 을 직렬로 await 했다. 행별 `$set`/`$setOnInsert` 구성은 종전과 동일하고, 빈 배열이면 Mongo 를 부르지 않는다.
- **로그 목록 조회는 count 와 select 를 병렬로** 돈다(감사 P-01): `listLogs` 가 `countDocuments` 와 `find(...).toArray()` 를 `Promise.all` 로 실행한다(각각 `runMongo` 로 감싼 채). 응답(`paginatedResponse`)은 불변이다.
- **조회·시계열**: admin scope 토큰으로 GET `/api/metrics/devices`(online = `now-lastSeenAt < max(3×intervalSec, 5분)`), `/api/metrics/logs`(페이지네이션), `/api/metrics/series`(aggregate: `payload.<field>` 가 number 인 문서만 → 최신순 limit → `{t,v}` 매핑 후 시간 오름차순 reverse).
- **series 파이프라인은 `buildSeriesPipeline`(`compose/metrics.ts:37-46`)이 만든다.** `$match`(deviceId + `payload.<field>` 가 number + `receivedAt` 범위) → `$sort receivedAt:-1` → `$limit` → `$project { t, v }` 4단계다. `v` 표현식은 `buildSeriesValueExpression` 이 dot-path 를 재귀 분해해 만든다.
  - 경로 세그먼트가 **전부 비숫자면** 단순 `$payload.a.b` 문자열 경로다.
  - 숫자 세그먼트(`^(0|[1-9][0-9]*)$`)를 만나면 그 지점에서 `$let` + `$cond`(`$isArray`)로 갈라, **배열이면 `$arrayElemAt`, 객체면 숫자 키 접근**으로 처리하고 나머지 경로를 같은 방식으로 이어 붙인다. 즉 `cpu.cores.0.usage` 처럼 배열 인덱스가 낀 경로도 `v` 를 뽑아낸다.
  - 이전 구현은 `$project` 에 `"$payload." + field` 문자열만 넣어, 배열 인덱스 경로에서 `v` 가 누락된 `{t}` 만 나가고 대시보드 역직렬화가 실패할 수 있었다(C-11). `$match` 쪽은 여전히 `payload.<field>` 문자열 경로이며, Mongo 는 이 형태에서 배열 요소를 암묵적으로 훑으므로 필터는 그대로 동작한다.
- **아카이브(2026-07-22 사용자 결정: R2·핫 7일·매일)**: Vercel cron 이 매일 `/api/metrics/archive`(cron 인증) 호출 → `archiveOldLogs` 가 UTC 자정 기준 7일(`HOT_RETENTION_DAYS`) 이전의 **완결된 일자만** 순회하며, 일자별 전체 문서를 JSONL 로 직렬화 → gzip → R2 업로드 → **업로드 성공 후에만** 해당 일자 삭제. 실패 시 삭제가 실행되지 않아 데이터 유실이 없다.
- **실행당 처리량은 제한된다**: 한 번의 호출에서 **최대 3일치**(`ARCHIVE_MAX_DAYS_PER_RUN`)만 처리하고, 각 일자 시작 전에 경과 시간이 **200초**(`ARCHIVE_TIME_BUDGET_MS`)를 넘었으면 중단한다. 밀린 일자는 다음 실행에서 이어 처리된다 — 하루치 전체를 메모리에 모아 동기 gzip 하는 작업이 서버리스 실행 시간을 넘겨 통째로 실패하던 위험을 줄인다.
- **아카이브 키는 일자별 디렉터리 + 파트 번호**다: `metrics-archive/<YYYY-MM-DD>/<n>.jsonl.gz`. 업로드 전에 `metrics-archive/<day>/` 접두사를 나열해(`MetricsArchiveStorage.listKeys`) 비어 있는 가장 작은 `n`(0부터)을 고르므로, 같은 날짜를 다시 아카이브해도 **기존 파트를 덮어쓰지 않고** 새 파트로 쌓인다(이전 방식은 `metrics-archive/<day>.jsonl.gz` 단일 키를 덮어썼다). 이전 형식으로 이미 올라간 평면 키(`metrics-archive/<day>.jsonl.gz`)는 접두사가 달라 목록에 잡히지 않고 그대로 남는다.
- **집계 불일치는 보고한다**: 아카이브한 문서 수와 삭제된 문서 수가 다르면 `captureException` 으로 `metrics archive mismatch on <day>` 를 남긴다(응답의 `{ day, count, deleted }` 에도 그대로 드러난다). 어드민 차트(최대 7d)는 핫 데이터 범위와 일치한다. Mongo TTL(90일)은 아카이브 미동작 시의 백스톱으로 유지.
- **토큰 발급·폐기**: 최초 admin 토큰은 `/admin/metrics/tokens` SSR 에서 발급하고, 이후 API(`/api/metrics/tokens`)로도 admin scope 로 발급/폐기한다. 평문 토큰은 발급 응답 1회만 노출된다(sha256 해시 저장).

## 주의사항 / 함정

- **닫힌 Mongo 클라이언트 자가치유**: Vercel 인스턴스 freeze/thaw 로 클라이언트가 닫히면(`MongoTopologyClosedError`/`MongoNotConnectedError`) 모듈 캐시 싱글턴이 죽은 채 남아 전 요청 500 이 된다(2026-07-22 프로덕션 실사고). `compose/metrics.ts` 의 `runMongo` 가 이를 감지해 `resetMongo` 후 1회 재시도한다 — Mongo 호출을 새로 추가할 땐 반드시 `runMongo` 로 감싼다.
    - **재연결은 인스턴스 대조로 멱등화돼 있다**: `runMongo` 는 자기가 실제로 쓴 인스턴스를 `resetMongo(stale)` 에 넘기고, `resetMongo` 는 **현재 싱글턴이 그 인스턴스일 때만** 교체·종료한다. 병렬로 도는 두 호출(예: `listLogs` 의 count/select)이 같은 죽은 클라이언트로 동시에 실패해도, 뒤늦은 쪽이 앞선 재연결로 새로 만들어진 클라이언트를 닫지 않는다(4차 배치 조정자 보강 — [../acknowledge/2026-09-06-consumer-repos-and-compat.md](../acknowledge/2026-09-06-consumer-repos-and-compat.md), `tests/db/mongo.test.ts`).
- **`mongodb` 는 ^7.10.1**(`package.json`, GHSA-qmhq-mh7j-xr7c 패치 7.8.0 이상). 예전에는 7.x 의 bson 이 Bun 1.3.0 미구현 `node:v8` `startupSnapshot.isBuildingSnapshot` 을 호출해 모듈 로드가 크래시해 v6 에 고정했으나, bson 7.4.0 은 이 호출을 `try` 로 감싸 Bun 1.3.0 · 1.4.5 모두에서 로드되고 인덱스 생성 · `insertMany` · `bulkWrite` 업서트 · 조회 · 집계 · `deleteMany` 가 정상 동작함을 로컬 임시 mongod 로 실검증했다(2026-12-17). 메이저 업그레이드 전에는 계속 Bun 에서 모듈 로드를 먼저 확인한다.
- **MongoDB DB 명은 코드 상수 `metrics` 로 고정**이라 `MONGODB_URI` 의 path 세그먼트는 무시된다(`db/mongo.ts` `MONGO_DB_NAME`).
- **rate limit 카운트는 MySQL 이 아니라 Mongo 기준**: `MetricsTokenServiceDb.countEventsSince` 만 `compose/metrics.ts` 에서 `mongo.logs.countDocuments` 로 구현된다(나머지 token DB 는 Drizzle). 토큰 메타와 카운트 소스가 저장소를 넘나든다. 이 `countDocuments` 는 **캐시하지 않는다** — 4차 감사에서 캐시 후보였으나 일일 한도 판정의 정확성을 우선해 제외했다.
- **`last_used_at` 은 5분 단위로만 갱신된다**(감사 P-07): `validate` 가 직전 `lastUsedAt` 로부터 5분이 지났을 때만 `touchLastUsed` 를 띄운다(여전히 fire-and-forget, 실패는 `captureException`). 어드민 Metrics Tokens 화면의 "Last used" 는 최대 5분 뒤처져 보일 수 있다. `api_token` 도 같은 규칙이다([../admin-features.md](../admin-features.md) §16).
- **다운 푸시 알림 없음(의도)**: 온라인/오프라인은 `/api/metrics/devices` 조회 시점에만 계산된다. 디바이스가 죽어도 서버가 능동적으로 알리지 않는다 — 하트비트 감시 크론+Discord 알림은 사용자 결정으로 제거됐다(2026-07-22, `docs/PROCESS.md` 참조). 재도입 시 과거 구현은 히스토리의 `feat(metrics)` 최초 커밋(`route/metrics/heartbeat.ts`·`checkHeartbeats`)을 참고한다.

## 관련 문서

- [../metrics-client-contract.md](../metrics-client-contract.md) — 클라이언트(machboard 에이전트·ESP32) 수집 계약(헤더·필드·제약·재시도·온라인 판정) 정본.
- [../reference/db-schema.md](../reference/db-schema.md) §metrics — `metrics_token` 테이블 + MongoDB 컬렉션 인벤토리.
- [../reference/api-endpoints.md](../reference/api-endpoints.md) §metrics — 전 라우트 평면 인벤토리.
- [../reference/env.md](../reference/env.md) — `MONGODB_URI`.
- [../admin-features.md](../admin-features.md) §5.5 Metrics Tokens(`/admin/metrics/tokens`) — 어드민 SSR 토큰 발급/폐기 화면.
- [../guidelines/add-domain.md](../guidelines/add-domain.md) — 신규 도메인 추가 절차(이 도메인이 하이브리드 저장소·graceful 비활성의 실례).
