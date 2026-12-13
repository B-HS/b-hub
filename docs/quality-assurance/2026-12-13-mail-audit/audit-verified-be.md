# 메일 백엔드 감사 보고 검증 결과 (반박 검증)

기준: b-hub `feat/mail-account-order` 작업 트리(HEAD c8bfcee), mail FE 현재 작업 트리. 모든 판정은 아래 코드 위치를 직접 읽고 내렸다.

요약: 20건 중 confirmed 20, refuted 0, uncertain 0. 중복은 없다. be-sync-account-2 와 be-sync-account-4 는 둘 다 `gmail-provider.ts` history 파싱 루프를 고치므로 한 작업으로 묶는 것을 권한다.

수정 우선순위 제안: be-sync-account-1 → be-sync-account-3 → be-sync-account-2 + be-sync-account-4(함께) → be-message-send-1 → be-sync-account-6 → be-message-send-4 → 나머지.

---

## be-sync-account-1 — confirmed / high / S

**제목**: ImapFlow 인스턴스에 'error' 리스너가 없어 IMAP 소켓 오류 한 번에 서버 프로세스가 죽음

**위치**: `service/domain/mail/providers/imap-provider.ts:84-92`(createClient), `:150-153`(connect), `:162-171`(testConnection), `node_modules/imapflow/lib/imap-flow.js:651-664`(emitError), `:1417-1470`(소켓 error/timeout 핸들러)

**판정 근거**
- `createClient` 는 `new ImapFlow({...})` 만 반환하고 `client.on('error', ...)` 를 어디에서도 등록하지 않는다(파일 전체 확인).
- imapflow `emitError` 는 initial connect promise 가 살아 있을 때만 reject 로 처리하고(`:654-661`), 연결이 맺어진 뒤에는 `this.emit('error', err)` 를 낸다(`:663-664`). 소켓 `error`(`:1417-1422`)와 명령 진행 중 타임아웃(`:1466-1469`)이 이 경로로 온다.
- EventEmitter 는 리스너 없는 'error' 이벤트를 throw 한다. 소켓 이벤트 콜백 안에서 throw 되므로 호출 스택에 잡아 줄 try 가 없고 uncaught exception 이 된다. `lib/sentry.ts` 는 init/captureException 만 있고 프로세스 단위 핸들러는 없다.
- 프로세스가 죽으면 `mail-sync.ts:322-327` 의 finally(disconnect·releaseSyncLock)가 실행되지 않는다. `tryAcquireSyncLock`(`compose/mail.ts:383-399`)은 `last_sync_status='running'` 이고 5분이 안 지났으면 획득 실패이며, `mail-sync.ts:223` 은 실패 시 0건 성공 응답을 준다. 보고서의 5분 무증상 구간 서술은 정확하다. `mail_sync_logs` 행도 `running` 으로 남는다.
- 상세 조회의 백그라운드 원격 읽음 반영(`mail-message.ts:167,217`)도 같은 provider 를 쓰므로 응답 후 크래시도 가능하다.

**수정 계획**
- `imap-provider.ts` 의 `createClient` 를 인스턴스 생성 후 `client.on('error', captureException)` 를 등록해 반환하도록 바꾼다(`captureException` 은 `lib/sentry` 에서 import). `connect`·`testConnection` 둘 다 `createClient` 를 쓰므로 한 곳 수정으로 덮인다.
- 진행 중이던 명령은 imapflow 가 close 처리하며 reject 하므로 기존 try/finally 경로로 오류가 전달된다. `disconnect` 의 `logout()` 이 닫힌 연결에서 throw 해도 호출부가 `.catch(captureException)` 로 받는다.
- 부작용: 없음. 오류가 Sentry 로 한 번 더 기록될 뿐이다.

**테스트 아이디어**: `tests/service/domain/mail/providers/imap-provider.test.ts` 에서 ImapFlow 를 모킹해 생성된 인스턴스의 `listenerCount('error') > 0` 을 확인한다. 또는 connect 후 `client.emit('error', new Error('x'))` 가 throw 하지 않는지 확인한다.

**계약 영향**: none

---

## be-sync-account-2 — confirmed / high / L

**제목**: Gmail 라벨 하나가 제거되면 그 메일 행이 계정 전체에서 삭제되어 다른 라벨·받은편지함에 남아 있는 메일이 사라짐(D-06 이 Gmail 경로에 적용되지 않음)

**위치**: `compose/mail.ts:330-341`(deleteMessagesByRemoteIds), `service/domain/mail/providers/gmail-provider.ts:282,290-296,300`, `service/domain/mail/mail-sync.ts:194,204-206,272-283`, `compose/mail.ts:318-326`(기존 행 UPDATE 에 folder_id 없음), `tests/compose/mail.test.ts:333-340`

**판정 근거**
- `deleteMessagesByRemoteIds` 는 `identityScope !== 'account'` 일 때만 `folder_id` 조건을 붙인다(`:338`). Gmail 은 `mail-sync.ts:194` 에서 항상 `'account'` 다.
- `gmail-provider.ts` 는 `labelsRemoved` 중 `labelIds` 에 현재 folderId 가 있는 것(`:290-296`)과 `messagesDeleted`(`:282`)를 같은 `deletedIds` 로 합친다. 그래서 "INBOX 라벨만 제거(보관)"도 계정 전체 삭제가 된다.
- 다른 라벨 폴더의 history 에는 해당 메시지 변화가 없으므로 다시 들어오지 않는다. 메일이 영구히 사라진다.
- 기존 행 UPDATE(`compose/mail.ts:318-326`)의 `mutableFields` 에 `folderId` 가 없다. b-hub 에서 INBOX→Work 로 옮긴 뒤 다음 증분 동기화에서 INBOX 의 labelsRemoved 삭제와 Work 의 labelsAdded upsert 가 `Promise.allSettled` 로 병렬 실행된다(`mail-sync.ts:273-275`). 실행 순서에 따라 메일이 사라지거나 새 PK 로 다시 생긴다.
- 감사표 `docs/quality-assurance/2026-09-06-audit-findings.md` D-06 은 "삭제 folderId 스코프, upsert 시 folderId 갱신 / 완료(1차)" 로 적혀 있지만, 현재 코드와 `tests/compose/mail.test.ts:333`("account 범위는 folderId 조건 없이 계정 전체에서 지운다")은 계정 전체 삭제를 기대값으로 고정하고 있다. 문서와 구현이 어긋난다.

**수정 계획**
1. `service/domain/mail/mail-provider.ts` 의 `ProviderSyncResult` 에 optional `removedFromFolderIds: string[]` 를 추가한다. IMAP 은 채우지 않는다.
2. `gmail-provider.ts` 증분 경로에서 `labelsRemoved`(folderId 포함)는 `removedFromFolderIds` 로, `messagesDeleted` 는 `deletedIds` 로 나눈다. `for (const id of deletedIds) addedIds.delete(id)` 는 실제 삭제 집합에만 적용하고, 라벨 제거 집합은 addedIds 에서 빼되 별도로 돌려준다.
3. `mail-sync.ts syncFolder`: `deletedIds` 는 기존처럼 account 스코프로 삭제한다. `removedFromFolderIds` 는 `folder_id = 현재 폴더` 인 행에만 적용한다. 정확한 처리는 다음 둘 중 하나다. (a) 최소안: 그 행을 지우고, 남은 라벨 폴더의 history 가 다시 넣어 주길 기대하지 않도록 provider 가 해당 메시지를 다시 조회(`fetchMessageDetail` 의 labelIds)해 동기화 대상 폴더 라벨이 남아 있으면 `folder_id` 를 그쪽으로 옮긴다. (b) 남은 라벨이 없을 때만 삭제한다. 이를 위해 `MailSyncDb` 에 `relocateOrDeleteByRemoteIds({ accountId, fromFolderId, moves: {remoteId, toFolderId|null}[] })` 같은 compose 메서드를 추가한다. ProviderMessage 에 Gmail labelIds 를 싣는 방안도 가능하다.
4. 같은 회차 경합 제거: incremental 병렬 처리에서 폴더별 결과를 모은 뒤 upsert 를 모두 끝내고 삭제·이동을 마지막에 한 번에 반영한다(또는 Gmail 계정은 폴더를 순차 처리).
5. `tests/compose/mail.test.ts:333` 기대값과 D-06 문서 상태를 실제 동작에 맞게 고친다.
- 부작용 주의: 계정 스코프 upsert 의 중복 행 정리(`compose/mail.ts:312-314`)와 충돌하지 않게, 이동 시 `folder_id` 갱신은 같은 remoteMessageId 의 다른 행이 없을 때만 한다(unique `(account_id, folder_id, remote_message_id)`).

**테스트 아이디어**: `tests/service/domain/mail/mail-sync.test.ts` 에서 provider 가 INBOX 폴더에 `removedFromFolderIds:['m1']`, Work 폴더에 변화 없음을 돌려줄 때 m1 행이 삭제되지 않고(또는 Work 로 이동) 남는지 확인한다. 같은 회차에 INBOX 제거 + Work 추가가 함께 올 때 결과 행이 정확히 1개, folder_id=Work 인지 확인한다.

**계약 영향**: none

---

## be-sync-account-3 — confirmed / high / M

**제목**: 서버에서 지워졌거나 이름이 바뀐 폴더, \Noselect 폴더가 DB 에 남아 이후 모든 동기화가 MAIL_PROVIDER_ERROR 로 실패

**위치**: `service/domain/mail/mail-sync.ts:247-263,269-283,285-290`, `compose/mail.ts:222-224`, `service/domain/mail/providers/imap-provider.ts:173-199,205`, `node_modules/imapflow/lib/commands/list.js:133-141,239`, `mail/app/[locale]/mail/page.tsx:118-142`

**판정 근거**
- `syncAccount` 는 원격 폴더 목록을 upsert 만 하고(`:248-261`), 동기화 대상은 DB 의 계정 폴더 전부(`getFoldersByAccount`, `:263`)에서 로컬 폴더만 뺀 것이다(`:269`). 원격에서 사라진 폴더를 정리하거나 건너뛰는 로직이 없다.
- 사라진 폴더는 `imap-provider.ts:205` `getMailboxLock` 의 SELECT 가 NO 로 실패한다. incremental 은 allSettled 후 첫 실패를 다시 던지고(`:282-283`) `MAIL_PROVIDER_ERROR` 와 `last_sync_status='error'` 가 된다. 매 회차 반복된다.
- 초기 동기화는 순차 루프(`:285-290`)라 실패한 폴더 뒤의 폴더는 아예 동기화되지 않는다.
- imapflow `list()` 는 `\Noselect`·`\NonExistent` 항목도 entries 에 넣어 돌려주고(`list.js:239`, `\NonExistent` 는 `\Noselect` 로 정규화 `:133-136`), `fetchFolders` 는 flags 를 보지 않고 모두 폴더로 만든다(`imap-provider.ts:179-197`).
- FE `handleSyncAll` 은 실패 수만큼 `syncFailedCount` toast 를 띄운다(`page.tsx:140`). 백그라운드 동기화(`useBackgroundSync`)가 주기적으로 호출하므로 toast 가 반복된다.
- Gmail 도 라벨을 삭제하면 history 404 → 전체 목록 폴백(`gmail-provider.ts:309-334`)에서 존재하지 않는 labelIds 로 다시 실패할 수 있어 같은 문제가 생긴다.

**수정 계획**
- `imap-provider.ts fetchFolders`: `mb.flags?.has('\\Noselect') || mb.flags?.has('\\NonExistent')` 인 mailbox 는 건너뛴다.
- `mail-sync.ts syncAccount`: `fetchFolders` 결과의 `remoteFolderId`(255자 절단 후) 집합을 만들고, `syncableFolders` 를 그 집합에 있는 폴더로 한정한다. 집합에 없는 원격 폴더 행(로컬 `__local_` 제외)은 정리한다. 정리는 `MailSyncDb` 에 `deleteFoldersByIds`(FK cascade 로 메시지·첨부 삭제, 첨부 R2 선삭제는 `deleteMessages` 와 같은 방식) 또는 비활성 컬럼 추가 중 택1. 컬럼 추가는 스키마 변경이므로 사용자 확인 필요. 최소안은 "동기화 대상에서 제외"만 하고 삭제는 별도 결정으로 미룬다.
- `syncHistorical`(`:353-371`)도 같은 필터를 적용한다.
- 선택: `status().uidValidity` 를 `ProviderFolder.uidValidity` 에 실어 저장하고, 값이 바뀌면 `sync_cursor` 를 초기화한다(같은 이름으로 재생성된 폴더 대응).
- 부작용: 폴더 행을 지우면 그 폴더의 메시지가 cascade 로 사라진다. 이름 변경은 새 폴더로 다시 들어오므로 데이터 손실은 아니지만, 사용자가 "삭제"를 허용하는지 확인한다.

**테스트 아이디어**: `mail-sync.test.ts` 에서 DB 폴더 [INBOX, OLD], provider.fetchFolders 가 [INBOX] 만 돌려줄 때 fetchMessages 가 OLD 로 호출되지 않고 동기화가 success 인지 확인한다. imap-provider 테스트에서 `\Noselect` mailbox 가 결과에서 빠지는지 확인한다.

**계약 영향**: none

---

## be-sync-account-4 — confirmed / high / S

**제목**: Gmail 증분 동기화가 다른 기기에서 바뀐 읽음·별표 상태를 반영하지 않음

**위치**: `service/domain/mail/providers/gmail-provider.ts:283-296`, `:195-207`(SKIP_LABELS), `service/domain/mail/mail-sync.ts:196-200`

**판정 근거**
- `labelsAdded`/`labelsRemoved` 는 `m.labelIds?.includes(folderId)` 일 때만 반영한다(`:285,292`). 여기서 `labelIds` 는 "이번에 바뀐 라벨"이다. UNREAD/STARRED 변경 레코드는 `['UNREAD']` 같은 값이라 folderId 와 일치하지 않아 버려진다. `syncFolder` 는 항상 folderId 를 넘긴다(`mail-sync.ts:197`).
- UNREAD·STARRED 는 SKIP_LABELS(`:203-204`)라 폴더로도 동기화되지 않으므로 이 상태를 바로잡는 다른 경로가 없다.
- 기존 행 UPDATE 의 `mutableFields` 에 `isRead`·`isStarred` 가 포함돼 있으므로(`compose/mail.ts:257-258`), 메시지를 다시 조회해 upsert 하면 고쳐진다.

**수정 계획**
- `gmail-provider.ts` history 루프에서 `labelsAdded`/`labelsRemoved` 의 `labelIds` 에 `UNREAD` 또는 `STARRED` 가 있으면 그 message id 를 `addedIds`(재조회 집합)에 넣는다. `deletedIds` 정리 루프(`:300`)가 이 id 를 지우지 않도록, 라벨 제거·삭제 집합과 구분한다. be-sync-account-2 의 분리 작업과 같은 함수이므로 함께 고친다.
- 대안(호출 수 절감): 재조회 없이 `{ remoteId, isRead?, isStarred? }` 목록을 결과에 담아 compose 의 경량 UPDATE 로 반영한다. 이 경우 `ProviderSyncResult` 에 필드를 추가한다.
- 부작용: 다른 기기에서 많이 읽으면 messages.get 호출이 늘어난다(be-sync-account-6 의 오류 처리와 함께 볼 것). 업데이트 후 폴더 카운트는 `syncFolder` 끝(`mail-sync.ts:212-213`)에서 다시 계산되므로 추가 작업이 필요 없다.

**테스트 아이디어**: `gmail-provider.test.ts` 에서 history 응답에 `labelsRemoved:[{message:{id:'m1'},labelIds:['UNREAD']}]` 를 주고 fetchMessages(INBOX, cursor) 결과 messages 에 m1 이 포함되는지(그리고 deletedIds 에 없는지) 확인한다.

**계약 영향**: none

---

## be-sync-account-5 — confirmed / medium / L

**제목**: IMAP 증분 동기화는 새 UID 만 가져와 다른 클라이언트에서 지우거나 옮기거나 읽은 메일이 그대로 남음

**위치**: `service/domain/mail/providers/imap-provider.ts:217-236,331-336`, `service/domain/mail/mail-sync.ts:204-206`

**판정 근거**
- forward 증분은 `${lastUid+1}:*` 만 fetch 하고(`:219`), 반환의 `deletedIds` 는 모든 경로에서 `[]` 다(`:211,235,333`). 기존 UID 의 존재·플래그(`\Seen`·`\Flagged`)를 다시 확인하는 단계가 없다.
- 그래서 `mail-sync.ts:204-206` 삭제 반영은 IMAP 에서 한 번도 실행되지 않는다. 다른 클라이언트에서 삭제한 메일은 영구히 남고, 이동하면 대상 폴더에 새 UID 로 들어와 중복되며, 읽음 상태도 갱신되지 않는다.
- `docs/domains/mail.md` 에 이를 의도된 한계로 적은 곳은 없다. P-10(IMAP 프로토콜 호출 변경, 사용자 결정 대기)과 범위가 겹친다.

**수정 계획**
- `imap-provider.ts fetchMessages` forward 증분(lastUid>0)에서, 새 UID fetch 와 별개로 `imap.search({ all: true }, { uid: true })`(또는 `fetch('1:*', { uid: true, flags: true }, ...)`)로 현재 UID 집합과 플래그를 받는다.
- 삭제: DB 의 해당 폴더 uid 목록이 필요하므로 provider 가 아니라 `mail-sync.ts` 에서 비교하는 것이 계층상 맞다. `ProviderSyncResult` 에 `existingUids?: number[]`, `flagsByUid?: Record<string, { isRead; isStarred }>` 를 추가하고, `MailSyncDb` 에 `getRemoteIdsByFolder(folderId)` 와 `updateFlagsByRemoteIds` 를 추가해 sync 에서 diff 후 `deleteMessagesByRemoteIds`(folder 스코프)와 플래그 UPDATE 를 한다.
- 대용량 폴더 비용: `fetch 1:* {uid,flags}` 는 메시지 수에 비례한다. CONDSTORE 지원 서버는 `changedSince` 로 줄이는 방안을 함께 검토한다. P-10 결정과 묶어 사용자에게 범위를 확인한다.
- 부작용: UIDVALIDITY 변경 시 전체가 삭제로 보일 수 있으므로 uidValidity 비교(be-sync-account-3 의 선택 항목)를 먼저 넣는다.

**테스트 아이디어**: mail-sync 테스트에서 DB 폴더에 uid [1,2,3], provider 가 existingUids [1,3] 와 uid 3 의 `\Seen` 을 돌려줄 때 uid 2 행이 삭제되고 uid 3 이 isRead=true 가 되는지 확인한다.

**계약 영향**: none

---

## be-sync-account-6 — confirmed / medium / S

**제목**: Gmail 증분 동기화가 메시지 조회 실패(429·5xx)를 조용히 건너뛰고 커서를 전진시켜 그 메일을 영구히 놓침

**위치**: `service/domain/mail/providers/gmail-provider.ts:150-168,104-114,302-308`, `service/domain/mail/mail-sync.ts:208-210,273-275`

**판정 근거**
- `fetchMessagesBatch(ids, skipErrors=true)` 의 `catch {}`(`:159-161`)는 오류 종류를 보지 않고 null 을 돌려준다. `gmailFetch` 는 429 를 1·2·3초 대기로 3회 재시도한 뒤 throw 하고(`:104-113`), 5xx 는 재시도 없이 throw 한다.
- 결과의 `newSyncCursor` 는 `latestHistoryId ?? cursor` 로 조회 성공 여부와 상관없이 전진한다(`:307`). `syncFolder` 가 그대로 저장한다(`mail-sync.ts:208-210`). 다음 회차 history 에는 그 메일이 나오지 않는다.
- 폴더 병렬(`mail-sync.ts:273`) × 15건 동시(`:152-154`)라 사용자별 동시 요청 한도에 걸리기 쉬운 구조다. 실패는 `captureException` 으로도 남지 않는다.

**수정 계획**
- `gmailFetch` 가 던지는 오류에 status 를 판별할 수 있게 한다(예: 메시지 `Gmail API error ${status}` 를 이미 쓰므로 정규식, 또는 `Object.assign(new Error(...), { status })`).
- `fetchMessagesBatch` 의 skipErrors 경로에서 404 만 null 로 건너뛰고, 그 외(429·5xx·네트워크)는 다시 던진다. 그러면 그 폴더 동기화가 실패하고 커서가 유지되어 다음 회차에 재시도된다(allSettled 덕분에 다른 폴더 결과는 보존).
- 선택: 동시성 15를 5 정도로 줄이거나 폴더 병렬과 합친 전체 동시성 상한을 둔다.
- 부작용: 일시 오류 시 그 폴더가 error 로 보고된다(현재는 조용한 유실). FE 에 '동기화 실패' toast 가 늘 수 있다.

**테스트 아이디어**: `gmail-provider.test.ts` 에서 history 가 m1,m2 를 주고 m2 의 messages.get 이 503 을 반환할 때 fetchMessages 가 reject 되는지, 404 일 때는 m1 만 돌려주는지 확인한다.

**계약 영향**: none

---

## be-sync-account-7 — confirmed / medium / S

**제목**: 메일 Gmail OAuth 연결이 로그인용 Google account 행의 scope·refresh token 을 덮어써 Drive(L3) 토큰 선택이 깨짐

**위치**: `service/domain/mail/mail-oauth-connect.ts:9-15,52-60,128-140`, `compose/mail.ts:130-165`, `compose/shared.ts:97-112`, `service/shared/auth-provider.ts:31-44`

**판정 근거**
- better-auth Google 로그인 scope 에는 `drive.file` 이 있고(`auth-provider.ts:34-41`), 메일 OAuth 의 `GMAIL_SCOPES` 에는 없다(`mail-oauth-connect.ts:9-15`). authUrl 에 `include_granted_scopes` 가 없다(`:52-60`).
- 콜백은 `(providerId='google', userId, accountId=sub)` 로 기존 better-auth account 행을 찾아(`:128`) 그 id 로 upsert 한다. `compose/mail.ts:139-147` 의 `onDuplicateKeyUpdate` 는 `scope` 를 응답 scope 로 무조건 덮어쓰고, refresh token 이 오면 그것도 덮어쓴다(`prompt=consent` 라 보통 새로 온다).
- `getGdriveRefreshToken`(`compose/shared.ts:97-112`)은 `scope LIKE '%drive.file%'` 로 행을 고르고 admin 을 우선한다. 관리자 행의 scope 에서 drive.file 이 빠지면 다른 Google 로그인 사용자의 행이 선택되거나(감사 S-12 의 우려 재발) null 이 되어 L3 가 멈춘다.
- Google 은 `include_granted_scopes=true` 가 없으면 새 토큰의 scope 를 이번 요청 범위로 돌려준다(공식 문서의 incremental authorization 설명). 이 부분은 외부 동작이지만 공식 문서와 일치하므로 confirmed 로 둔다.

**수정 계획**
- `mail-oauth-connect.ts generateAuthUrl` 의 params 에 `include_granted_scopes: 'true'` 를 추가한다.
- `compose/mail.ts upsertAccount` 의 update set 에서 scope 를 기존 값과의 합집합으로 저장한다: `scope: sql\`...\`` 대신, 같은 트랜잭션에서 기존 행 scope 를 읽어 공백 분리 후 Set 합집합 문자열로 저장(Drizzle 쿼리 유지). 덮어쓰기 대신 합집합이므로 기존 로그인 scope 가 보존된다.
- 부작용: 합집합은 "실제로 받은 권한"보다 넓게 기록될 수 있다. include_granted_scopes 를 함께 쓰면 토큰 자체도 합산 권한을 가지므로 일치한다.

**테스트 아이디어**: `tests/service/domain/mail/mail-oauth-connect.test.ts` 에서 생성 URL 에 `include_granted_scopes=true` 가 있는지 확인한다. compose 레코딩 테스트에서 기존 scope `openid drive.file` + 새 scope `openid gmail.modify` 일 때 저장 값이 세 범위를 모두 포함하는지 확인한다.

**계약 영향**: none

---

## be-sync-account-8 — confirmed / medium / S

**제목**: 계정 '활성(자동 동기화)' 토글을 꺼도 아무 효과가 없음

**위치**: `mail/app/[locale]/mail/page.tsx:118-142`, `mail/messages/ko.json:272-273`, `service/domain/mail/mail-sync.ts:218-223`, `service/domain/mail/mail-account.ts:94-118`

**판정 근거**
- FE 문구는 "활성 / 이 계정을 자동으로 동기화합니다"(`ko.json:272-273`)다.
- `handleSyncAll` 은 `accounts.map` 으로 모든 계정을 동기화하며 `isActive` 를 보지 않는다(`page.tsx:121-128`). 백그라운드 동기화가 이 함수를 쓴다(`:144-150`).
- BE `syncAccount` → `getProvider`(`mail-account.ts:114-118`)도 `isActive` 를 확인하지 않는다. `isActive` 는 `update` 에서 저장만 된다(`:99`).

**수정 계획**
- FE `page.tsx handleSyncAll`: `accounts.filter((account) => account.isActive)` 로 대상을 좁힌다(응답의 isActive 필드명은 FE 타입 확인 후 적용). 수동 단건 동기화(`handleSync`)는 허용한다.
- 선택(BE): 정책 결정 후 `syncAccount` 에서 비활성 계정은 0건 결과를 일찍 반환한다. 이 경우 수동 '재시도'도 막히므로 FE 만 고치는 것을 기본안으로 한다.
- 부작용: 비활성 계정의 새 메일이 자동으로 들어오지 않는다(의도된 동작).

**테스트 아이디어**: FE 단위 테스트가 없다면 수동 검증: 계정 하나를 비활성으로 저장한 뒤 네트워크 탭에서 백그라운드 동기화가 그 accountId 로 `POST /api/mail/sync` 를 보내지 않는지 확인한다.

**계약 영향**: none

---

## be-sync-account-9 — confirmed / low / S

**제목**: /manage/mail/accounts 의 '연결 테스트'가 실패해도 항상 성공 flash 를 보여줌

**위치**: `page/manage/pages/mail-accounts.tsx:232-243`, `service/domain/mail/mail-account.ts:108-112`, `service/domain/mail/providers/imap-provider.ts:162-171`, `service/domain/mail/providers/gmail-provider.ts:181-188`

**판정 근거**: 두 provider 의 `testConnection` 은 예외 대신 `{ success:false, error }` 를 돌려주고, 서비스는 그대로 반환한다. 라우트는 반환값을 버리고 `flashPath(..., 'ok')` 로 303 한다(`:238-239`).

**수정 계획**: `const result = await deps.mailAccountService.testConnection(id, user.id)` 로 받고 `if (!result.success) return c.redirect(flashPath(MAIL_ACCOUNTS_PATH, 'err', 'connection_failed'), 303)`. flash 코드→메시지 매핑 테이블(같은 페이지 또는 manage 공용 flash 모듈)에 `connection_failed` 를 추가한다. 매핑 위치는 `errorToFlashCode`·flash 렌더 코드를 확인해 맞춘다.

**테스트 아이디어**: `tests/page/manage` 계열에 testConnection 이 `{success:false}` 를 반환하는 stub 으로 POST `/:id/test` 를 보내 Location 에 `err` 가 포함되는지 확인한다.

**계약 영향**: none

---

## be-sync-account-10 — confirmed / low / M

**제목**: Gmail 토큰 폐기·만료나 IMAP 인증 실패가 일반 MAIL_PROVIDER_ERROR 로 뭉개져 재연결 필요 여부를 알 수 없음

**위치**: `service/domain/mail/mail-sync.ts:306-321`, `compose/mail.ts:54-68`, `service/domain/mail/providers/gmail-provider.ts:96-102`, `lib/api-response.ts:44-51`, `mail/app/[locale]/mail/page.tsx:140`

**판정 근거**: refresh 실패는 `new Error('OAuth token refresh failed (...)')`(`compose/mail.ts:67`)로 올라오고, `syncAccount` catch 는 종류와 관계없이 `MAIL_PROVIDER_ERROR` 로 바꾼다(`mail-sync.ts:321`). 원인은 `details.message` 에만 있고 프로덕션에서는 직렬화되지 않는다(`api-response.ts:49`). `lastSyncStatus` 도 `'error'` 뿐이다. 기능 결함이라기보다 UX 개선 항목이지만, 보고 내용 자체는 코드와 일치한다. ai 도메인은 같은 문제를 `reauth_required` 로 이미 구분한다(감사 R-19).

**수정 계획**
- `compose/mail.ts refreshOAuthToken`: 400 응답 본문의 `error` 가 `invalid_grant` 면 판별 가능한 오류(예: `createAppError('MAIL_REAUTH_REQUIRED')`)를 던진다. 새 코드는 `lib/error-code.ts`·`error-message.ts`·`error.ts`(STATUS_MAP, 401 또는 409) 세 파일에 추가한다.
- IMAP: imapflow 인증 실패 오류(`authenticationFailed` 플래그 / `AUTHENTICATIONFAILED` 응답 코드)를 판별한다.
- `mail-sync.ts` catch 에서 이 경우 `updateSyncStatus(accountId, 'reauth_required')` 를 기록하고 새 코드를 그대로 던진다. FE 는 `lastSyncStatus === 'reauth_required'` 로 재연결 CTA 를 보여준다(FE 별도 작업).
- 부작용: FE 가 모르는 상태값이 생기므로 FE 의 상태 배지 분기에 기본 처리가 있는지 확인한다.

**테스트 아이디어**: mail-sync 테스트에서 provider.connect 가 reauth 오류를 던질 때 updateSyncStatus 가 `'reauth_required'` 로 호출되고 던져진 코드가 `MAIL_REAUTH_REQUIRED` 인지 확인한다.

**계약 영향**: additive(새 오류 코드와 lastSyncStatus 값)

---

## be-message-send-1 — confirmed / high / M

**제목**: 전달(forward)하면 원문 본문이 빠지고 사용자 코멘트만 가며, 원문 첨부도 실리지 않음

**위치**: `service/domain/mail/mail-message.ts:533-557`, `mail/widgets/reply/reply-section.tsx:63-77,121`, `mail/features/compose/reply-form.tsx:75-89`, `page/manage/pages/mail-messages.tsx:606-620`

**판정 근거**
- BE: `const body = data.bodyHtml ?? original.bodyHtml ?? original.bodyText ?? ''`(`:546`). bodyHtml 이 있으면 원문을 대체한다. 원문 `attachments` 는 읽지 않고 `attachmentIds`(새 업로드)만 넘긴다(`:549-556`).
- FE: forward 모드에서 `quotedHtml` 은 undefined(`reply-section.tsx:121`)이고, `reply-form.tsx:81-83` 은 항상 `renderEmailHtml(composed)` 를 bodyHtml 로 보낸다. 에디터가 비어 있어도 문자열이 가므로 원문 폴백 경로가 없다.
- `/manage` 전달 폼도 bodyHtml 을 채우면 같은 결과다(`mail-messages.tsx:612`).
- `docs/domains/mail.md:174` 는 "forward 는 원문 인용 + 제목 Fwd:" 라고 적고 있어 의도와 어긋난다.

**수정 계획**
- `mail-message.ts forward`: 원문 본문 = `original.bodyHtml ?? (original.bodyText ? escapeHtml(original.bodyText).replace(/\n/g, '<br/>') : '')`. `forwardBody = \`${data.bodyHtml ?? ''}<br/><br/>---------- Forwarded message ----------<br/>From: ...<br/>Subject: ...<br/><br/>${원문}\``. 필요하면 Date·To 헤더도 추가한다.
- 원문 첨부: `original.attachments`(getById 가 포함해 반환) 중 `!isInline` 인 것을 `downloadAttachment` 와 같은 경로(R2 캐시 우선, 없으면 provider)로 내려받아 `ComposeEmailData.attachments` 에 합친다. 기존 `downloadAttachment(userId, messageId, attachmentId)` 를 재사용하면 소유권 검증·캐시가 그대로 적용된다. `send` 는 `attachmentIds` 가 있으면 `attachments` 를 resolveForSend 결과로 덮어쓰므로(`:483-486`), send 를 수정해 두 목록을 합치도록 한다.
- 부작용: 합산 크기가 Gmail 25MB 한도를 넘으면 발송이 `MAIL_SEND_FAILED` 가 된다. 사전 합산 검사로 명확한 오류를 주는 것을 권한다. 인라인 이미지가 있는 원문은 cid 참조가 깨질 수 있다(IMAP 은 mailparser 가 data URI 로 치환해 저장하므로 영향 적음).
- FE 수정은 필요 없다(코멘트를 bodyHtml 로 보내는 현재 동작이 새 계약 의미와 일치).

**테스트 아이디어**: `tests/service/domain/mail/mail-message.test.ts` 에서 original.bodyHtml='<p>원문</p>', 첨부 1건(isInline=false), data.bodyHtml='<p>코멘트</p>' 로 forward 할 때 provider.sendMessage 에 전달된 bodyHtml 이 코멘트와 원문을 모두 포함하고 attachments 길이가 1인지 확인한다.

**계약 영향**: none(요청 필드 의미를 문서대로 맞춤. 응답 불변)

---

## be-message-send-2 — confirmed / medium / M

**제목**: 첨부의 isInline 판정 오류로 실제 첨부파일이 상세 화면에서 사라짐

**위치**: `service/domain/mail/providers/gmail-helpers.ts:82-91`, `service/domain/mail/providers/imap-provider.ts:268-294`, `service/domain/mail/mail-sync.ts:152`, `mail/features/detail/attachment-list.tsx:53`

**판정 근거**
- Gmail: `isInline: !!contentId`(`gmail-helpers.ts:90`). Content-Disposition 을 보지 않는다. Content-ID 가 붙은 일반 첨부(Outlook/Exchange 등)는 숨겨진다.
- IMAP: `disposition === 'inline'` 이면 isInline(`imap-provider.ts:285`). `Content-Disposition: inline; filename=...` 으로 오는 PDF(Apple Mail 기본 동작)는 숨겨진다.
- FE 는 `!a.isInline` 만 표시한다(`attachment-list.tsx:53`). 본문에 cid 참조가 없으면 사용자가 받을 경로가 없다.
- `hasAttachments` 는 인라인 포함 전체 개수 기준이다(`mail-sync.ts:152`). 서명 로고만 있는 메일에 클립 아이콘이 뜨고 `hasAttachment` 검색도 오염된다.
- 발신 클라이언트 동작에 따라 발생 여부가 갈리지만, 코드상 판정 규칙은 그런 입력에서 확정적으로 숨김을 만든다. severity 는 실제 빈도를 고려해 medium 으로 낮춘다.

**수정 계획**
- 공통 규칙: "본문 HTML 이 `cid:<contentId>` 로 참조하는 이미지"일 때만 isInline=true.
- Gmail(`gmail-helpers.ts getAttachments`): 파트 헤더 `Content-Disposition` 이 `attachment` 면 false. 최종 판정은 `parseMessage`(`gmail-provider.ts:118-148`)에서 `html` 에 `cid:${contentId}` 가 있는지로 확정한다(getAttachments 에 html 을 인자로 넘기거나 parseMessage 에서 후처리).
- IMAP(`imap-provider.ts`): simpleParser 결과의 `parsed.attachments`(각 항목에 `related`/`contentDisposition`/`cid`)를 쓰거나, bodyStructure 기반 판정에 "filename 이 있으면 첨부" 규칙을 더한다. mailparser 는 기본적으로 cid 를 data URI 로 치환하므로 html 문자열 검사로는 판별되지 않는다. `parsed.attachments[].related === true` 를 인라인 기준으로 쓰는 편이 정확하다(part id 매칭은 checksum/size 로).
- `mail-sync.ts:152` 의 `hasAttachments` 를 `msg.attachments.some((a) => !a.isInline)` 로 바꾼다.
- 기존 데이터는 재동기화 전까지 그대로다. 필요하면 일회성 백필 스크립트(`scripts/`)로 보정한다.

**테스트 아이디어**: `gmail-helpers.test.ts` 에서 Content-ID 와 `Content-Disposition: attachment` 를 함께 가진 PDF 파트가 isInline=false 인지, html 이 cid 로 참조하는 image 파트는 true 인지 확인한다. imap-provider 테스트에서 `disposition: 'inline'` + filename 을 가진 PDF 가 false 인지 확인한다.

**계약 영향**: none

---

## be-message-send-3 — confirmed / medium / M

**제목**: Gmail 계정 답장이 같은 스레드로 묶이지 않음(send 요청에 threadId 누락)

**위치**: `service/domain/mail/providers/gmail-provider.ts:494-498`, `service/domain/mail/mail-message.ts:502-531`, `service/domain/mail/mail-provider.ts:73-84`

**판정 근거**: `ComposeEmailData` 에 threadId 가 없고(`mail-provider.ts:73-84`), `reply` 는 `original.threadId` 를 넘기지 않으며(`mail-message.ts:520-530`), Gmail send body 는 `{ raw }` 뿐이다(`gmail-provider.ts:497`). Gmail API 문서는 답장을 스레드에 넣으려면 threadId 지정 + In-Reply-To/References + 제목 일치가 필요하다고 명시한다. 그래서 보낸 답장은 새 threadId 로 생기고 앱 대화 보기(`thread_id` 기준, `compose/mail.ts:575-581`)에서 빠진다. 대화 보기 누락은 기능 저하지만 메일 자체는 정상 발송되므로 severity 를 medium 으로 조정한다.

**수정 계획**
- `mail-provider.ts ComposeEmailData` 에 `threadId?: string` 추가.
- `mail-message.ts reply` 에서 `threadId: original.threadId ?? undefined` 전달.
- `gmail-provider.ts sendMessage`: `body: JSON.stringify(data.threadId ? { raw, threadId: data.threadId } : { raw })`. IMAP provider 는 무시한다.
- 제목은 be-message-send-9 의 Re: 중복 방지를 함께 적용해 원문과 같은 기준 제목을 유지한다.
- 부작용: send 라우트는 body 를 그대로 `send` 에 넘기지만 `mailComposeSchema` 가 threadId 를 받지 않으므로(zod 기본 strip) 외부 입력으로 threadId 가 들어오지 않는다. IMAP 계정의 thread_id(파생값)는 Gmail threadId 형식이 아니지만 IMAP provider 는 무시하므로 문제없다.

**테스트 아이디어**: `gmail-provider.test.ts` 에서 sendMessage({ ..., threadId: 't1' }) 의 fetch body JSON 에 `threadId: 't1'` 이 있는지, mail-message 테스트에서 reply 가 original.threadId 를 sendMessage 에 넘기는지 확인한다.

**계약 영향**: none

---

## be-message-send-4 — confirmed / medium / S

**제목**: 이동·삭제 후 폴더 messageCount/unreadCount 를 재계산하지 않아 사이드바 배지가 원래 값으로 되돌아감

**위치**: `service/domain/mail/mail-message.ts:294-347,349-372`(재계산 없음), `:222-230`(markRead 는 재계산), `route/mail/folder.ts:51-56`, `mail/entities/message/mutations.ts:276-325`

**판정 근거**
- `moveToFolder` 와 `deleteMessages` 는 DB 변경 뒤 `countsByFolder`/`updateFolderCounts` 를 호출하지 않는다. `applyFlagAction`(`:222-230`)과 `markAllRead`(`:281-286`)만 호출한다.
- `GET /api/mail/folders` 는 저장된 `mail_folders.unread_count` 를 그대로 돌려준다(`folder.ts:54-55`).
- FE `useMoveMessages.onSuccess` 는 folderKeys.root 를 무효화해 즉시 재조회하므로 낙관적 값이 옛 저장값으로 되돌아간다(`mutations.ts:296-299`). 삭제는 `refetchType: 'none'` 이라 다음 포커스·마운트 때 되돌아간다(`:320-323`).
- `docs/domains/mail.md:130` 은 "동기화·플래그·이동/삭제 경로가 모두 이것을 쓴다"고 적고 있어 구현과 어긋난다.

**수정 계획**
- `mail-message.ts moveToFolder`: `deps.db.moveMessages(...)` 뒤에 `[...new Set([...msgInfos.map((m) => m.folderId), targetFolderId])]` 에 대해 `countsByFolder` → `updateFolderCounts` 를 `Promise.all` 로 실행한다(applyFlagAction 과 같은 패턴). 이 블록이 세 곳에서 쓰이게 되므로 `recountFolders(folderIds)` 내부 함수로 공통화한다.
- `deleteMessages`: `deps.db.deleteMessages(messageIds)` 뒤에 msgInfos 의 folderId 집합으로 같은 재계산.
- 부작용: 쿼리 수가 폴더 수만큼 늘어난다(대개 1~2).

**테스트 아이디어**: mail-message 테스트에서 move 후 updateFolderCounts 가 출발·도착 폴더 각각으로 호출되는지, delete 후 출발 폴더로 호출되는지 확인한다.

**계약 영향**: none

---

## be-message-send-5 — confirmed / medium / S

**제목**: 전체 읽음(mark-all-read)이 원격 반영을 다 끝낸 뒤에야 DB 를 갱신해 대량 안읽음 폴더에서 시간 초과 시 아무것도 저장되지 않음

**위치**: `service/domain/mail/mail-message.ts:237-289`, `service/domain/mail/providers/gmail-provider.ts:347-355`, `service/domain/mail/providers/imap-provider.ts:127-133`, `compose/mail.ts:773-786`, `vercel.json`(maxDuration 미설정, 감사 R-08 보류)

**판정 근거**
- `getUnreadMessages` 는 상한 없이 전부 읽는다(`compose/mail.ts:773-786`).
- `markAllRead` 는 provider 연결 → 폴더별 `markRead` 를 await 한 뒤(`:261-274`) `updateFlags`(`:276-279`)를 실행한다. Gmail `markRead` 는 메시지마다 `/modify` 를 순차 호출하고(`gmail-provider.ts:348-354`), IMAP 은 UID 마다 STORE 를 보낸다(`imap-provider.ts:129-132`).
- 수천 건이면 함수 실행 시간 한도를 넘겨 프로세스가 끊길 수 있고, 그 경우 DB 갱신 코드에 도달하지 않는다. 상세 조회(`getById`)는 이미 "로컬 우선 + 원격 백그라운드" 패턴을 쓰고 있어 일관성도 어긋난다.
- 수천 건 조건이 필요하므로 severity 는 medium 유지.

**수정 계획**
- 최소안(S): `markAllRead` 의 순서를 바꿔 `updateFlags` + 폴더 카운트 재계산을 먼저 실행하고, 원격 반영은 그 뒤 best-effort 로 실행한다. 응답 지연을 줄이려면 원격 반영을 background 로 돌리되, 서버리스에서 응답 후 실행이 끊길 수 있으므로(R-01) 원격 불일치를 감수할지 결정한다. 기본안은 "DB 먼저, 원격은 await 하되 실패·중단돼도 DB 는 이미 확정".
- 호출 수 절감(별도 결정, P-10·P-11): Gmail `users.messages.batchModify`(최대 1000 id), IMAP `messageFlagsAdd(uids.join(','), ...)` 1회.
- 부작용: 원격 반영이 중단되면 로컬은 읽음, 원격은 일부만 읽음으로 남는다. 다음 동기화에서 Gmail 은 be-sync-account-4 수정이 없으면 되돌아가지 않고, 수정 후에는 원격 상태(안읽음)로 되돌아갈 수 있다. 이 상호작용을 문서에 남긴다.

**테스트 아이디어**: mail-message 테스트에서 provider.markRead 가 영원히 resolve 되지 않는 promise 를 반환해도(또는 throw 해도) updateFlags 가 먼저 호출됐는지 호출 순서를 기록해 확인한다.

**계약 영향**: none

---

## be-message-send-6 — confirmed / medium / M

**제목**: IMAP/SMTP 계정에서 보낸 메일이 보낸편지함에 저장되지 않아 대화 보기에서 내 답장이 빠짐

**위치**: `service/domain/mail/providers/imap-provider.ts:467-497`, `service/domain/mail/mail-message.ts:482-500`

**판정 근거**: `sendMessage` 는 nodemailer `sendMail` 결과만 반환하고 IMAP APPEND 로 Sent 사본을 남기지 않는다. `send` 는 이미 `provider.connect()` 로 IMAP 세션을 연 상태다(`mail-message.ts:490`). 표준 IMAP/SMTP 모델에서는 Sent 사본 저장이 클라이언트 책임이므로, 서버가 자동 저장하지 않는 일반 IMAP 서버(provider='imap')에서는 보낸 메일이 어디에도 남지 않는다. 네이버·Gmail SMTP 처럼 서버가 자동 저장하는 경우는 영향이 없으므로 영향 범위는 서버에 따라 다르다.

**수정 계획**
- `imap-provider.ts sendMessage`: nodemailer `MailComposer`(`nodemailer/lib/mail-composer`)로 같은 옵션의 RFC822 원문을 `build()` 한 뒤, SMTP 로는 `transporter.sendMail({ envelope, raw })` 로 보내고 같은 원문을 `client.list()` 에서 `detectFolderType === 'sent'` 인 mailbox 에 `client.append(path, raw, ['\\Seen'])` 한다. 연결이 없으면(append 불가) 생략한다. append 실패는 `captureException` 후 무시해 발송 성공을 뒤집지 않는다.
- 중복 사본 방지: provider factory 에서 프리셋(naver/daum)은 끄고 `provider==='imap'` 만 켜는 옵션(`ImapProviderDeps.saveSentCopy`)을 둔다. 계정별 설정 컬럼은 스키마 변경이므로 사용자 결정 후 진행한다. 네이버·다음 자동 저장 여부는 실제 계정으로 확인이 필요하다.
- 부작용: 발송 지연이 APPEND 1회만큼 늘어난다.

**테스트 아이디어**: imap-provider 테스트에서 saveSentCopy=true 일 때 sendMessage 후 ImapFlow.append 가 sent mailbox 경로와 `\\Seen` 플래그로 호출되는지, append 가 throw 해도 sendMessage 가 resolve 하는지 확인한다.

**계약 영향**: none(계정별 설정 필드를 추가하면 additive)

---

## be-message-send-7 — confirmed / low / S

**제목**: 일괄 읽음·별표·이동·삭제가 오래된 id 가 하나만 섞여도 전체를 404 로 실패시킴

**위치**: `service/domain/mail/mail-message.ts:205-206,295-296,350-351`, `compose/mail.ts:760-772`

**판정 근거**: 세 경로 모두 `msgInfos.length !== messageIds.length` 면 `MAIL_MESSAGE_NOT_FOUND` 를 던진다. `getAccountIdsByMessageIds` 는 존재하고 소유한 행만 돌려주므로, 백그라운드 동기화로 지워진 행(be-sync-account-2 의 계정 단위 삭제, 중복 행 정리 `compose/mail.ts:312-314`) 하나가 섞이면 나머지도 반영되지 않는다. 요청에 같은 id 가 중복돼도 같은 오류가 난다.

**수정 계획**
- 세 경로에서 `if (msgInfos.length === 0) throw createAppError('MAIL_MESSAGE_NOT_FOUND')` 로 바꾸고, 이후 처리는 `msgInfos.map((m) => m.messageId)` 를 대상으로 한다(`updateFlags`·`moveMessages`·`deleteMessages` 에 원 요청 messageIds 대신 찾은 id 를 넘긴다).
- 소유하지 않은 id 와 사라진 id 를 구분하지 않는다(현재 쿼리로는 구분 불가). 소유하지 않은 id 는 조용히 무시되므로 보안상 정보 노출은 없다.
- 응답 형태(`{updated:true}` 등)는 유지한다.
- 부작용: 일부만 반영돼도 성공 응답이 된다. FE 는 성공 후 목록을 무효화하므로 표시가 곧 맞춰진다.

**테스트 아이디어**: mail-message 테스트에서 messageIds [1,2] 중 getAccountIdsByMessageIds 가 1만 돌려줄 때 markRead 가 throw 하지 않고 updateFlags([1], ...) 로 호출되는지, 0건이면 404 인지 확인한다.

**계약 영향**: none

---

## be-message-send-8 — confirmed / low / S

**제목**: text/plain 파트가 없는 Gmail HTML 전용 메일은 본문 검색에 걸리지 않음

**위치**: `service/domain/mail/providers/gmail-helpers.ts:51-70`, `service/domain/mail/providers/gmail-provider.ts:122,138-139`, `compose/mail.ts:618-635`

**판정 근거**: `getBody` 는 text/plain 파트가 없으면 text 를 null 로 두고, `parseMessage` 는 그대로 `bodyText: text` 로 저장한다. 검색은 FULLTEXT(subject, body_text) 또는 LIKE(subject/body_text/snippet)만 본다. IMAP 은 mailparser 가 html 에서 text 를 만들어 주므로(`imap-provider.ts:263-265`) provider 별로 결과가 다르다.

**수정 계획**: `gmail-provider.ts parseMessage` 에서 `bodyText: text ?? (html ? htmlToPlainText(html) : null)`(`htmlToPlainText` 는 이미 import 돼 있다, `:13`). snippet 은 Gmail 값 유지. 기존 행은 재동기화 또는 일회성 백필로 보정한다.

**테스트 아이디어**: gmail-provider 테스트에서 payload 가 text/html 파트만 가질 때 fetchMessages 결과 bodyText 가 HTML 태그 없는 텍스트인지 확인한다.

**계약 영향**: none

---

## be-message-send-9 — confirmed / low / S

**제목**: 답장·전달 제목에 Re:/Fwd: 접두가 계속 중복됨

**위치**: `service/domain/mail/mail-message.ts:524,553`

**판정 근거**: `Re: ${original.subject ?? ''}`, `Fwd: ${original.subject ?? ''}` 로 무조건 붙인다.

**수정 계획**: 파일 상단에 `REPLY_PREFIX_PATTERN = /^(re|회신|답장)\s*:/i`, `FORWARD_PREFIX_PATTERN = /^(fwd?|전달)\s*:/i` 상수를 두고, 원문 제목(trim)이 패턴에 맞으면 접두를 붙이지 않는다. 두 곳에서만 쓰이므로 인라인 조건으로 충분하다.

**테스트 아이디어**: mail-message 테스트에서 subject 'RE: 회의' 에 reply 하면 sendMessage 의 subject 가 'RE: 회의' 그대로, 'Fwd: a' 를 forward 하면 'Fwd: a' 인지 확인한다.

**계약 영향**: none

---

## be-message-send-10 — confirmed / low / S

**제목**: 첨부 다운로드 응답의 Content-Disposition 이 퍼센트 인코딩 filename 이라 /manage 직접 링크에서 한글 파일명이 깨짐

**위치**: `route/mail/message.ts:324-331`, `page/manage/pages/mail-messages.tsx:334`, `mail/features/detail/attachment-list.tsx:57-70`

**판정 근거**: 헤더가 `attachment; filename="${encodeURIComponent(data.filename)}"` 다. RFC 6266 상 일반 filename 은 퍼센트 디코딩 대상이 아니므로 브라우저에 따라 `%EB%B3%B4...pdf` 로 저장된다. `/manage` 는 이 URL 을 `<a href>` 로 직접 연다. 메일 웹앱은 blob + `anchor.download = attachment.filename` 으로 이름을 지정하므로 영향이 없다.

**수정 계획**: `route/mail/message.ts` 의 헤더를 `attachment; filename="${asciiFallback}"; filename*=UTF-8''${encodeURIComponent(data.filename)}` 로 바꾼다. `asciiFallback = data.filename.replace(/[^\x20-\x7e]/g, '_').replace(/["\\]/g, '_')`. 헤더 인젝션 방지를 위해 CR/LF 도 '_' 로 치환한다(`sanitizeHeaderValue` 재사용 가능).

**테스트 아이디어**: `tests/route/mail/message.test.ts` 에서 filename '보고서.pdf' 첨부를 반환하는 stub 으로 GET 해 Content-Disposition 에 `filename*=UTF-8''%EB%B3%B4%EA%B3%A0%EC%84%9C.pdf` 와 ASCII fallback 이 함께 있는지 확인한다.

**계약 영향**: none
