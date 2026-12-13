# 2026-12-13 메일 점검 결함 수정 결과 (백엔드)

> 기준: 2026-12-13, 커밋 `b586bf3` · `04e80fe` · `a8c5f14`. 다루는 코드: `service/domain/mail/**`, `compose/mail.ts`, `dto/mail/**`, `route/mail/**`, `lib/mail-utils.ts`, `page/manage/pages/mail-accounts.tsx`, `page/admin/flash.ts`. 이 문서는 수정 워크플로의 보고(BE-2 · BE-3 의 fixed · notFixed · verification · concerns, 리뷰, minor, 보수 단계)와 후속 보완 내용을 정리한 것이다. 코드를 다시 읽어 확인한 것은 아니다. 확인하지 못한 것은 "미확인" 으로 적었다.

검증 보고서: [audit-verified-be.md](./audit-verified-be.md). 프런트 쪽 결과는 `/Users/hyunseokbyun/development/mail/docs/quality-assurance/2026-12-13-audit/fix-result.md` 에 있고, 계약 K-1 ~ K-7 정본은 같은 폴더의 `fix-plan.md` 1절이다. 이 문서의 "배포 순서" 와 프런트 문서 7절이 서로 대응한다.

## 1. 요약

점검이 확정한 백엔드 결함(`be-sync-account-*`, `be-message-send-*`)을 묶음 BE-1 ~ BE-3 으로 순차로 고치고, 리뷰의 minor 지적 일부를 후속으로 보완했다. 사용자 결정이 필요한 4건(3절)은 고치지 않았다.

| 지표 | 변경 전 | 변경 후 |
| --- | --- | --- |
| `bunx tsc --noEmit` 오류 | 미확인 | 0 |
| `bun test` 전체 | 3437 통과 | 3577 통과, 0 실패 |

- 커밋: `b586bf3`(계정 순서 저장: `sort_order` 컬럼과 엔드포인트), `04e80fe`(결함 수정), `a8c5f14`(도메인 · 계약 · 스키마 반영 이력 · 버그 기록 문서).
- 프로덕션 `db:push`(`mail_accounts.sort_order`)는 2026-12-13 에 사용자가 실행해 반영됐다.
- 보수 단계가 한 번 돌린 전체 `bun test` 는 3566 통과, 0 실패였고(`prettier --check` 는 바뀐 코드 · 테스트 36개 파일 통과), 이후 후속 보완을 더한 최종 수치가 3577 이다.
- `tsconfig` 가 `tests` 를 제외하므로 테스트 파일은 `tsc` 타입 검사를 받지 않는다.
- 실제 Gmail · IMAP 서버로는 검증하지 못했다. 테스트는 전부 `fetch` · `imapflow` 모의다.
- 프런트와 맞출 계약: K-1(계정 순서), K-2(`markRead=false`), K-3(`contentId`, `isInline`), K-4(전달 본문 조립), K-5(Gmail 스레드), K-6(`displayName: null`), K-7(임시보관 `accountId`).

## 2. 묶음별 수정

계약 영향 열은 [fix-plan.md](/Users/hyunseokbyun/development/mail/docs/quality-assurance/2026-12-13-audit/fix-plan.md) 1절의 K 번호다.

### BE-1 계정 순서

| ID | 한 줄 요약 | 계약 영향 |
| --- | --- | --- |
| BE-1 | `mail_accounts.sort_order` 를 추가하고 `PUT /api/mail/accounts/order`(바디 `{ accountIds }`, 응답 `{ updated: true }`)를 만들었다. `GET /api/mail/accounts` 는 `sort_order asc, id asc` 로 돌려준다. 계약 기준의 서술이며 구현 상세는 수정 워크플로 JSON 에 없다. 사전 조사: `account-order-notes.md` | K-1 |

### BE-2 동기화 · 프로바이더 · 계정

| ID | 한 줄 요약 | 계약 영향 |
| --- | --- | --- |
| `be-sync-account-1` | IMAP 클라이언트를 만들 때 `error` 리스너(`captureException`)를 달아, 연결된 뒤 소켓 오류나 타임아웃이 나도 uncaught exception 으로 프로세스가 죽지 않는다. `connect` · `testConnection` 이 같은 `createClient` 를 쓴다 | 없음 |
| `be-sync-account-2` | Gmail 라벨 제거와 실제 삭제를 분리했다. 삭제는 `messagesDeleted` 와 재조회 404 만 계정 범위로 지운다. 라벨이 빠진 메일은 현재 라벨로 판정해 남은 동기화 폴더가 있으면 같은 PK 로 `folder_id` 만 옮기고(휴지통 > 스팸 > id 가 가장 작은 폴더), 옮길 곳이 없거나 대상에 같은 행이 있으면 그 행만 지운다. 새 `relocateMessagesFromFolder` 가 한 트랜잭션에서 `FOR UPDATE` 로 처리하고 커서는 반영이 끝난 뒤 저장한다 | 없음 |
| `be-sync-account-3` | 안전한 부분만: IMAP `fetchFolders` 가 `\Noselect` · `\NonExistent` 를 빼고, `syncAccount` · `syncHistorical` 이 방금 받은 원격 폴더 집합에 있는 DB 폴더만 동기화한다. 사라진 폴더의 DB 행 삭제와 `uidValidity` 처리는 하지 않았다 | 없음 |
| `be-sync-account-4` | history 의 `labelsAdded` · `labelsRemoved` 에 `UNREAD` · `STARRED` 가 있으면 그 메일을 다시 조회해 upsert 하여 `isRead` · `isStarred` 가 갱신된다 | 없음 |
| `be-sync-account-6` | 증분 동기화의 `fetchMessagesBatch` 가 `Gmail API error 404` 만 건너뛰고 429 · 5xx · 네트워크 · 파싱 오류는 다시 던져 그 폴더가 실패하고 커서가 전진하지 않는다. history 404 · 400 폴백은 history 페이지 조회에만 걸리게 좁혔다 | 없음 |
| `be-sync-account-7` | `generateAuthUrl` 에 `include_granted_scopes=true` 를 더하고, `upsertAccount` 가 트랜잭션 안에서 기존 `scope` 와 응답 값의 합집합을 쉼표로 이어 저장한다 | 없음 |
| `be-sync-account-9` | `/manage` 연결 테스트가 실패하면 `?flash=err&code=connection_failed` 로 303 하고 공용 `FLASH_ERROR_MESSAGE` 에 문구를 더했다. API 응답은 그대로다 | 없음 |
| K-6 | `mailAccountUpdateSchema.displayName` 을 `nullable().optional()` 로, 서비스 입력을 `string \| null` 로 바꿨다. `null` 이면 이름을 지우고 생략하면 그대로다 | K-6 |
| docs | 동작 변화를 `mail.md` · `api-endpoints.md` · `consumer-contracts.md` · `manage-features.md` 에 반영하고 항목별 버그 기록(`docs/bug/2026-12-13-mail-audit-sync-fixes.md`)을 쓰고 bug index 에 한 줄을 더했다. 감사표 D-06 상태를 바로잡았다 | 없음 |

### BE-3 메시지 · 발송 · 첨부

| ID | 한 줄 요약 | 계약 영향 |
| --- | --- | --- |
| `be-message-send-1` | 전달 본문을 서버가 항상 `보낸 bodyHtml(없으면 빈 문자열) + Forwarded 머리 + 원문 본문` 순서로 조립하고(텍스트 전용 원문은 이스케이프), 원문 첨부를 `downloadAttachment` 로 하나씩 받아 함께 싣는다. 본문이 `cid:` 로 참조하는 파트는 같은 Content-ID 를 달아 Gmail 은 `multipart/related`(첨부가 있으면 `mixed` 로 감쌈), IMAP 은 nodemailer `cid` 로 보낸다. 업로드와 원문 첨부의 합이 25MB(`ATTACHMENT_MAX_SIZE`)를 넘으면 `MAIL_UPLOAD_TOO_LARGE`(413), 원문 첨부 하나라도 받지 못하면 아무것도 보내지 않고 `MAIL_ATTACHMENT_DOWNLOAD_FAILED`(502) | K-4 |
| `be-message-send-2` | `isInline` 을 본문이 `cid:` 로 참조하는 파트일 때만 true 로 한다(Gmail: Content-ID + disposition 이 `attachment` 아님 + `cid:` 참조. IMAP: mailparser 의 `related && cid`). `hasAttachments` 는 인라인이 아닌 첨부가 있을 때만 true 이고 Content-ID 가 없으면 `''` 가 아니라 null 로 저장한다. 응답 스키마에 `contentId: string \| null` 추가. 새 helper `extractReferencedContentIds` | K-3 |
| `be-message-send-3` | 내부 타입 `ComposeEmailData` 에 `threadId` 를 더해 reply 가 원문 `threadId` 를 넘기고, Gmail 은 `{ raw, threadId }` 로 보내 같은 스레드에 붙인다. IMAP 은 무시한다. 외부 스키마에는 노출하지 않는다 | K-5 |
| `be-message-send-9` | 원문 제목이 이미 `Re` · `회신` · `답장` 또는 `Fwd` · `전달` 접두로 시작하면 접두를 다시 붙이지 않는다(대소문자 · 콜론 앞 공백 무시). `Fwd: x` 에 답장하면 `Re: Fwd: x` | K-5 |
| `be-message-send-4` | 이동 · 삭제가 원본 폴더(이동은 대상 폴더도)의 카운트를 다시 센다. 읽음 · 안읽음 · 전체 읽음 경로도 같은 `recountFolders` 를 쓴다 | 없음 |
| `be-message-send-5` | 전체 읽음이 DB 갱신과 카운트 재계산을 먼저 하고 원격 갱신을 기다린다. 원격 실패는 `captureException` 으로 남기고 응답은 성공이다 | 없음 |
| `be-message-send-7` | 읽음 · 안읽음 · 별표 · 별표 해제 · 이동 · 삭제가 id 가 하나도 없을 때만 404 를 내고 실제로 찾은 id 만 처리한다. 중복 id 도 실패하지 않는다 | 없음 |
| `be-message-send-8` | Gmail `parseMessage` 가 HTML 전용 메일의 `bodyText` 를 HTML 에서 만든다(`text ?? htmlToPlainText(html)`). `snippet` 은 Gmail 값 그대로 | 없음 |
| `be-message-send-10` | 첨부 내려받기가 `Content-Disposition: attachment; filename="<ASCII 대체>"; filename*=UTF-8''<RFC 5987>` 를 보낸다. ASCII 대체는 비ASCII · CR/LF · `"` · `\` 를 `_` 로 바꾼다 | 없음 |
| K-2 | `GET /api/mail/messages/:messageId` 가 쿼리 `markRead`(`z.stringbool`, `true`/`false` 만, 기본 true)를 받고 `false` 면 읽음 처리하지 않는다. 그 밖의 값은 400. 내부 호출(reply · forward · 첨부)은 기본값을 유지한다 | K-2 |
| K-7 | `mailDraftUpdateSchema` 에 선택 `accountId` 를 더했다. 현재 계정과 다르면 `accountService.getById` 로 소유를 확인(아니면 `MAIL_ACCOUNT_NOT_FOUND` 404)하고 대상 계정의 drafts 폴더로 `account_id` · `folder_id` · `from_address` 를 한 UPDATE 로 바꾸며 두 폴더의 카운트를 다시 센다 | K-7 |
| docs | `mail.md` · `api-endpoints.md` · `consumer-contracts.md` 에 반영하고 버그 기록(`docs/bug/2026-12-13-mail-audit-message-fixes.md`)과 bug index 를 더했다. 보수 단계가 `lib-utilities.md`(`extractReferencedContentIds` 추가, `htmlToPlainText` 누락 보충, export 수를 10종에서 13종으로)와 `api-endpoints.md` · `consumer-contracts.md` 의 어긋난 서술 3곳을 고쳤다 | 없음 |

### 후속 보완 (JSON 에 없음)

백엔드 리뷰의 minor 5건 가운데 3건과 그에 딸린 한 건을 고쳤다. 5절 표에 항목별 상태가 있다.

| ID | 한 줄 요약 | 계약 영향 |
| --- | --- | --- |
| 후속 1 | Gmail 증분 동기화에서 일시 오류(401 · 403 · 429 · 5xx · 네트워크)만 그 폴더를 실패시키고, 메시지마다 같은 결과가 나는 오류(그 밖의 4xx, 응답 파싱, `parseMessage` 예외)는 기록한 뒤 그 메시지만 건너뛴다 | 없음 |
| 후속 2 | 계정이 섞인 메일 이동을 `MAIL_FOLDER_NOT_FOUND` 로 거부한다(프런트 `fe-list-detail-3` 의 백엔드 부분) | 없음 |
| 후속 3 | 목록 · 검색 정렬 끝에 `id desc` 를 더해 같은 시각 메일의 순서를 고정했다(프런트 `fe-list-detail-6` 의 백엔드 부분) | 없음 |
| 후속 4 | 전달 크기 검사에 본문 바이트를 더했고, 첨부 헤더의 파일 이름에서 따옴표 · 역슬래시를 치환하며, `multipart/related` 에 `type` 파라미터를 넣었다 | K-4 |

## 3. 사용자 결정이 필요한 미룬 항목

| ID | 무엇인가 | 왜 미뤘나 | 결정할 것 |
| --- | --- | --- | --- |
| `be-sync-account-5` | IMAP 증분 동기화가 다른 기기에서 한 삭제 · 이동 · 읽음을 반영하지 않는다 | 구조 변경(L)이고 2026-09 감사의 보류 항목 P-10(IMAP 호출 범위)과 겹친다 | IMAP 동기화 구조를 바꿀지, P-10 과 묶어 처리할지, 허용할 서버 호출량 |
| `be-sync-account-3` 의 사라진 폴더 행 삭제 | 원격에서 사라진 폴더의 DB 행을 지우는 일(와 `uidValidity` 처리). 지금은 동기화 대상에서만 빠지고 행은 `GET /api/mail/folders` 에 계속 보인다 | 폴더 행을 지우면 cascade 로 그 폴더의 메일 행이 함께 지워진다 | 삭제할지, 삭제한다면 메일 행을 어떻게 할지(함께 삭제 · 다른 폴더로 이동 · 보존). `uidValidity` 변경을 어떻게 다룰지 |
| `be-sync-account-10` | 재인증 필요 상태를 별도 오류 코드 · 상태 값으로 구분하는 일 | `lastSyncStatus` 에 새 값이 생기고 새 오류 코드가 필요하다. 프런트 재연결 안내와 함께 설계해야 한다 | 새 상태 값과 오류 코드의 이름, 프런트 재연결 안내를 같이 설계할지 |
| `be-message-send-6` | IMAP/SMTP 계정의 보낸 메일을 보낸편지함에 저장(APPEND)하는 일 | 서버가 자동 저장하는 프로바이더에서는 중복이 생긴다. 프로바이더별 정책이 필요하다 | 프로바이더별로 APPEND 를 할지 말지(자동 저장하는 서버 목록과 판별 방법) |

`be-sync-account-8`(백엔드 차단)도 이번에 제외했고 프런트(G1)에서만 고쳤다.

## 4. 배포 뒤 실제 서버 확인 체크리스트

수정은 모의 응답 테스트로만 검증했다. 배포 뒤 실제 계정으로 확인한다. 완료한 항목은 체크한다.

### 스키마

- [x] `mail_accounts.sort_order` 반영(2026-12-13, 사용자가 `bun run db:push` 실행)

### Gmail 동기화

- [ ] Gmail 웹에서 메일을 보관하면 받은편지함 행만 빠지고 다른 폴더의 행은 남는지(`be-sync-account-2`)
- [ ] Gmail 에서 라벨을 INBOX 에서 Work 로 옮기면 같은 행(같은 PK)이 Work 폴더로 가는지
- [ ] 전제 확인: `history.list` 를 `labelId` 로 걸러도 그 라벨이 빠진 기록(`labelsRemoved`)이 돌아오는지. 이 전제는 이번 변경 전부터 기대던 동작이며 실제 API 로 확인하지 않았다. 틀려도 잘못 삭제되지는 않지만 이동이 반영되지 않을 수 있다
- [ ] 휴대폰에서 읽음 · 별표를 바꾸면 `is_read` · `is_starred` 가 반영되는지(`be-sync-account-4`)
- [ ] 이동한 폴더의 카운트가 다시 계산되는지(`relocateMessagesFromFolder` 가 행이 옮겨 간 폴더도 센다)
- [ ] 동기화 지연과 lock wait: `relocateMessagesFromFolder` 가 보조 인덱스 `(account_id, remote_message_id)` 에 `SELECT ... FOR UPDATE` 를 건다. 2026-09-07 lock wait 사고가 있었으므로 `/admin/logs` 로 동기화 지연을 지켜본다(교착 경로는 확인되지 않았다)
- [ ] 새 쿼리가 `idx_mail_messages_account_remote` 를 타는지 실제 DB 에서 `EXPLAIN` 으로 확인(리뷰는 코드로만 확인했다)
- [ ] Gmail 호출 수 증가: 라벨 제거와 `UNREAD` · `STARRED` 변화마다 `messages.get` 이 한 번 더 나간다. 동시성은 폴더 병렬 x 15 그대로다
- [ ] `/admin/logs` 에서 `MAIL_PROVIDER_ERROR` 가 늘었는지(`be-sync-account-6`). 일시 오류(429 · 5xx 등)가 이제 폴더 동기화 실패로 보여 프런트 `syncFailed` 토스트가 늘 수 있다. 특정 메시지가 계속 5xx 를 내면 그 폴더 커서가 전진하지 못할 수 있으니 Sentry 나 `mail_sync_logs` 로 확인한다

### Gmail 발송 · 전달 · 첨부

- [ ] Gmail 계정의 답장이 같은 스레드에 붙는지(`threadId` 를 `{ raw, threadId }` 로 보내는 요청을 실제 Gmail API 로 확인한 적이 없다)
- [ ] 인라인 이미지와 PDF 가 있는 메일을 전달하면 `multipart/related`(첨부가 있으면 `mixed` 로 감쌈)로 가서 받는 쪽에서 본문 이미지와 첨부가 올바르게 보이는지. `type` 파라미터를 넣은 뒤에도 실제 렌더링은 확인하지 않았다
- [ ] 한글 파일 이름 첨부를 내려받으면 이름이 깨지지 않는지(`filename*=UTF-8''...`)
- [ ] 제목에 이미 `Re:` / `Fwd:` 가 있는 메일에 답장 · 전달하면 접두가 중복되지 않는지
- [ ] 전달에서 413 `MAIL_UPLOAD_TOO_LARGE` · 502 `MAIL_ATTACHMENT_DOWNLOAD_FAILED` 가 나오는 경우 프런트가 오류 메시지 토스트를 보여 주는지(프런트 G3 대응은 미확인)
- [ ] 프런트의 전달이 원문을 `bodyHtml` 에 넣지 않는지(프런트 보고는 본문 조각만 보낸다고 함. 실서버 미확인. `/manage` 전달 폼은 코멘트만 보내 문제없다)
- [ ] 첨부가 많은 메일의 전달이 느리지 않은지. 원문 첨부를 하나씩 순서대로 내려받고(R2 캐시가 없으면 IMAP 로그인이 첨부마다 1회) mail 프런트의 30초 제한에 걸릴 수 있다
- [ ] 상세 조회의 `markRead=false` 가 실제로 읽음 처리를 하지 않는지(K-2)
- [ ] 계정을 바꾼 임시보관 저장 뒤 두 폴더의 카운트와 보낸 사람이 맞는지(K-7)

### IMAP · /manage

- [ ] IMAP 계정에서 `\Noselect` 폴더가 동기화 대상에서 빠지고 나머지 폴더 동기화가 정상인지(`be-sync-account-3`)
- [ ] IMAP 연결 뒤 소켓 오류나 타임아웃이 나도 프로세스가 죽지 않는지(`be-sync-account-1`)
- [ ] `/manage` 연결 테스트가 실패하면 `connection_failed` 오류 표시가 뜨는지(`be-sync-account-9`)
- [ ] IMAP 메일을 전달하면 본문 이미지가 첨부로도 한 번 더 실리는지, 이미지가 많은 메일이 25MB 한도(413)에 걸리는지(5절)

### 기존 데이터 · 계정 연결

- [ ] 기존 행의 `isInline` · `hasAttachments` · `contentId` · Gmail HTML 전용 메일의 `bodyText` 가 재동기화 뒤에 바로잡히는지. 백필은 하지 않았다
- [ ] 메일 OAuth 를 다시 연결한 뒤 `account.scope` 가 쉼표로 정규화되고 드라이브의 `LIKE '%drive.file%'` 조회가 계속 되는지
- [ ] 개발 환경의 `/docs` 에서 `z.stringbool` 로 만든 `markRead` 쿼리 스키마 때문에 OpenAPI 생성(`generateSpecs`)이 깨지지 않는지(프로덕션에서는 돌지 않고 테스트도 없어 미확인)

## 5. 남은 위험과 한계

### 5.1 리뷰 minor 5건의 처리 상태

| 번호 | ID | 내용 | 상태 |
| --- | --- | --- | --- |
| 1 | `be-sync-account-6` | `parseMessage` 예외 · JSON 파싱 오류까지 다시 던져, 메시지 하나가 계속 실패하면 그 폴더가 history 만료까지 매 회차 실패하고 커서가 전진하지 않음 | 해결(후속 1). 단, 후속 1 의 규칙에서도 5xx 는 폴더 실패이므로 같은 메시지가 계속 5xx 를 내면 그 폴더가 정체될 수 있다 |
| 2 | `be-sync-account-2` | `syncFolder` 의 `removedCount` 가 실제로 지운 행 수가 아니라 계획 건수라 동기화 응답의 `deleted` 와 `mail_sync_logs.messagesDeleted` 가 부풀 수 있음 | 남음. 응답 모양과 프런트 토스트(`added` 만 읽음)에는 영향이 없다. 고치려면 `relocateMessagesFromFolder` 가 지운 행 수(`deleteIds.length`)를 돌려주고 `MailSyncDb` 타입을 `Promise<{ deleted: number }>` 로 바꾼다 |
| 3 | `be-message-send-1` | IMAP 메일을 전달하면 본문 이미지가 첨부로도 한 번 더 실림. mailparser 가 저장 HTML 의 `cid:` 를 data URI 로 바꿔 두어 참조를 못 찾고 `isInline=true` 파트를 일반 첨부로도 보냄. 본문의 data URI 는 25MB 검사에 잡히지 않았음 | 부분 해결. 후속 4 가 크기 검사에 본문 바이트를 더해 한도 초과가 413 대신 SMTP 거절 502 로 나오는 경로는 줄었다. 중복 첨부 자체는 남음. 고치려면 결정이 필요하다: (A) `isInline=true` 이면서 `cid:` 로 참조되지 않는 파트를 건너뛰기(잘못된 `isInline` 의 기존 Gmail 행도 건너뛰게 됨), (B) 지금 동작 유지. 결정은 `docs/acknowledge` 에 기록 |
| 4 | `be-message-send-1` | `multipart/related` 에 RFC 2387 의 `type` 파라미터가 없음 | 해결(후속 4) |
| 5 | `be-message-send-1` | 외부 발신자 메일의 파일 이름이 MIME 헤더의 `name="..."` · `filename="..."` 로 들어가는데 `"` 를 이스케이프하지 않아 따옴표 인용이 깨질 수 있음 | 해결(후속 4: 따옴표 · 역슬래시 치환). 비ASCII 이름을 RFC 2231 로 인코딩하는 일은 이번에 하지 않았다(업로드 때부터 원시 UTF-8) |

### 5.2 concerns 에서 남은 것

| 영역 | 내용 |
| --- | --- |
| 실제 서버 미검증 | Gmail `history` 의 `labelId` 필터 전제, `multipart/related` 구조, `threadId` 포함 전송 본문, 429 재시도 경로 모두 실제 API 로 확인하지 못했다 |
| Gmail 일시 오류 | 429 · 5xx 가 폴더 동기화 실패(`MAIL_PROVIDER_ERROR`)로 드러나 프런트 `syncFailed` 토스트가 늘 수 있다. 라벨 제거 · 읽음 · 별표 변화마다 `messages.get` 이 한 번 더 나간다 |
| 잠금 | `relocateMessagesFromFolder` 의 `FOR UPDATE`. 대상은 라벨이 빠진 소수 id 이고 트랜잭션이 짧지만 폴더 병렬 동기화 중 같은 계정의 upsert · INSERT 가 잠깐 기다릴 수 있다 |
| 알려진 한계(문서화됨) | `labelsAdded` 는 행의 폴더를 옮기지 않는다. 동기화 삭제 경로(`deleteMessagesByRemoteIds`, relocate)는 R2 첨부 캐시를 지우지 않는다(기존 한계). 원격에서 사라진 폴더 행은 `GET /api/mail/folders` 에 계속 보인다 |
| OAuth scope | 구분자가 공백에서 쉼표로 바뀌었다. 기존 공백 저장 값은 다음 메일 OAuth 연결 때 정규화된다. `parseStoredScopes` 와 `LIKE '%drive.file%'` 와는 호환된다 |
| 전달 | 첨부를 하나씩 순서대로 내려받아 첨부가 많으면 느리다. 첨부 하나라도 받지 못하면 전달 전체가 502 로 실패한다(이전에는 첨부 없이 성공했을 수 있다). 413 · 502 응답이 새로 생겼다. IMAP 메일 본문 이미지의 중복 첨부는 5.1 의 3번 |
| 기존 행 | `isInline` · `hasAttachments` · `bodyText` · `contentId`(Gmail 은 `''`)는 재동기화 전까지 옛 값이다. 증분 동기화는 오래된 메일을 다시 받지 않고 백필도 하지 않았으므로 프런트 완화(본문이 참조하지 않는 인라인도 표시)가 기존 데이터에 계속 필요하다 |
| 전체 읽음 | DB 를 먼저 확정하므로 원격 반영이 중간에 끊기면(예: 함수 시간 제한) 로컬은 읽음, 서버는 일부 안읽음으로 어긋난다. Gmail 동기화는 history 의 `UNREAD` 라벨 변경만 다시 읽으므로 원격 변경이 없으면 로컬 읽음이 유지된다 |
| `be-message-send-7` | 일부 id 가 없으면 부분 처리하고 성공 응답을 돌려준다. 소유하지 않은 id 는 조용히 건너뛴다(정보 노출 없음) |
| K-2 | `z.stringbool` 을 썼는데 같은 파일의 기존 쿼리 불리언 6개는 `z.enum(['true','false']).transform` 패턴이라 스타일이 섞였다. `hono-openapi` 의 `/docs` 생성 호환은 미확인 |
| K-7 | `thread_id` · `in_reply_to` · `references_header` 는 계정과 함께 옮기지 않는다. 다른 계정으로 옮긴 답장 임시보관은 원래 계정의 스레드 값을 가진다 |
| 코드 주석 | `markAllRead` 에 붙어 있던 기존 주석 하나를 그 함수를 고치면서 지웠다 |

## 6. 테스트 부채

| 완료 | 항목 | 재현 조건 | 생략 이유 | 남은 위험 | 필요해지는 시점 |
| --- | --- | --- | --- | --- | --- |
| [ ] | 실제 Gmail · IMAP 서버 검증 전체 | 4절의 항목 | 금지 사항이었고 테스트는 `fetch` · `imapflow` 모의 | 실서버 고유의 응답 · 구조 차이로 동작이 다를 수 있음 | 배포 직후 스모크 |
| [ ] | 429 재시도 경로 | Gmail 이 429 를 돌려줄 때 재시도 대기(1 · 2 · 3초) 뒤 던져지는 동작 | 대기 시간 때문에 단위 테스트로 직접 재현하지 않음. 재시도가 끝난 뒤에는 503 과 같은 경로로 던져지고 503 · 네트워크 오류 · 400 은 테스트로 덮음 | 429 고유 분기가 어긋나도 테스트가 못 잡음 | `be-sync-account-6` 주변을 다시 고칠 때 |
| [ ] | OpenAPI 생성(`generateSpecs`)과 `z.stringbool` | 개발 환경에서 `/docs` 스펙 생성 | 테스트가 덮지 않고 프로덕션에서는 돌지 않음 | `markRead` 쿼리 스키마 때문에 `/docs` 가 깨질 수 있음 | 개발 환경 `/docs` 를 열어 볼 때 |
| [ ] | `relocateMessagesFromFolder` 의 인덱스 사용과 동시 실행 | 폴더를 병렬로 동기화하면서 같은 계정의 upsert 가 겹침, 실제 DB `EXPLAIN` | 모의 DB 테스트만 있음. 리뷰는 코드 검토로 판단했고 `READ COMMITTED` 에서 unique 충돌이 나면 그 폴더가 실패하고 커서가 유지되어 다음 회차에 다시 처리된다고 봄(실DB 실행은 미확인) | 락 대기나 풀 스캔 | 배포 뒤 lock wait · 동기화 지연이 보일 때 |
| [ ] | Gmail `multipart/related` 구조와 `threadId` 전송 | 인라인 이미지 + PDF 전달, 답장의 스레드 연결 | 테스트는 구조만 확인하고 실제 API · 실제 렌더링은 확인하지 못함(`type` 파라미터 케이스는 후속에서 더함) | 받는 쪽 클라이언트에서 이미지가 첨부로 보이거나 스레드가 갈라질 수 있음 | 배포 뒤 4절 확인 때 |
| [ ] | 테스트 파일 타입 검사 | `tsc` 가 `tests` 를 보지 않음 | `tsconfig` 가 `tests` 를 제외 | 테스트 코드의 타입 오류가 CI 에 안 잡힘 | 테스트를 크게 고칠 때 |
| [ ] | `removedCount`(`deleted` 건수)가 계획 건수인 점 | 행이 이미 다른 폴더에 있는 메일이 INBOX 에서 빠져 보관될 때 `deleted` 가 1 늘지만 지운 행은 없음 | 5.1 의 2번을 고치지 않음 | 동기화 로그의 삭제 건수가 부풀어 보임 | 로그의 삭제 건수를 지표로 쓰기 시작할 때 |

## 7. 범위 밖 보고만

| 항목 | 내용 |
| --- | --- |
| drive 첨부 내려받기 | `route/drive/asset.ts` 의 `Content-Disposition` 이 같은 퍼센트 인코딩 파일 이름 문제를 가진다. 이번 범위 밖이라 고치지 않았다 |
| `/manage` 계정 수정 폼 | 빈 이름을 여전히 "바꾸지 않음"(`undefined`)으로 보낸다. K-6 은 API 에만 적용됐다. `/manage` 에서도 이름 지우기가 필요하면 따로 결정해야 한다 |
| 프런트 daum 프리셋 | 프런트 daum 프리셋 SMTP 포트가 587, 백엔드 프리셋이 465 로 다르다. 프런트가 포트를 항상 보내므로 daum 계정은 587 로 저장된다. 발송이 되는지는 미확인 |
| 문서 정합 | `consumer-contracts.md` 의 줄 번호 참조(`mail-message.ts:133-134`, `:149-150` 등)는 이번 변경 전부터 코드와 맞지 않았다. `docs/domains/mail.md` 주의사항의 "`mail_messages` unique 변경은 DB 에 아직 반영되지 않았다" 는 2026-09-07 프로덕션 반영 기록과 어긋날 수 있어 확인이 필요하다 |
| 작업 환경 | llm-rules PostToolUse hook 이 `imap-provider.ts` · `gmail-provider.ts` · `compose/mail.ts` · 일부 테스트의 기존 `throw new Error` 와 `compose/mail.ts` 의 기존 주석을 이유로 편집마다 경고를 냈다. 새로 넣은 `throw new Error` 는 없고 기존 코드는 그대로 뒀다 |
| 프런트 소유 보고 | 프런트가 `account:all` · `in:anywhere` 검색 연산자 이름 결정, 프런트 `fe-list-detail-4` 경합 등을 남겼다. 상세는 프런트 문서 |
