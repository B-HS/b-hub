# 2026-12-13 메일 점검 수정 BE-2 — 동기화 · 프로바이더 · 계정

> 점검 보고서: [../quality-assurance/2026-12-13-mail-audit/audit-verified-be.md](../quality-assurance/2026-12-13-mail-audit/audit-verified-be.md) (항목 ID 로 찾는다). 수정 계획·계약: `mail` 레포 `docs/quality-assurance/2026-12-13-audit/fix-plan.md` 의 BE-2 행·K-6. 동작 정본: [../domains/mail.md](../domains/mail.md).
>
> 대상 파일(보완 포함): `service/domain/mail/providers/imap-provider.ts`, `service/domain/mail/providers/gmail-provider.ts`, `service/domain/mail/mail-provider.ts`, `service/domain/mail/mail-sync.ts`, `service/domain/mail/mail-oauth-connect.ts`, `service/domain/mail/mail-account.ts`, `compose/mail.ts`, `dto/mail/account.ts`, `page/manage/pages/mail-accounts.tsx`, `page/admin/flash.ts`
>
> 이번에 고치지 않은 것: `be-sync-account-5`(IMAP 증분이 다른 기기의 삭제·이동·읽음 미반영), `be-sync-account-8` 의 백엔드 차단(비활성 계정 동기화 거부 — 프런트만 고친다), `be-sync-account-10`(재인증 필요 상태 구분), `be-sync-account-3` 의 원격에서 사라진 폴더 행 삭제와 `uid_validity` 처리. 스키마 · 에러 코드 변경 없음.

## be-sync-account-1 — IMAP 소켓 오류 한 번에 서버 프로세스가 죽음

- **증상**: IMAP 연결이 맺어진 뒤 소켓이 끊기거나 명령이 타임아웃되면 uncaught exception 으로 프로세스가 종료됐다. `finally` 의 `disconnect`·`releaseSyncLock` 이 돌지 않아 계정이 5분간 `last_sync_status='running'` 으로 남고, 그동안의 동기화 요청은 0건 성공 응답만 받았다. `mail_sync_logs` 행도 `running` 으로 남았다.
- **원인**: `createClient` 가 `new ImapFlow(...)` 만 반환하고 `'error'` 리스너를 달지 않았다. imapflow 는 연결 후 오류를 `emit('error')` 로 내보내고, EventEmitter 는 리스너 없는 `'error'` 를 throw 한다. 소켓 콜백 안이라 잡아 줄 try 가 없다.
- **해결**: `createClient` 가 인스턴스를 만든 직후 `imap.on('error', captureException)` 을 등록한다. `connect`·`testConnection` 모두 `createClient` 를 쓰므로 한 곳에서 덮인다. 진행 중이던 명령은 imapflow 가 연결을 닫으며 reject 해 기존 try/finally 로 전달된다.
- **테스트**: `tests/service/domain/mail/providers/imap-provider.test.ts` "ImapFlow error 이벤트" — `connect`·`testConnection` 이 만든 클라이언트의 `listenerCount('error') > 0`, `emit('error', …)` 가 throw 하지 않음.

## be-sync-account-2 — Gmail 라벨 하나가 빠지면 메일이 계정 전체에서 삭제됨

- **증상**: Gmail 에서 받은편지함 메일을 보관하거나 다른 라벨로 옮기면, 다음 증분 동기화에서 그 메일 행이 계정 전체에서 지워졌다. 다른 라벨 폴더의 history 에는 변화가 없어 다시 들어오지 않으므로 메일이 b-hub 에서 영구히 사라졌다. b-hub 에서 INBOX→Work 로 옮긴 뒤에는 INBOX 의 삭제와 Work 의 upsert 가 병렬로 돌아 실행 순서에 따라 메일이 사라지거나 새 PK 로 다시 생겼다.
- **원인**: `gmail-provider.ts` 가 `labelsRemoved`(현재 폴더 라벨이 빠짐)와 `messagesDeleted` 를 같은 `deletedIds` 로 합쳤고, `mail-sync.ts` 는 Gmail 을 `identityScope='account'` 로 `deleteMessagesByRemoteIds` 에 넘겨 `folder_id` 조건 없이 지웠다. 감사표 D-06("삭제 folderId 스코프") 은 Gmail 경로에 적용되지 않았고, `tests/compose/mail.test.ts` · `mail-sync.test.ts` · `gmail-provider.test.ts` 가 "폴더 라벨 제거 = 삭제" 를 기대값으로 고정하고 있었다.
- **해결**:
    - `ProviderSyncResult` 에 선택 필드 `removedFromFolder: { id, remainingFolderIds }[]` 를 더했다(IMAP 은 채우지 않는다).
    - Gmail history 파싱(`listHistoryChanges`)이 `messagesDeleted` 는 `deletedIds`, 현재 폴더 라벨이 빠진 메일은 별도 집합으로 모은다. 빠진 메일은 다시 조회해 404 면 `deletedIds`, 현재 라벨에 폴더가 다시 있으면 upsert, 그 밖에는 남은 라벨과 함께 `removedFromFolder` 로 돌려준다.
    - `syncFolder` 가 남은 라벨을 이번 회차의 동기화 대상 폴더에 대응시켜 옮길 폴더를 고르고(휴지통 → 스팸 → id 가 가장 작은 폴더, 없으면 `null`), 새 compose 메서드 `relocateMessagesFromFolder` 로 반영한 뒤 커서를 저장하고 옮겨 간 폴더 카운트도 다시 센다.
    - `relocateMessagesFromFolder` 는 트랜잭션 하나에서 `(account_id, remote_message_id IN …)` 로 행을 `FOR UPDATE` 로 읽고(`idx_mail_messages_account_remote` 경로), **원래 폴더 행만** 대상 폴더로 `UPDATE … WHERE id IN`(PK 보존) 하거나, 대상이 없거나 대상 폴더에 같은 메시지 행이 이미 있으면(unique `(account_id, folder_id, remote_message_id)` 충돌 회피) 그 행을 `DELETE … WHERE id IN` 한다. 다른 폴더 소속 행은 건드리지 않는다.
    - 폴더 병렬 경합: 다른 동기화 라벨이 남은 메일의 행은 어느 단계에서도 지워지지 않으므로, 같은 회차의 다른 폴더 upsert(계정 범위)가 항상 그 행을 찾아 가변 필드만 갱신한다. 실행 순서와 무관하게 행 1개가 남는다.
    - 인덱스: 새 SELECT 는 `idx_mail_messages_account_remote (account_id, remote_message_id)`, UPDATE/DELETE 는 PK 를 탄다([2026-09-07 인덱스 소실 사고](./2026-09-07-mail-sync-account-remote-index.md) 경로 확인).
- **테스트**:
    - `tests/service/domain/mail/mail-sync.test.ts` "Gmail 라벨 제거와 실제 삭제 구분" — 메모리 행 저장소로 결과 행을 검증: 받은편지함에서만 제거(행 삭제, 계정 전체 삭제 없음) · 다른 라벨에 남음(같은 PK 가 Work 로 이동, 두 폴더 카운트 재계산) · 행이 다른 폴더에 있음(변화 없음) · 같은 회차 INBOX 제거 + Work 추가(두 실행 순서 모두 행 1개, Work) · 휴지통으로 이동(TRASH 우선) · 실제 삭제(계정 범위) · 대상 폴더에 같은 메시지 행(unique 충돌 회피) · 여러 폴더가 남으면 id 최소 · 반영 실패 시 그 폴더 커서 유지.
    - `tests/service/domain/mail/providers/gmail-provider.test.ts` — 라벨 제거 → `removedFromFolder`(보관 포함), 재조회 404 → `deletedIds`, 뺐다 붙임 → upsert, `messagesDeleted` 는 재조회하지 않음. 옛 기대값 "폴더 라벨(INBOX) 제거 시에만 삭제 처리한다" 를 고쳤다.
    - `tests/compose/mail.test.ts` "relocateMessagesFromFolder" — 잠금 SELECT 조건·이동·`null` 삭제·충돌 삭제·다른 폴더 행 무시·묶음 실행·빈 입력. `deleteMessagesByRemoteIds` 의 account 범위 테스트는 "실제로 삭제된 Gmail 메시지" 경로로 이름을 고쳤다(그 동작 자체는 실제 삭제에 맞다).

## be-sync-account-3 (안전한 부분) — 사라진 폴더·`\Noselect` 폴더 때문에 매 동기화가 실패

- **증상**: 서버에서 지워지거나 이름이 바뀐 폴더, IMAP `\Noselect` 메일함이 DB 에 남아 매 증분 동기화가 `MAIL_PROVIDER_ERROR` 로 끝나고(프런트 `syncFailed` toast 반복), 초기(순차) 동기화는 그 폴더 뒤의 폴더를 아예 받지 못했다.
- **원인**: `syncAccount` 가 원격 폴더 목록을 upsert 만 하고, 동기화 대상은 DB 의 계정 폴더 전부(로컬 제외)였다. imapflow `list()` 는 `\Noselect`·`\NonExistent` 항목도 돌려주는데 `fetchFolders` 가 flags 를 보지 않았다.
- **해결**: `fetchFolders`(IMAP)가 `\Noselect`·`\NonExistent` 메일함을 뺀다. `syncAccount` 는 방금 받은 원격 폴더 id(255자 절단) 집합에 있는 DB 폴더만 동기화하고, `syncHistorical` 의 대상 자동 선택도 같은 집합 안에서 고른다. 원격에서 사라진 폴더의 DB 행은 지우지 않는다(cascade 로 메일이 지워지므로 사용자 결정 대기). `uid_validity` 처리는 넣지 않았다.
- **테스트**: `mail-sync.test.ts` "원격 폴더 목록 기준 동기화 대상"(증분·초기 순차·folderId 지정·historical 자동 선택), `imap-provider.test.ts` "`\Noselect` · `\NonExistent` 메일함 … 뺀다". 기존 테스트 중 원격 목록에 없는 폴더(ARCHIVE·BROKEN)를 동기화하던 3건은 `fetchFolders` 픽스처에 그 폴더를 넣었다.

## be-sync-account-4 — Gmail 증분 동기화가 다른 기기의 읽음·별표를 반영하지 않음

- **증상**: Gmail 웹·앱에서 읽거나 별표를 바꿔도 b-hub 의 `is_read`·`is_starred` 가 그대로였다.
- **원인**: `labelsAdded`/`labelsRemoved` 의 `labelIds`(이번에 바뀐 라벨)가 현재 폴더 id 를 포함할 때만 반영했다. `UNREAD`·`STARRED` 변경 레코드는 `['UNREAD']` 처럼 와서 버려졌고, 두 라벨은 폴더로도 동기화하지 않아 바로잡을 경로가 없었다.
- **해결**: 바뀐 라벨에 `UNREAD`·`STARRED` 가 있으면 그 메일을 다시 조회해 upsert 한다(계정 범위 기존 행의 가변 필드 `isRead`·`isStarred` 갱신). `be-sync-account-2` 의 라벨 제거·삭제 집합과 분리돼 있어 삭제로 오인되지 않는다.
- **테스트**: `gmail-provider.test.ts` — `UNREAD` 제거 → 재조회·`isRead=true`, `STARRED` 제거·`UNREAD` 추가 → 재조회, labelsAdded 는 폴더 라벨·`STARRED` 만 재조회하고 다른 라벨 추가는 무시(옛 기대값 "폴더 라벨이 추가된 메시지만 fetch" 를 고쳤다).

## be-sync-account-6 — Gmail 메시지 조회 실패(429·5xx)를 건너뛰고 커서를 전진시킴

- **증상**: 증분 동기화 중 `messages.get` 이 429(재시도 3회 후)·5xx 로 실패하면 그 메일을 조용히 건너뛰고 `historyId` 커서는 전진해, 다음 회차에도 그 메일이 나오지 않아 영구히 놓쳤다. Sentry 에도 남지 않았다.
- **원인**: `fetchMessagesBatch(ids, skipErrors=true)` 의 `catch {}` 가 오류 종류를 보지 않고 `null` 을 돌려줬다. 또 history 의 404·400 폴백 `try` 가 메시지 조회까지 감싸고 있었다.
- **해결**: incremental 경로의 조회는 `skipNotFound` 로 바꿔 메시지 `Gmail API error 404` 만 건너뛰고, 그 밖(429·5xx·네트워크·응답 파싱)은 다시 던져 그 폴더 동기화를 실패시킨다(커서 미전진, `allSettled` 로 다른 폴더 결과 보존). history 의 404·400 → 전체 목록 폴백은 history 페이지 조회(`listHistoryChanges`)에만 적용한다. 초기·backward 경로는 종전대로 바로 던진다.
- **테스트**: `gmail-provider.test.ts` — 503 → reject, 네트워크 오류 → reject, 메시지 400 → reject 이고 `/profile` 폴백 호출 없음, 404 인 메일만 건너뛰고 나머지 반환. 429 는 재시도 대기(1·2·3초) 때문에 단위 테스트에서 직접 재현하지 않았지만 재시도 소진 후 같은 `Gmail API error 429` 로 503 과 같은 경로를 탄다.
- **후속**: 404 외 전부를 다시 던지면 고정 오류가 나는 메일 하나가 그 폴더를 매 회차 실패시킨다. 아래 "보완 — 메시지 하나가 폴더 동기화를 계속 막음" 에서 400 등 그 밖의 4xx·응답 파싱 오류는 그 메시지만 건너뛰도록 바꿨다(메시지 400 → reject 기대값은 거기서 고쳤다).

## 보완 — 메시지 하나가 폴더 동기화를 계속 막음 (be-sync-account-6 후속)

- **증상**: be-sync-account-6 수정 뒤, Gmail 증분 동기화에서 특정 메일 하나가 매번 같은 오류(메시지 400, 비정상 payload 로 `parseMessage` 가 던짐, JSON 이 아닌 응답)를 내면 그 폴더 동기화가 매 회차 실패하고 커서가 멈춰, 그 뒤에 온 메일까지 계속 받지 못했다.
- **원인**: `fetchMessagesBatch(ids, skipNotFound=true)` 가 404 가 아닌 모든 오류를 다시 던졌다. 오류 종류는 메시지 문자열 `Gmail API error 404` 정규식으로만 구분했고, 조회 오류와 파싱 오류를 나누지 않았다.
- **해결**:
    - `gmailFetch` 가 던지는 오류에 HTTP 상태를 `gmailApiStatus` 로 붙인다(`createGmailApiError`, 메시지 `Gmail API error N` 은 그대로). 판별은 `getGmailApiStatus(error)` 로 하고, history 의 404·400 폴백 판정도 같은 값으로 바꿨다(정규식 제거).
    - 메시지마다 "응답 본문을 다 받았는가"(`hasReceivedBody`)를 기록해 조회 단계와 파싱 단계를 나눈다. 본문은 `res.text()` 로 받고 `JSON.parse` 한다(JSON 파싱 실패를 본문 수신 실패와 구분하기 위해).
    - 404 → 건너뜀(기록 없음). 본문 수신 전의 401·403·429·5xx·HTTP 상태 없는 오류(네트워크·토큰 갱신 실패 등) → 다시 던져 그 폴더 실패, 커서 유지. 그 밖의 4xx(400 등)와 본문 수신 뒤의 오류(JSON 파싱·`parseMessage` 예외) → `captureException` 후 그 메시지만 건너뜀, 커서 전진.
    - 작업 지시는 "429·5xx·네트워크만 다시 던진다" 였지만 401·403 도 다시 던진다. Gmail 은 사용량 한도를 403(`userRateLimitExceeded`·`rateLimitExceeded`)으로도 돌려주고, 401(갱신 불가)은 계정 전체 문제라 건너뛰면 그 회차의 모든 메일을 잃기 때문이다.
    - 초기·backward 경로(`skipNotFound=false`)는 종전처럼 어떤 오류든 `Failed to fetch message {id}` 로 던진다.
- **테스트**: `gmail-provider.test.ts` — `parseMessage` 가 던지는 메일(payload 없음)만 빠지고 나머지 반환·커서 `99999`·`captureException` 1회(TypeError), JSON 이 아닌 200 응답 → 건너뜀(SyntaxError 기록), 메시지 400 → 그 메시지만 건너뜀·`/profile` 폴백 없음(옛 기대값 "400 은 reject" 를 고쳤다), 403 → reject. 기존 503 → reject·네트워크 오류 → reject·404 건너뜀은 그대로 통과.

## be-sync-account-7 — 메일 Gmail OAuth 가 로그인용 account 행의 scope 를 덮어씀

- **증상**: 관리자가 메일용 Gmail 을 연결하면 better-auth `account` 행의 `scope` 가 메일 범위로 덮여 `drive.file` 이 빠지고, `getGdriveRefreshToken`(`scope LIKE '%drive.file%'`, 관리자 우선)이 다른 사용자의 행을 고르거나 `null` 이 되어 드라이브 L3 가 멈출 수 있었다.
- **원인**: authUrl 에 `include_granted_scopes` 가 없어 새 토큰의 scope 가 이번 요청 범위로만 오고, `upsertAccount` 의 `onDuplicateKeyUpdate` 가 `scope` 를 그 값으로 무조건 덮어썼다.
- **해결**: `generateAuthUrl` 에 `include_granted_scopes=true` 를 더하고, `upsertAccount` 를 트랜잭션으로 바꿔 기존 `scope` 를 `SELECT … FOR UPDATE` 로 읽은 뒤 **기존 값 ∪ 응답 값**을 저장한다. 공백·쉼표 어느 구분이든 쪼개서 합치고 better-auth 저장 형식(쉼표)으로 이어 쓴다 — 예전 메일 OAuth 가 공백 구분으로 저장한 값도 함께 정규화된다. refresh token 은 종전처럼 응답에 있을 때만 갱신한다.
- **테스트**: `mail-oauth-connect.test.ts` — URL 의 `include_granted_scopes=true`. `tests/compose/mail.test.ts` "upsertAccount scope" — 기존 `openid,email,drive.file` + 응답 `openid gmail.modify` → 네 범위 합집합(INSERT 값·UPDATE 값 모두), 공백 구분 기존 값 병합, 기존 행이 없으면 쉼표 구분 저장. Google 호출은 `fetch` 모킹으로 대체했다.

## be-sync-account-9 — /manage 연결 테스트가 실패해도 성공 flash

- **증상**: `/manage/mail/accounts` 의 "연결 테스트" 가 실패해도 "저장되었습니다." 성공 배너가 떴다.
- **원인**: 두 provider 의 `testConnection` 은 예외 대신 `{ success: false, error }` 를 돌려주는데, 라우트가 반환값을 버리고 `?flash=ok` 로 303 했다.
- **해결**: 결과를 받아 `success` 가 거짓이면 `?flash=err&code=connection_failed` 로 303 한다. 문구는 공용 `FLASH_ERROR_MESSAGE`(`page/admin/flash.ts`)에 `connection_failed` 로 더했다. API(`POST /api/mail/accounts/:accountId/test`)의 응답 `{ success, error? }` 는 그대로다.
- **테스트**: `tests/page/manage/mail-accounts.test.ts` — 성공 시 `?flash=ok`, `{ success: false }` 면 `?flash=err&code=connection_failed`, 그 flash 가 실패 문구로 렌더된다.

## K-6 — 계정 이름(`displayName`)을 지울 수 없음

- **증상**: mail 프런트에서 계정 이름을 비우고 저장할 방법이 없었다(`null` 은 400 `VALIDATION_ERROR`, 빈 문자열은 빈 이름으로 저장).
- **원인**: `mailAccountUpdateSchema.displayName` 이 `z.string().max(100).optional()` 이었고 서비스 입력 타입도 `string` 만 받았다.
- **해결**: 스키마를 `.nullable().optional()` 로, `mailAccountService.update` 입력을 `displayName?: string | null` 로 바꿨다. compose `update` 는 이미 `Pick<MailAccount, 'displayName'>`(nullable)이다. `null` 이면 `display_name = NULL`, 생략이면 그대로. 응답 `{ updated: true }` 는 그대로다.
- **테스트**: `tests/dto/mail/account.test.ts`(null 허용·수정의 100자 검증), `tests/route/mail/account.test.ts`(`PATCH` 에 `null` → 서비스에 `null` 전달, 응답 모양 동일), `tests/service/domain/mail/mail-account.test.ts`(`db.update(1, { displayName: null })`).

## 남은 한계

- **동기화 응답 · 로그의 `deleted` 는 계획 건수다.** `syncFolder` 는 `deleted = result.deletedIds.length + (옮길 곳이 없는 라벨 제거 건수)` 를 돌려주고, 이 값이 `syncAccount` 응답과 `mail_sync_logs.messages_deleted` 로 간다. `deletedIds` 는 원격이 알린 id 수라 로컬에 없던 행도 세고, 라벨 제거 쪽은 `relocateMessagesFromFolder` 가 실제로 지운 행(원래 폴더 행만, 대상 폴더 충돌로 지운 행 포함)이 아니라 `toFolderId=null` 인 이동 계획 수다. 그래서 실제 삭제 행 수와 다를 수 있다.
- **IMAP 메일 전달 시 본문 이미지가 첨부로도 한 번 더 실린다.** mailparser 가 저장 HTML 의 `cid:` 를 data URI 로 바꿔 두므로 전달 시 원문 HTML 에 `cid:` 참조가 없고, related 이미지도 일반 첨부로 함께 보낸다(이미지가 본문과 첨부에 두 번). 전달 25MB 합계에 본문 바이트를 더한 뒤로는 이 이미지가 두 번 세져 상한에 더 일찍 걸린다([2026-12-13-mail-audit-message-fixes.md](./2026-12-13-mail-audit-message-fixes.md) 보완 항목).
