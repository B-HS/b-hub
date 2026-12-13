# 메일 계정 순서 변경 — 사전 조사 노트

조사 일자 2026-12-13. 백엔드 `/Users/hyunseokbyun/development/b-hub`(브랜치 `feat/mail-account-order`), 프런트 `/Users/hyunseokbyun/development/mail`(브랜치 `feat/sharpening-redesign`). 구현은 하지 않았다. 줄 번호는 작업 트리 기준이다.

도구 제약 메모: 이 세션에는 Grep · Glob 도구가 없었다. 검색은 `git -C <repo> grep`(읽기 전용) 으로 대신했고, 디렉터리 목록은 `git ls-files` · `git show HEAD:<dir>` 를 썼다. 그래서 **미커밋 · 미추적 파일은 검색 범위에서 빠졌을 수 있다**(미확인 항목으로 표시).

---

## 1. 백엔드 절차 요약 (이 기능에 해당하는 단계만, 순서대로)

### 1.1 `docs/guidelines/db-schema-change.md` (스키마 변경)
1. `db/schema.ts` 의 `mailAccounts`(`db/schema.ts:389-419`)에 컬럼 추가. 관례: 물리 snake_case + TS camelCase, 기존 `calendar_group.sort_order`(`db/schema.ts:693`: `int('sort_order').notNull().default(0)`)와 `ai_prompts.sort_order`(`db/schema.ts:982`)가 선례다. 이 컬럼은 `sortOrder: int('sort_order').notNull().default(0)`.
2. `bun run db:generate` 로 DDL 확인(산출물 `drizzle/` 은 gitignored, 커밋 금지). not null + default 0 추가라 기존 행 백필 문제 없음(문서 91행: not-null 추가는 default 를 먼저 두라는 지침을 충족).
3. `bun run db:push`(인터랙티브, 실 DB 즉시 반영). 합의 문서(`docs/acknowledge/2026-12-13-mail-account-order.md:18`)상 **사용자가 실행**하고, 그 뒤 dev 병합.
4. 검증: `bunx tsc --noEmit`(타입 파생 변경), db:studio 확인.
5. 문서 갱신(트리거 표 `docs/guidelines/docs-maintenance.md:57`): `docs/reference/db-schema.md:133`(mail_accounts 행 컬럼 수 `(20)` -> `(21)` 및 `sort_order` 추가, 인덱스 변경 시 반영) + `docs/domains/mail.md:53`(데이터 모델 표). 어드민 노출 시 `docs/admin-features.md`(노출하지 않으면 불필요).
   - 인덱스: 정렬 키 `(user_id, sort_order, id)` 복합 인덱스는 선택 사항. 사용자당 최대 10개(`service/domain/mail/mail-account.ts:7`)라 기존 `idx_mail_accounts_user`(`db/schema.ts:418`)로 충분. 새 인덱스를 넣으면 이름은 `idx_mail_accounts_user_sort`(관례 `idx_<table>_<cols>`)로 하고 db-schema.md 인덱스 칸 갱신.

### 1.2 `docs/guidelines/add-endpoint.md` (엔드포인트 1개 추가, 아래 -> 위)
a. DTO: `dto/mail/account.ts` 에 순서 변경 요청 스키마 + `z.infer` 타입(접미사 규칙: 바디 `*UpdateSchema`/`*UpdateInput` 계열, 예: `mailAccountOrderSchema`, `MailAccountOrder`). 타입은 파일 하단 `export type` 으로 `z.infer` 유도(`dto/mail/account.ts:52-53` 가 선례).
b. service: `service/domain/mail/mail-account.ts` 의 `createMailAccountService` 에 `reorder` 메서드 추가, `MailAccountDb` 타입(`mail-account.ts:9-20`)에 `reorder(userId, orderedIds)` 같은 동작 단위 메서드 추가. Service 는 DB 를 모른다. "없음"은 null 반환 / 예외는 route 가 변환하는 것이 문서 원칙이지만, 이 파일은 이미 service 안에서 `createAppError('MAIL_ACCOUNT_NOT_FOUND')` 를 던지는 패턴(`mail-account.ts:30-34` `assertOwnership`)이므로 같은 파일 패턴을 따른다(문서 §6.2 vs 기존 코드 차이).
c. compose: `compose/mail.ts` 의 `mailAccountDb`(`compose/mail.ts:84-117`)에 Drizzle 구현. 다중 행 갱신은 `db.transaction(async (tx) => ...)`(선례 `compose/mail.ts:691`, `compose/calendar.ts:80`, `compose/ai.ts:116`).
d. route: `route/mail/account.ts` 에 `describeRoute` + `validator('json', ...)` + `withErrorHandling(withAuth({ getSession })(...))` + `successResponse`.
e. 배선: 같은 팩토리(`createMailAccountRoute`)에 메서드만 추가하므로 `route/index.ts:194-202` 는 **변경 없음**.
f. 에러코드: 새 코드가 필요하면 3파일(`lib/error-code.ts`, `lib/error-message.ts`, `lib/error.ts` STATUS_MAP). 기존 `MAIL_ACCOUNT_NOT_FOUND`(404) 재사용으로 충분할 수 있음(자세히는 4절).
g. 테스트: `tests/route/mail/account.test.ts`, `tests/service/domain/mail/mail-account.test.ts` 에 케이스 추가, 추가로 `tests/dto/mail/account.test.ts`, `tests/compose/mail.test.ts`(db 쪽).
h. 문서: `docs/reference/api-endpoints.md` 표 행 추가(mail 표 143-150행 근처) + 파일별 카운트 표 `route/mail/account.ts | 8`(429행 부근) -> 9 + 합계 **182**(455행) -> 183.

### 1.3 `docs/quality-assurance/endpoint-qa.md` (10항목)
1 zod validator(path param 은 `validator('param', mailAccountParamSchema)` 가 이미 쓰임 — endpoint-qa 문서는 "param 수동 검증" 이라 적었으나 이 라우트는 param 스키마 사용, 기존 코드가 정본) / 2 `withAuth` / 3 `withErrorHandling` 최바깥 / 4 `successResponse` / 5 `describeRoute` + `errorResponses([...])`가 실제 throw 코드와 일치 / 6 새 에러코드 3파일 / 7 rate limit 필요성 판단(mail 은 send·sync 2곳만 적용, 순서 저장은 가벼워 불필요로 판단 가능) / 8 4xx 는 `throw createAppError` 로(log-capture errorCode) / 9 route + service 테스트 / 10 api-endpoints.md 반영.
- 로컬 curl 검증 예: 인증 없이 호출 시 401 봉투(`docs/quality-assurance/endpoint-qa.md:121-127`).

### 1.4 `docs/guidelines/docs-maintenance.md` 트리거 표(57-62행) 적용 결과 — 갱신해야 하는 문서 전체 목록
| 코드 변경 | 갱신 문서 |
|---|---|
| `route/mail/account.ts` 엔드포인트 추가 | `docs/reference/api-endpoints.md`(표 행, 파일 카운트 8->9, 합계 182->183), `docs/domains/mail.md`(엔드포인트 표 71-78행 근처) |
| `db/schema.ts` | `docs/reference/db-schema.md:133`, `docs/domains/mail.md:53` |
| `lib/error*.ts`(새 코드를 추가하는 경우만) | `docs/reference/lib-utilities.md`(코드 수) + `docs/domains/mail.md` 에러 목록 |
| `service/domain/mail/*`, `compose/mail.ts`, `dto/mail/*` | `docs/domains/mail.md`(파일 맵 · 데이터 흐름 · 함정) |
| FE 소비자 계약에 영향 | `docs/reference/consumer-contracts.md`(1.3 절, 108-118행) — 신규 엔드포인트 행 추가, GET 응답 필드가 늘면 111행 갱신 |
| 문서 기준 블록 | 각 문서 상단 `> 기준:` 의 커밋/날짜 갱신(docs-maintenance §3·§6) |
- 기록 폴더: 결정은 `docs/acknowledge/YYYY-MM-DD-*.md`(이미 `2026-12-13-mail-account-order.md` 존재, 미커밋), 이력은 `docs/history/`, `docs/PROCESS.md` 체크리스트.
- 주의: 작업 트리에 미커밋 문서 변경 7건 + `docs/HANDOFF.md` 가 있다(git status). 같은 파일(`docs/PROCESS.md`, `docs/reference/db-schema.md`, `docs/deploy.md`, `docs/index.md` 등 수정 중)을 고쳐야 하면 먼저 분리 커밋(acknowledge 문서 23행).

---

## 2. 현재 계정 목록 정렬과 호출 경로

### 2.1 `compose/mail.ts` 에서 `mailAccounts` 를 조회하는 쿼리 전부
| 위치 | 용도 | 정렬 |
|---|---|---|
| `compose/mail.ts:84-87` `mailAccountDb.list` | **사용자별 계정 목록**: `db.select().from(schema.mailAccounts).where(eq(userId))` | **`orderBy` 없음** -> MySQL 은 PK 순서(사실상 id asc)지만 보장되지 않음. **변경 대상 1순위** |
| `compose/mail.ts:88-91` `getById` | id 로 1건 | 해당 없음 |
| `compose/mail.ts:110-116` `countByUser` | 개수(한도 검사) | 해당 없음 |
| `compose/mail.ts:166-173` `findMailAccountByEmail` | OAuth 콜백에서 (userId,email) 조회 | 해당 없음 |
| `compose/mail.ts:530-543`, `602-615`, `790-803` | 메시지 목록·검색·발신자 목록의 소유 확인 / `accountIds` 수집(`select id ... where userId`) | 정렬 없음, 결과는 `inArray` 용 집합이라 **순서 영향 없음** |
| `compose/mail.ts:769`, `784` | `innerJoin(mailAccounts)` 로 소유 검증 | 영향 없음 |
| `compose/mail.ts:385-404` | 동기화 락 UPDATE(`mailAccounts`) | 영향 없음 |
- 새 정렬 코드는 `compose/mail.ts:86` 한 곳: `.orderBy(asc(schema.mailAccounts.sortOrder), asc(schema.mailAccounts.id))`. 현재 import(`compose/mail.ts:1`)에 `asc` 가 없다(`and, desc, eq, gte, inArray, isNotNull, isNull, lt, lte, ne, or, sql`) -> `asc` 추가 필요.
- 선례: `compose/calendar.ts:88` `.orderBy(schema.calendarGroup.sortOrder)`, `compose/ai.ts:144`.

### 2.2 `list` 를 부르는 서비스 · 라우트 · 페이지
- 서비스: `service/domain/mail/mail-account.ts:36-38` `list = (userId) => deps.db.list(userId)`.
- API 라우트: `route/mail/account.ts:49-70` `GET /` -> `formatAccount` 매핑(`:67`).
- manage 페이지(사용자 셀프서비스, `page/manage/*`):
  - `page/manage/pages/mail-accounts.tsx:183`(계정 표) — `AccountRow = Awaited<ReturnType<MailAccountService['list']>>[number]`(`:20`)로 타입 유도. `rows` 순서가 곧 표 순서가 된다. 이 화면에 순서 UI 는 요구 범위 밖(서버 순서만 반영됨).
  - `page/manage/pages/mail-messages.tsx:466`(계정 필터 목록), `page/manage/pages/mail-sync.tsx:139`(동기화 대상 목록), `page/manage/pages/overview.tsx:73`(개수만 사용 `:80`).
- 어드민: `page/admin/db.ts:750-779` `listMailAccounts` — **전 사용자 대상**, `desc(createdAt)` + 페이지네이션(`:774`). 사용자별 순서 개념이 없으므로 **변경하지 않는다**. `page/admin/pages/mail.tsx`(25~66행)는 이 결과를 그대로 렌더.
- 그 밖: `compose/mail.ts:466`, `:868`, `:966` 는 다른 서비스(sync/message/draft)에 `accountService` 로 주입(그쪽은 `getById`/`getProvider`/`updateSyncStatus` 만 사용, `list` 아님). `index.ts:56`, `route/index.ts:197·207` 는 배선.
- `scripts/backfill-thread-id.ts` 가 `mail_accounts` 를 사용(docs/reference/db-schema.md:133 기재) — 정렬과 무관(미확인: 파일 내용은 안 읽음).

---

## 3. 계정 생성 경로와 insert 위치

생성 경로는 서비스 `create` **한 곳**으로 수렴한다.
1. 수동 IMAP/프리셋: `route/mail/account.ts:95-113` `POST /` -> `deps.mailAccountService.create(user.id, body)`(`:109`).
2. manage 폼: `page/manage/pages/mail-accounts.tsx:187-213` `POST /` -> `mailAccountService.create(user.id, parsed.data)`(`:208`).
3. Gmail OAuth 콜백: `route/mail/account.ts:191-221` -> `mailOAuthConnect.handleCallback`(`:210`) -> `service/domain/mail/mail-oauth-connect.ts:154-158` `deps.createMailAccount(...)` -> `compose/mail.ts:174-176` `createMailAccount: (userId, input) => mailAccountService.create(userId, input)`. 기존 이메일이면 새로 만들지 않고 `betterAuthAccountId` 만 갱신(`mail-oauth-connect.ts:142-152`) -> 순서 변화 없음.
4. 프런트 Gmail 연결 카드가 `POST /mail/accounts` 로 `{provider:'gmail', email, betterAuthAccountId}` 를 보내는 경로(`docs/reference/consumer-contracts.md:112`)도 같은 서비스 `create`.

insert 코드 위치:
- 서비스: `service/domain/mail/mail-account.ts:74-88` `deps.db.insert({ userId, provider, ..., betterAuthAccountId })` — 여기에 `sortOrder` 가 없다.
- DB 구현: `compose/mail.ts:92-100` `insert` — `db.insert(schema.mailAccounts).values(data).$returningId()`, 중복 키면 `null`(`isDuplicateKeyError`).

새 계정을 맨 뒤로 넣으려면 고칠 곳:
- 방법 A(권장): `compose/mail.ts:92` `insert` 안에서 `sortOrder` 를 `COALESCE(MAX(sort_order),-1)+1`(사용자 기준)로 계산해 넣기. 단 서비스가 `countByUser`(`mail-account.ts:61`)를 이미 부르므로 **서비스에서 `sortOrder: count` 를 넘기는 방법 B** 도 가능하다. 그러나 B 는 중간 삭제 후(예: sort 0,1,2 에서 1 삭제 -> count=2 -> 새 계정 sort 2 가 기존 2 와 동률) 동률이 생겨 `id asc` 타이브레이크에 의존하게 된다(동률이어도 새 계정 id 가 가장 크므로 맨 뒤라는 결과는 유지되나, 이후 reorder 가 전 행을 0..n-1 로 재번호하므로 무해). A 는 MAX 기반이라 더 안전하다.
- 서비스 `NewMailAccount` 타입은 `$inferInsert`(`db/schema.ts:676`)라 `sortOrder` 가 default 0 이 있는 optional 필드로 자동 포함된다 -> 기존 테스트의 `insert` mock 호출 인자 단언(`tests/service/domain/mail/mail-account.test.ts:133-157`)은 `credentials`/`signature` 개별 필드만 보므로 안 깨진다.
- 경쟁 상태: 두 계정이 동시에 생성되면 동일 `sort_order` 가 나올 수 있음 -> `id asc` 타이브레이크로 흡수(결정적). 별도 락 불필요.
- 레이스 주의: 정렬 값이 모두 0 인 기존 사용자가 처음 reorder 하면 전 행이 0..n-1 로 재번호된다. 새 계정의 `max+1` 은 그 이후 일관.

---

## 4. 기존 패턴 추적 — `PATCH /api/mail/accounts/:accountId` 를 따라가기

| 계층 | 위치 | 내용 |
|---|---|---|
| DTO 요청 | `dto/mail/account.ts:29-33` | `mailAccountUpdateSchema = z.object({ displayName, signature, isActive })`. 이름 규칙 `mail<Resource><Verb>Schema`, 타입 `MailAccountUpdate`(`:53`)는 `z.infer`. |
| DTO param | `dto/mail/account.ts:48-50` | `mailAccountParamSchema = z.object({ accountId: z.coerce.number().int().positive() })` |
| DTO 응답 | `dto/mail/account.ts:35-46` | `mailAccountResponseSchema`(OpenAPI resolver 용) |
| 라우트 | `route/mail/account.ts:115-135` | `route.patch('/:accountId', describeRoute({tags:['Mail'], summary, responses:{200:{description}, ...errorResponses(['UNAUTHORIZED','MAIL_ACCOUNT_NOT_FOUND'])}}), validator('param', ...), validator('json', ...), withErrorHandling(withAuth({getSession})(async (c, user) => {...})))` |
| 검증값 꺼내기 | `route/mail/account.ts:129-130` | `c.req.valid('param' as never) as z.infer<typeof mailAccountParamSchema>` |
| 응답 | `route/mail/account.ts:132` | `c.json(successResponse({ updated: true }))` (`lib/api-response.ts`) |
| 라우트 deps | `route/mail/account.ts:15-20` | `{ mailAccountService, getSession: Parameters<typeof withAuth>[0]['getSession'], mailOAuthConnect?, baseUrl? }` |
| 라우트 팩토리 | `route/mail/account.ts:46-47` | `createMailAccountRoute`, `new Hono<AuthContext>()` |
| 서비스 | `service/domain/mail/mail-account.ts:94-101` | `update`: `assertOwnership`(`:30-34`) -> 필드별 조립 -> `deps.db.update`. 소유가 아니면 `MAIL_ACCOUNT_NOT_FOUND` throw(서비스가 직접 throw 하는 예외적 패턴). |
| ServiceDb 타입 | `service/domain/mail/mail-account.ts:9-20` | `type MailAccountDb = { list, getById, insert, update, remove, countByUser }`. 서비스 타입은 `ReturnType<typeof createMailAccountService>`(`:132`). |
| compose 구현 | `compose/mail.ts:101-106` | `update`: `db.update(schema.mailAccounts).set(data).where(eq(id))`. `data` 타입은 `Partial<Pick<MailAccount, ...>>`. |
| 에러 3파일 | `lib/error-code.ts:37-38,56` / `lib/error-message.ts:39-40,58` / `lib/error.ts:47-48,63` | 현재 mail account 코드: `MAIL_ACCOUNT_NOT_FOUND`(404), `MAIL_ACCOUNT_LIMIT_EXCEEDED`(400), `MAIL_ACCOUNT_ALREADY_EXISTS`(409). |
| 인증 HOF | `lib/with-auth.ts:10-14` | `withAuth({getSession})(handler)` -> `handler(c, session.user)`. 세션 없으면 `UNAUTHORIZED`. 합성 순서는 바깥 `withErrorHandling`. |

테스트 패턴:
- route: `tests/route/mail/account.test.ts` — `new Hono()` 에 `createMailAccountRoute(deps)` 마운트(`:34-38`), deps 는 서비스 메서드별 `mock(() => Promise.resolve(...))` + `getSession` mock(`:19-32`), `app.request('/mail/accounts/1', {method:'PATCH', headers:{'Content-Type':'application/json'}, body: JSON.stringify(...)})`(`:115-123`), 401 은 `deps.getSession = mock(() => Promise.resolve(null))`(`:51-57`), 에러는 `mock(() => Promise.reject(createAppError('MAIL_ACCOUNT_ALREADY_EXISTS')))`(`:87-101`), 호출 인자 단언 `toHaveBeenCalledWith(1, 'user-1', expect.objectContaining(...))`(`:133`). **mock 서비스 객체에 `reorder` 키를 추가하지 않으면 새 라우트 테스트에서 undefined 호출**이 된다(`createMockDeps` 수정 필요).
- service: `tests/service/domain/mail/mail-account.test.ts` — `createMockDb()`(`:28-35`)에 새 `reorder` mock 추가 필수(타입이 `ReturnType<typeof createMockDb>` 로 고정되어 `createDeps` 의 캐스트가 깨질 수 있음), `mockAccount(overrides)`(`:4-26`)는 `userId: 'user-1'`, 소유 검증 케이스는 `service.xxx(1, 'user-2')` + `rejects.toMatchObject({code:'MAIL_ACCOUNT_NOT_FOUND'})`(`:102-108,269-275`).
- compose: `tests/compose/mail.test.ts` — `drizzle-orm/mysql-proxy` 로 SQL 문자열을 가로채는 기록 방식(`createRecordingCompose` `:12-35`, `createDuplicateInsertCompose` `:67-85`). SQL 접두어로 단언(`sql.startsWith('insert into \`mail_accounts\`')` `:70`, `'update \`mail_accounts\`'` `:502`). 트랜잭션은 이 mock 드라이버에서 `begin`/`commit` 문장이 기록될 수 있음 — `moveMessages` 테스트(`:386-`)가 선례이므로 구현 시 그 테스트의 트랜잭션 처리 방식을 참고(**미확인**: mysql-proxy 에서 `db.transaction` 이 어떤 SQL 을 보내는지는 읽지 않음).
- dto: `tests/dto/mail/account.test.ts` — `schema.parse(...)`, `toThrow()` 패턴, param 스키마 `'1' -> 1`, `'abc'/'0'/'-5'/'1.5'` 실패(`:179-200`).

설계 메모(요청 스키마): `z.object({ accountIds: z.array(z.number().int().positive()).min(1).max(10) })` + 중복 금지 `refine`(10 은 `MAX_ACCOUNTS_PER_USER`, `mail-account.ts:7`). 서비스는 `list(userId)` 로 사용자의 전체 id 집합을 얻어 입력이 **집합과 정확히 일치**하는지 검증해야 한다(타 사용자 id 주입 방지, 누락 id 방지). 불일치 시 코드 선택: 재사용(`MAIL_ACCOUNT_NOT_FOUND` 404 또는 `VALIDATION_ERROR` 400). 새 코드를 만들면 3파일 + `docs/reference/lib-utilities.md` 코드 수 갱신이 필요하다.

---

## 5. 라우트 경로 충돌

- 현재 등록 순서(`route/mail/account.ts`): `GET /`(49), `GET /:accountId`(72), `POST /`(95), `PATCH /:accountId`(115), `DELETE /:accountId`(137), `POST /:accountId/test`(157), `GET /connect/google`(177), `GET /connect/google/callback`(191).
- `/:accountId` 는 **한 세그먼트**를 모두 받으므로 같은 메서드의 정적 한 세그먼트(`/order`)와 충돌한다. Hono 는 등록 순서대로 첫 매치가 응답하며, `validator('param', mailAccountParamSchema)`(`z.coerce.number().int().positive()`)는 `"order"` 를 NaN 으로 보고 **400 을 반환**한다. 따라서:
  - `PATCH /accounts/order` 를 `PATCH /:accountId`(115행) **뒤**에 등록하면 새 엔드포인트가 도달 불가(400). **앞**에 등록해야 한다.
  - **`PUT /accounts/order`**(또는 `PUT /accounts/order` 대신 `POST /accounts/order`는 충돌 — `POST /` 와는 다르지만 `POST /:accountId/test` 와는 세그먼트 수가 달라 무충돌)를 쓰면 같은 메서드의 `/:accountId` 가 없어(`PUT` 은 이 파일에 라우트 없음) 충돌 자체가 없다. 정적 경로(`/connect/google`)가 `GET /:accountId` 와 충돌하지 않는 이유는 세그먼트 수가 달라서다(2 세그먼트 vs 1 세그먼트).
  - 가장 안전한 선택: **`PUT /api/mail/accounts/order`**(전체 순서 교체 의미에도 맞음). 그래도 등록 위치는 `/:accountId` 계열보다 앞에 두는 것을 권장.
- accountId 파라미터 검증: `dto/mail/account.ts:48-50` `mailAccountParamSchema`, 라우트에서 `validator('param', ...)`(`route/mail/account.ts:85,125,147,167`). 정의되지 않은/잘못된 값은 hono-openapi validator 가 400 으로 응답하고 `VALIDATION_ERROR` 를 응답 선언에 넣는 관례(endpoint-qa §1)는 이 파일에서는 `errorResponses` 에 `VALIDATION_ERROR` 를 안 넣는다(GET/PATCH 선언 참고) — 새 라우트는 선언 일치 원칙(endpoint-qa:71)상 `VALIDATION_ERROR` 를 포함하는 편이 정확.
- `route/index.ts:194-202` 마운트 접두사 `/mail/accounts`.
- 테스트(`tests/route/mail/account.test.ts`)는 Hono 에 직접 마운트하므로 등록 순서 이슈가 그대로 재현된다 -> 순서 충돌 회귀 테스트(PUT/PATCH `/mail/accounts/order` 가 200)를 넣을 것.

---

## 6. 계정 응답(`formatAccount`)과 소비자

- 필드(`route/mail/account.ts:22-44`): `id, provider, email, displayName, signature, isActive, lastSyncAt(ISO|null), lastSyncStatus, createdAt, updatedAt` (10개). `sortOrder` 는 **포함되지 않는다**. 입력 타입은 DB 행의 부분집합이라 `list` 결과(전 컬럼 포함)를 그대로 넘겨도 컴파일된다.
- OpenAPI 응답 스키마 `mailAccountResponseSchema`(`dto/mail/account.ts:35-46`)도 같은 10 필드.
- 계약 불변 원칙(합의 문서 `:17`): 서버가 정렬만 하고 `sortOrder` 를 응답에 안 넣으면 **응답 계약 변경 없음**. 프런트는 배열 순서로 순서를 안다. `sortOrder` 를 응답에 추가하는 것은 "필드 추가"라 호환적이지만 선택 사항(필수 아님). 추가한다면 `formatAccount`, `mailAccountResponseSchema`, `docs/reference/consumer-contracts.md:111` 의 "exactly {…}" 문구를 함께 고쳐야 한다.
- 소비자(`docs/reference/consumer-contracts.md`):
  - mail 프런트 `entities/account/queries.ts:17-23` — `GET /api/mail/accounts` -> `data[]` 를 `MailAccount` 로 사용(111행). **순서 의존**: `app/[locale]/mail/page.tsx:81` `accounts[0]`.
  - PATCH 응답 `{updated:true}`(113행), POST 응답 `{id}`(112행), DELETE `{deleted:true}`(114행) — 변경 없음.
  - 그 밖 소비자(Calendar 등)는 mail accounts 를 쓰지 않음(1.3 절은 mail FE 전용). 미확인: 다른 레포(예: ESP32, dashboard) 가 `/api/mail/accounts` 를 쓰는지 — consumer-contracts.md 의 전체 목록 상 mail 만 사용으로 기재되어 있음.
  - `docs/reference/consumer-contracts.md:118` 는 `GET /:accountId` 를 소비자가 안 쓴다고 기록.

---

## 7. 여러 행 `sort_order` 를 한 트랜잭션에서 갱신하는 기존 코드

- 같은 일을 하는 코드는 **없다**. `sort_order` 컬럼은 `calendar_group`(`db/schema.ts:693`), `ai_prompts`(`db/schema.ts:982`)에 있지만, 둘 다 개별 행 갱신/생성 시 값을 받을 뿐 **일괄 재정렬 로직이 없다**: `service/domain/calendar/calendar.ts:432-437`(생성 시 `data.sortOrder ?? 0`), `:443`(부분 수정), `service/domain/ai/ai-prompt.ts:64`.
- 트랜잭션 선례(참고용): `compose/calendar.ts:79-85`(`deleteEventWithTombstone`: insert + delete + update 3개), `compose/ai.ts:116-129`(`replaceForProvider`: delete 후 insert), `compose/mail.ts:691-`(`moveMessages`: 루프 안에서 `tx.delete`/`tx.update`), `compose/blog.ts:103,125,149,369`, `compose/ai.ts:300`.
- 구현 형태 제안: `db.transaction(async (tx) => { for (const [index, id] of orderedIds.entries()) await tx.update(schema.mailAccounts).set({ sortOrder: index }).where(and(eq(schema.mailAccounts.id, id), eq(schema.mailAccounts.userId, userId))) })`. 사용자당 최대 10개라 루프 UPDATE 로 충분(`CASE WHEN` 일괄 UPDATE 는 레포에 선례 없음 — 검색으로 `CASE WHEN` 사용처 미확인).
- 주의: `updatedAt` 에 `.$onUpdate(() => new Date())`(`db/schema.ts:413-416`)가 걸려 있어 **reorder 가 모든 계정의 `updated_at` 을 갱신**한다. 소비자가 `updatedAt` 으로 무엇을 하지 않는지 확인 필요(프런트 grep 결과 `updatedAt` 소비는 이번 조사에서 확인하지 못함 — 미확인). 동기화 락(`lastSyncAt`/`lastSyncStatus`)은 건드리지 않으므로 무관. 값이 같은 행의 갱신(순서가 안 바뀐 행)도 `$onUpdate` 는 `SET` 값이 달라지지 않아도 `updated_at` 을 새 시각으로 설정한다 — 바뀐 행만 갱신하도록 하면 영향이 줄어든다.

---

## 8. 프런트 — 계정 목록을 그리는 곳과 순서의 출처

모든 곳이 `useAccounts()`(`entities/account/queries.ts:17-23`, 쿼리키 `['accounts']`, `select: res => res.data`) 배열 순서를 그대로 쓴다. 클라이언트 정렬은 없다.

| 위치 | 순서 사용 방식 |
|---|---|
| `widgets/sidebar/sidebar.tsx:31-44` | `useAccounts()` -> `<AccountTreeNav accounts={accounts}>`. `accountIds = accounts.map(id)`(`:32`) -> `useAllAccountsFolders(accountIds)`(`:33`). |
| `features/sidebar/account-tree-nav.tsx:130` | `accounts.map(...)` 로 사이드바 트리 렌더(Collapsible 항목). 접힘 상태 `openState`(`:60`)는 `Record<number, boolean>`(id 키, 순서 무관). |
| `widgets/header/mail-header.tsx:176-196` | 계정 스위처 `DropdownMenuRadioGroup` 의 `accounts.map`. props `accounts` 는 `app/[locale]/mail/page.tsx:317` 에서 내려줌. 선택된 계정 표시는 `find`(`:106`). |
| `widgets/account-settings/account-list.tsx:127` | 설정 화면 계정 카드 `accounts.map`. props 는 `widgets/account-settings/account-manager.tsx:22,131` 의 `useAccounts()`. |
| `features/compose/compose-form.tsx:116-125` | 작성 화면 발신 계정 `Select` 의 `accounts.map`; `accounts` prop 은 `widgets/compose/compose-dialog.tsx:28,84` 의 `useAccounts()`. `defaultAccountId` 가 초기 선택(`compose-form.tsx:59`). |
| `app/[locale]/mail/page.tsx:115,122` | `accountIds = accounts.map(...)`(전체 폴더 조회), `handleSyncAll` 의 `Promise.allSettled(accounts.map(...))`(병렬 — 순서는 영향 거의 없음). |
| `widgets/reply/reply-section.tsx:112,123` | `accounts.map(email)` 로 "내 주소 집합", `find` 로 답장 계정 — 순서 무관. |
| `features/account-management/gmail-connect-card.tsx:23,35` | `some(provider==='gmail')` — 순서 무관. |
| `widgets/compose/compose-dialog.tsx:36` | `find(defaultAccountId)` — 순서 무관. |

**`accounts[0]` 을 기본 계정으로 쓰는 곳(순서가 바뀌면 기본 계정이 바뀐다):**
- `app/[locale]/mail/page.tsx:81` `effectiveAccountId = selectedAccountId ?? accounts[0]?.id` — **유일한 곳**. `selectedAccountId` 가 URL `?accountId` 로 정해지지 않은 첫 진입 시 선택 계정(= 폴더 조회 `useFolders(effectiveAccountId)` `:83`, 목록 `listParams` `:160-162`, 작성 기본 `defaultAccountId` `:438`, 히스토리컬 동기화 `:85`, `needsSync` `:87`)이 결정된다.
- 사용자가 맨 위 계정을 바꾸면 URL 에 `accountId` 가 없는 진입(예: `/mail`)에서 열리는 기본 계정도 바뀐다. 이는 **기능 의도(첫 계정 = 기본)** 로 문서화해야 한다.
- `useAllAccountsFolders`(`entities/folder/queries.ts:21-40`)는 `queryKey: folderKeys.all(accountId)`(계정 id 별)이고 `combine` 에서 `accountIds[i]` 와 `results[i]` 를 **인덱스로 매핑**한다. 순서가 바뀌어도 쿼리 키는 계정 id 별이라 **캐시 적중, 재로딩 없음**(배열 순서만 바뀜). 다만 `useQueries` 는 `queries` 배열 순서에 의존하므로 순서 변경 중 렌더에서 `accountIds` 와 `results` 가 항상 같은 렌더에서 계산되므로 어긋나지 않는다. `isLoading`(`sidebar.tsx:53` `isAccountsLoading || isFoldersLoading`)은 새로 생긴 키가 없으므로 순서 변경만으로는 스켈레톤 플래시가 없다(새 계정 추가 때만 발생).
- 낙관적 갱신 시 `['accounts']` 캐시의 배열을 재배열하면 위 모든 소비자가 자동으로 새 순서를 반영한다.

테스트가 순서에 의존하는 곳(미확인 범위): `tests/app/mail-page.test.tsx`, `tests/widgets/header/mail-header.test.tsx` 가 `accounts[0]` 기본값이나 스위처 순서를 단언하는지는 읽지 않았다 — 구현 시 확인.

---

## 9. `entities/account/queries.ts` 패턴과 낙관적 갱신 선례

`entities/account/queries.ts`(75줄) 패턴:
- `'use client'`, `accountKeys = { all: ['accounts'] as const, detail: (id) => ['accounts', id] as const }`(`:12-15`).
- 쿼리 훅 `useAccounts`(`:17-23`): `queryFn: () => apiFetch<ApiResponse<MailAccount[]>>('/mail/accounts')`, `select: res => res.data`.
- 변경 훅 `useCreateAccount/useUpdateAccount/useDeleteAccount`(`:25-64`)은 **`onSuccess` 에서 `invalidateQueries({ queryKey: accountKeys.all })` 만** 한다(낙관적 갱신 없음). `useTestAccount`(`:66-74`)는 무효화 없음.
- `apiFetch`(`shared/lib/api.ts:32-43`): `${NEXT_PUBLIC_API_BASE_URL}/api${path}`, `credentials:'include'`, 30초 타임아웃, `Content-Type: application/json`, 응답 `success` 아니면 `ApiRequestError(code,message,status)` throw(`:21-30`). `PUT` 도 `options.method` 로 그대로 보낼 수 있음. 
- 주의: `useAccounts` 의 쿼리 데이터는 **봉투 전체**(`ApiResponse<MailAccount[]>`, `{success, data}`)이고 `select` 로 `data` 만 뽑는다. 낙관적 갱신에서 `setQueryData(accountKeys.all, ...)` 할 때 **캐시 형태는 `{success:true, data:[...]}`** 임을 지켜야 한다(`mutations.ts` 의 폴더 캐시 처리 `old.data.map` 이 같은 형태, `entities/message/mutations.ts:80-89`).

`entities/message/mutations.ts` 의 낙관적 갱신 패턴(예: `useMarkRead` `:160-182`):
- `onMutate: async (vars) => { await queryClient.cancelQueries({ queryKey }); const snapshot = snapshotMessageCaches(queryClient) /* getQueriesData */; <캐시 패치 setQueriesData/setQueryData>; return snapshot }`.
- `onError: (_err, _vars, snapshot) => restoreMessageCaches(queryClient, snapshot)`(`:155-158` 스냅샷을 `setQueryData` 로 복원).
- `onSuccess: () => { queryClient.invalidateQueries({ queryKey, refetchType: 'none' }); ... }` — **`onSettled` 는 이 파일에서 쓰지 않는다.** 즉 서버 재조회 없이 stale 표시만 한다(`refetchType:'none'`).
- 순서 변경 mutation 은 같은 모양으로 `onMutate`(cancelQueries -> `getQueryData` 스냅샷 -> `setQueryData` 재배열) / `onError`(복원 + toast) / `onSettled` 또는 `onSuccess`(`invalidateQueries({queryKey: accountKeys.all})`)로 쓰는 것이 일관된다. 권장: 순서 결과는 서버 상태가 정본이므로 **성공/실패 모두 최종 재조회**(`onSettled` 에서 invalidate)가 안전 — 다만 이 레포의 낙관적 선례는 `onSuccess` + `refetchType:'none'` 이므로 어느 쪽을 택할지는 결정 사항(순서는 재조회 비용이 작아 `onSettled` invalidate 권장).
- 동시성: 드래그를 연속으로 하면 요청이 겹칠 수 있음 -> 요청 직렬화 또는 `cancelQueries` + 마지막 요청 우선 처리를 고려.
- 규칙: 쿼리 키는 `accountKeys` 중앙 관리(`entities/account/queries.ts:12`) 사용(llm-rules query.md). React Compiler 환경이라 `useCallback/useMemo` 쓰지 않음(`next.config.ts:32` `reactCompiler: true`).

---

## 10. 관련 테스트와 mock 방식 (프런트)

- 러너: `bun test`, `bunfig.toml` 의 `preload = ["./tests/setup.ts"]`, `environment = "happy-dom"`.
- `tests/setup.ts`: happy-dom 등록(`:3-5`), `afterEach(cleanup)`, `@testing-library/jest-dom`, 실제 모듈 사전 로드 후 `globalThis.__realModules` 에 보관(`:18-44`, `@entities/account/queries` 포함 `:21,37`). 일부 테스트는 `mock.module` 로 모듈을 가짜로 바꾸기 때문에 **원본 모듈을 `__realModules` 로 되살려** 쓴다(`tests/entities/account/queries.test.tsx:5-7`). 새 훅(`useReorderAccounts` 등)을 `entities/account/queries.ts` 에 추가하면 `__realModules` 에도 자동 포함(스프레드 `{..._acct}`).
- 훅 테스트: `tests/entities/account/queries.test.tsx` — `spyOn(globalThis, 'fetch')` + `mockFetch.mockResolvedValueOnce(new Response(JSON.stringify({success:true,data}), {status:200, headers:{'Content-Type':'application/json'}}))`(`:9-35`), `renderHook(() => useAccounts(), { wrapper: createWrapper() })`, `waitFor(() => expect(result.current.isSuccess).toBe(true))`. 현재 파일은 `useAccounts/useCreateAccount/useDeleteAccount/useTestAccount` 만 import(`useUpdateAccount` 테스트는 없음).
- `tests/helpers.tsx`: `createWrapper()`(NextIntl + QueryClientProvider, retry:false, gcTime:0 `:7-31`), `IntlWrapper`, `createMockAccount`(`:75-88` — **`signature` 필드 없음, 기본 `id:1`**), `createMockFolder` 등. 순서 테스트 시 `createMockAccount({id:..})` 다수 사용.
- `tests/widgets/account-settings/account-list.test.tsx`: `render(<IntlWrapper><AccountList {...baseProps()} /></IntlWrapper>)`(`:28-33`), `baseProps` 가 `AccountList` 의 **모든 props 를 나열**(`:6-26`) -> `AccountList` 에 `onReorder` 같은 필수 prop 을 추가하면 `baseProps` 와 `account-manager` 테스트를 함께 고쳐야 한다(Parameters<typeof AccountList>[0] 타입 때문에 필수 prop 은 타입 에러 유발). `tests/widgets/account-settings/account-manager.test.tsx` 도 있음(내용 미확인).
- 사이드바 관련 테스트: **`features/sidebar/*`, `widgets/sidebar/*` 전용 테스트 파일이 없다**(`git ls-files` 의 tests 목록에 없음). 사이드바는 `tests/app/mail-page.test.tsx`, `tests/widgets/header/mail-header*.test.tsx` 에서 간접적으로만 다뤄질 수 있음(미확인). 순서 UI 를 사이드바에 넣으면 신규 테스트가 필요.
- 드래그 앤 드롭 테스트: happy-dom 에는 PointerEvent 기반 센서(dnd-kit PointerSensor)가 제대로 동작한다는 보장이 없고(미확인), dnd-kit 은 `KeyboardSensor` 로 키보드 시나리오(Space -> Arrow -> Space)를 테스트하는 편이 현실적. HTML5 DnD 는 happy-dom 에서 `dataTransfer` 지원이 제한적(미확인) -> 위·아래 이동 버튼 방식은 `fireEvent.click` 만으로 테스트 가능.
- `tests/shared/lib/use-long-press.test.ts` 존재 — `useLongPress` 는 현재 `features/list/list-item.tsx:101` 에서만 사용(사이드바 계정 항목에는 길게 누르기 핸들러 **없음**; 우클릭 컨텍스트 메뉴만 `features/sidebar/account-context-menu.tsx`). 즉 사이드바 계정 항목의 현재 제스처는 (1) 클릭 = Collapsible 토글(`account-tree-nav.tsx:141,149`), (2) 우클릭 = ContextMenu(`:143-170`, Radix ContextMenu 는 터치에서 길게 누르기로 열림 — Radix 구현의 동작이며 이 레포 코드가 아니라 라이브러리 동작, 확인은 미실시), (3) 하위 액션 버튼(동기화 `:188-197`, 에러 `:174-186`).

---

## 11. 드래그 정렬 구현 방식 비교

확인한 사실(npm 레지스트리 `registry.npmjs.org`, 2026-12-13 조회):
| 패키지 | 최신 버전 | peerDependencies | 비고 |
|---|---|---|---|
| `@dnd-kit/core` | 6.3.1 | `react >=16.8.0`, `react-dom >=16.8.0` | 압축 해제 크기 1,066,148 B(unpacked, gzip 아님). dependencies: tslib, `@dnd-kit/utilities` ^3.2.2, `@dnd-kit/accessibility` ^3.1.1 |
| `@dnd-kit/sortable` | 10.0.0 | `react >=16.8.0`, `@dnd-kit/core ^6.3.0` | unpacked 234,022 B |
| `@dnd-kit/react`(신규 API) | 0.5.4 | `react ^18.0.0 || ^19.0.0`, `react-dom ^18.0.0 || ^19.0.0` | deps: `@dnd-kit/dom`, `@dnd-kit/state`, `@dnd-kit/abstract` ^0.5.4. unpacked 244,958 B(이 패키지만의 크기; dom/state/abstract 별도). **0.x(프리 1.0)** 라 API 변동 가능. |
- 웹 검색 결과: 신규 `@dnd-kit/react` 가 React 19 를 공식 지원한다고 문서에 명시. 클래식(`core`/`sortable`)은 peer 가 `>=16.8.0` 이라 설치는 막히지 않으나 **React 19 에 대한 공식 문구는 못 찾았다**(검색에서 "미확인"). 클래식 쪽 이슈(React 19 StrictMode 등)는 직접 검증하지 않았다 -> **미확인**.
- 이 프로젝트: React 19.2.7 + React Compiler(`babel-plugin-react-compiler ^1.0.0`, `next.config.ts:32`), Next 16.4.6, 이미 `radix-ui`, `@base-ui/react`, `vaul`, `react-resizable-panels`, `@tanstack/react-virtual` 사용. dnd-kit 관련 패키지는 `package.json` 에 **없음**.
- React Compiler 호환: dnd-kit 훅이 반환하는 `setNodeRef`, `transform`, `listeners` 등을 렌더 중 읽고 ref 콜백에 넘기는 일반 패턴이라 컴파일러가 기본적으로 처리하지만, **dnd-kit 이 컴파일러 규칙(렌더 중 ref 접근/뮤테이션)을 위반하는지는 확인하지 못했다**(미확인). 컴파일러가 컴포넌트를 건너뛰면(bail-out) 동작은 그대로이고 최적화만 빠진다.

### (a) `@dnd-kit/core` + `@dnd-kit/sortable`
- 터치: `PointerSensor`(+ `activationConstraint: { delay, tolerance }` 또는 `distance`)와 `TouchSensor`(delay 기반 활성화)를 지원. `touch-action: none` 이 핸들에 필요 — 전체 행에 걸면 스크롤을 막으므로 **전용 드래그 핸들 아이콘**에만 listeners 를 붙이는 설계가 일반적.
- 키보드: `KeyboardSensor` + `sortableKeyboardCoordinates` 로 Space/Enter 로 집고 방향키로 이동, 스크린리더 안내(`@dnd-kit/accessibility`) 내장 -> **접근성이 가장 좋다**.
- 번들: core 와 sortable 의 unpacked 합이 ~1.3 MB 이나 실제 번들 크기는 tree-shaking 후 gzip 기준이 훨씬 작음(수치 미확인 — bundlephobia 등 미조회).
- 사이드바 제스처 충돌:
  - 사이드바 항목 `SidebarMenuButton`(`CollapsibleTrigger asChild`)의 클릭 = 접힘 토글. `PointerSensor` 는 `distance`(예: 5~8px) 활성화 제약을 쓰면 짧은 클릭은 드래그로 시작되지 않아 토글과 공존 가능. 단 **핸들 방식이면 충돌이 가장 적다**(핸들 외 영역은 기존 제스처 그대로).
  - 우클릭 `ContextMenu`: 드래그는 마우스 왼쪽 버튼(primary)만 시작하므로 충돌 낮음. 터치의 "길게 누르기 = 컨텍스트 메뉴"(Radix) 와 `TouchSensor` 의 `delay` 활성화가 **같은 길게 누르기 제스처라 충돌**한다 -> 행 전체가 아니라 핸들에만 센서를 붙이거나, 터치에서는 핸들 외 영역 길게 누르기를 메뉴에 남겨두는 구조가 안전.
  - 접힘(Collapsible) 영역 안에 폴더 하위 항목이 있어 드래그 중 항목 높이가 달라짐 — 드래그 시작 시 모든 계정을 접거나(`openState` 일시 덮어쓰기), 계정 헤더만 `DragOverlay` 로 보여주는 처리가 필요.
  - 사이드바는 `collapsible='icon'`(`widgets/sidebar/sidebar.tsx:40`)이고 `VirtualScroll`(`shared/ui/virtual-scroll.tsx`) 래퍼가 `scrollRef` 를 가짐 -> 드래그 중 자동 스크롤/`modifiers: restrictToVerticalAxis` 필요(`@dnd-kit/modifiers` 는 추가 패키지). 아이콘 모드에서는 순서 변경 UI 숨김 필요.
  - 설정 카드 목록(`account-list.tsx`)은 일반 세로 리스트라 가장 간단.
- 단점: 패키지 3~4개 추가, SSR 에서 `aria-describedby` id 불일치(hydration 경고) 가능성이 알려져 있어 `DndContext` 에 `id` 부여가 관례(미검증 일반 지식, 확인은 못 함).

### (b) 네이티브 HTML5 Drag and Drop + 위/아래 이동 버튼
- 의존성 추가 없음. 위/아래 버튼만으로도 **키보드·터치 접근성이 완전히 확보**된다(버튼 = 포커스 가능, `aria-label` 로 "위로 이동"). 이 레포는 이미 `shared/ui/button`, `@hugeicons` 아이콘(`ArrowUp01Icon`/`ArrowDown01Icon` 이름은 아이콘 패키지 목록에서 확인하지 않음 — 미확인; `ArrowDown01Icon` 은 `account-tree-nav.tsx:25` 에서 import 되어 존재).
- HTML5 DnD 자체: 데스크톱 마우스에서는 동작하지만 **모바일 터치에서 `draggable` 이벤트가 사실상 동작하지 않거나 브라우저별 편차가 크다**(iOS Safari 는 최근에 일부 지원되나 길게 누르기 필요). 따라서 터치 대응은 이동 버튼에 의존해야 한다. 키보드 접근성은 버튼으로만 가능.
- React 19/Compiler: 표준 DOM 이벤트 핸들러(`onDragStart/onDragOver/onDrop`)라 충돌 없음. 단 드래그 중 상태(`draggingId`, `overId`)를 `useState` 로 관리.
- 번들: 0.
- 사이드바 제스처 충돌: HTML5 DnD 는 `mousedown` 후 이동 시 브라우저가 `dragstart` 를 발생시키므로 클릭(접힘 토글)은 이동 없는 클릭에서만 발생해 **공존**한다. 우클릭은 `contextmenu` 이벤트로 별개. 터치 길게 누르기와는 `draggable` 로 인해 모바일 브라우저의 기본 길게 누르기(텍스트 선택/링크 미리보기)와 충돌할 수 있음. 사이드바에서는 드래그 대신 **항목 우클릭 메뉴/설정 화면의 위·아래 버튼** 중심으로 구성하는 편이 안전.
- 단점: 드래그 중 시각 피드백(자리 표시) 직접 구현, 접힘 영역(Collapsible) 하위 항목 때문에 행 높이가 가변, 자동 스크롤 직접 구현.

### 이미 있는 패키지로 가능한 방법
- `package.json` 에 정렬/드래그 전용 패키지는 없음(`@tanstack/react-virtual`, `react-resizable-panels`, `vaul`, `@base-ui/react`, `radix-ui` 는 드래그 정렬 기능 없음; `vaul`/`react-resizable-panels` 는 각각 시트 드래그/패널 크기 조절용). **추가 설치 없이 가능한 방법은 (b) 네이티브 DnD 와 위/아래 버튼 뿐**이다. Radix `ContextMenu` 항목에 "위로/아래로 이동" 을 넣는 것도 추가 패키지 없이 가능(`features/sidebar/account-context-menu.tsx` 에 항목 추가).

### 비교 요약 및 권고안(결정은 메인 세션)
- 접근성(키보드·터치·스크린리더): (a) 우수(내장), (b) 위/아래 버튼을 병행하면 충분히 우수, 순수 HTML5 DnD 단독은 불량.
- 안정성: (a) core/sortable 은 성숙(6.3.1 / 10.0.0), 신규 `@dnd-kit/react` 는 0.x. React 19 공식 문구는 신규 패키지만 확인.
- 제스처 충돌 최소화: 두 방식 모두 **드래그 핸들(또는 이동 버튼) 전용 영역**을 두는 설계가 공통 해법.
- 현실적 권고: 설정 화면(`account-list.tsx`) = (a) 또는 (b); 사이드바 = 핸들/우클릭 메뉴 항목 또는 설정 화면에서만 순서 변경. 어느 쪽이든 **위/아래 이동 버튼(또는 메뉴 항목)을 키보드·터치 대체 수단으로 함께 제공**하면 (b)의 약점이 사라진다.

---

## 구현 시 놓치기 쉬운 항목 (체크용)
1. `compose/mail.ts:86` `list` 에 `orderBy(asc(sortOrder), asc(id))` + `asc` import 추가. 이 쿼리가 manage 3개 페이지에도 영향.
2. 새 계정 `sortOrder` = 사용자별 MAX+1(`compose/mail.ts:92` insert 쪽). OAuth 콜백(`mail-oauth-connect.ts:154`)도 같은 `create` 를 타므로 한 곳 수정으로 둘 다 해결.
3. 라우트 메서드/경로 충돌: `PATCH /accounts/order` 는 `/:accountId`(`route/mail/account.ts:115`) 보다 먼저 등록하거나 `PUT` 사용.
4. 서비스에서 입력 id 집합 == 사용자 계정 id 집합 검증(타 사용자 id, 누락, 중복).
5. `tests/service/domain/mail/mail-account.test.ts:28-35` `createMockDb`, `tests/route/mail/account.test.ts:19-32` `createMockDeps` 에 새 메서드 mock 추가.
6. 문서: api-endpoints.md(표 + 8->9 + 182->183), db-schema.md(`(20)`->`(21)`), domains/mail.md(53행·71-78행), consumer-contracts.md(1.3), 새 acknowledge/history.
7. 배포 순서: `db:push` -> dev 병합(acknowledge 문서 `:18`).
8. 프런트: 낙관적 갱신은 `['accounts']` 캐시가 `{success, data}` 봉투 형태임을 지킬 것; `accounts[0]`(`app/[locale]/mail/page.tsx:81`) 기본 계정 변경은 의도된 동작.
9. `AccountList` props 추가 시 `tests/widgets/account-settings/account-list.test.tsx:6-26` `baseProps` 수정.
10. `updated_at` 은 `$onUpdate` 로 갱신됨 — 바뀐 행만 UPDATE.
