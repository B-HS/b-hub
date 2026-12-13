# 2026-12-13 메일 점검 수정 BE-3 — 메시지 · 발송 · 첨부

> 점검 보고서: [../quality-assurance/2026-12-13-mail-audit/audit-verified-be.md](../quality-assurance/2026-12-13-mail-audit/audit-verified-be.md) 의 `be-message-send-*`, [../quality-assurance/2026-12-13-mail-audit/audit-verified-contract-shell.md](../quality-assurance/2026-12-13-mail-audit/audit-verified-contract-shell.md) 의 `contract-1`·`contract-2`·`contract-3`, `mail` 레포 `docs/quality-assurance/2026-12-13-audit/audit-verified-list-compose.md` 의 `fe-compose-7`·`fe-compose-9`(백엔드 부분). 수정 계획·계약: `mail` 레포 `docs/quality-assurance/2026-12-13-audit/fix-plan.md` 의 BE-3 행과 K-2·K-3·K-4·K-5·K-7. 동작 정본: [../domains/mail.md](../domains/mail.md).
>
> 대상 파일(아래 "보완" 절 포함): `service/domain/mail/mail-message.ts`, `service/domain/mail/mail-draft.ts`, `service/domain/mail/mail-provider.ts`, `service/domain/mail/mail-sync.ts`, `service/domain/mail/mail-upload.ts`(상한 상수 export), `service/domain/mail/providers/gmail-provider.ts`, `service/domain/mail/providers/gmail-helpers.ts`, `service/domain/mail/providers/imap-provider.ts`, `lib/mail-utils.ts`, `dto/mail/message.ts`, `dto/mail/draft.ts`, `route/mail/message.ts`, `route/mail/draft.ts`, `compose/mail.ts`(draft 수정 타입만)
>
> 이번에 고치지 않은 것: `be-message-send-6`(IMAP/SMTP 계정의 보낸 메일을 보낸편지함에 APPEND — 프로바이더별 정책 결정 필요). 스키마 · 에러 코드 변경 없음. 새 DB 쿼리 없음(이동·삭제 뒤 재계산은 기존 `countsByFolder` = `idx_mail_messages_folder`, draft 이동은 PK UPDATE).

## be-message-send-1 (K-4) — 전달하면 원문 본문·첨부가 빠지고 코멘트만 감

- **증상**: mail 프런트·`/manage` 에서 전달하면 수신자는 Forwarded 머리와 내 코멘트만 받았다. 원문 본문도, 원문 첨부도 실리지 않았다.
- **원인**: `forward` 가 `data.bodyHtml ?? original.bodyHtml ?? …` 로 본문을 골라, 프런트가 항상 보내는 `bodyHtml`(코멘트)이 원문을 대체했다. 원문 `attachments` 는 읽지 않았고, `send` 는 `attachmentIds` 가 있으면 `attachments` 를 업로드 해석 결과로 덮어썼다.
- **해결**:
    - 본문은 항상 `보낸 bodyHtml(없으면 '') + <br/><br/>---------- Forwarded message ----------<br/>From·Subject + 원문` 이다. 원문은 `bodyHtml`, 없으면 `escapeHtml(bodyText)` 의 줄바꿈을 `<br/>` 로 바꾼 값.
    - 원문 첨부 행 전부를 `downloadAttachment`(R2 캐시 우선, 소유 확인·캐시 저장 동일)로 순서대로 받아 싣는다. 원문 HTML 이 `cid:<contentId>` 로 참조하는 파트는 내부 자료형 `ComposeAttachment.contentId`(새 선택 필드)를 달아 같은 Content-ID 로, 나머지는 일반 첨부로 보낸다. Gmail provider 는 인라인 파트가 있으면 `multipart/related`(+ 일반 첨부가 있으면 바깥 `multipart/mixed`)를 만들고, IMAP provider 는 nodemailer `cid` 로 넘긴다. **프로바이더 자료형이 Content-ID 를 담지 못하는 경우는 없었다**(둘 다 지원).
    - 업로드(`attachmentIds`)는 원문 첨부 뒤에 합친다. 합계가 `ATTACHMENT_MAX_SIZE`(25MB, `mail-upload.ts` 에서 export)를 넘으면 `MAIL_UPLOAD_TOO_LARGE`(413)로 발송하지 않는다. 원문 첨부를 받지 못하면 그 오류로 실패한다(첨부가 빠진 메일을 보내지 않는다).
    - `send` 는 업로드 해석 결과를 기존 `attachments` 뒤에 합친다(덮어쓰지 않는다). 외부 입력 스키마에는 `attachments` 가 없어 `send` 엔드포인트 동작은 같다.
    - 요청 바디 모양은 그대로다. forward 라우트의 OpenAPI 오류 선언에 `MAIL_UPLOAD_TOO_LARGE`·`MAIL_ATTACHMENT_DOWNLOAD_FAILED`(기존 코드)를 더했다.
- **테스트**: `tests/service/domain/mail/mail-message.test.ts` "forward" — 코멘트 → 머리 → 원문 순서, 코멘트 없을 때, bodyText 이스케이프(`<script>` 미포함), "원문 첨부" — cid 참조 파트는 `contentId` 포함·나머지는 `undefined`, 업로드가 원문 첨부 뒤, 합계 25MB 초과 시 413·미발송, 첨부 다운로드 실패 시 미발송. "send 첨부 병합". 옛 기대값 "bodyHtml 우선순위"(코멘트가 본문을 대체)를 순서 검증으로 바꿨다. `gmail-provider.test.ts` — `multipart/mixed` > `multipart/related` > `multipart/alternative` 중첩, `Content-ID`·`Content-Disposition: inline`, 일반 첨부만이면 related 없음. `imap-provider.test.ts` — sendMail 첨부의 `cid`.

## be-message-send-2 (K-3) — 첨부 isInline 판정 오류로 실제 첨부가 상세에서 사라짐

- **증상**: Content-ID 가 붙은 일반 첨부(Gmail 웹·Outlook)와 Apple Mail 이 `Content-Disposition: inline` 으로 보낸 PDF 가 `isInline=true` 로 저장돼, `!isInline` 만 보여 주는 mail 프런트 상세에서 사라졌다. 서명 로고만 있는 메일에 클립 아이콘이 뜨고 `hasAttachment` 검색에도 걸렸다.
- **원인**: Gmail `getAttachments` 가 `isInline: !!contentId`, IMAP 이 `disposition === 'inline'` 으로 판정했다. `hasAttachments` 는 inline 포함 전체 개수 기준이었다. Gmail 은 Content-ID 헤더가 없을 때 `contentId` 를 `null` 이 아니라 `''` 로 저장했다(`getHeader` 가 `''` 를 돌려주는데 `?? null` 을 썼다).
- **해결**:
    - 공통 규칙: 본문이 `cid:` 로 참조하는 파트만 `isInline=true`.
    - Gmail: `getAttachments(payload, html)` 가 Content-ID 가 있고 `Content-Disposition` 이 `attachment` 가 아니고 본문 HTML 이 참조할 때만 true. 참조 추출은 새 `lib/mail-utils.ts` `extractReferencedContentIds`(원값 + 퍼센트 디코딩 값, 전달에서도 사용). `contentId` 는 없으면 `null`.
    - IMAP: `simpleParser` 결과 `attachments[].related && cid` 집합에 bodyStructure 노드의 Content-ID 가 있을 때만 true(mailparser 가 저장 HTML 의 `cid:` 를 data URI 로 바꾸므로 HTML 로는 판정 불가).
    - `mail-sync.ts` `hasAttachments = attachments.some((a) => !a.isInline)`.
    - 상세 응답 스키마 `mailMessageDetailResponseSchema.attachments[]` 에 `contentId: string | null` 을 더했다. 응답은 원래 raw 행 직렬화라 `contentId` 가 들어 있었고, 별도 format 함수는 없다.
    - 기존 행: `upsertAttachments` 의 ON DUPLICATE 갱신 대상에 `is_inline`·`content_id` 가, 메시지 upsert 의 가변 필드에 `has_attachments` 가 이미 있어 재동기화 때 바로잡힌다(확인함). 증분 동기화는 옛 메일을 다시 받지 않으므로 백필 없이는 그대로 남는다.
- **테스트**: `gmail-helpers.test.ts` — cid 참조 → true, Content-ID 만 있고 참조 없음 → false, `Content-Disposition: attachment` → 참조돼도 false, Content-ID 없음 → `contentId: null`(옛 기대값 `''`·"Content-ID 만으로 inline" 을 고쳤다). `gmail-provider.test.ts` — `fetchMessageDetail` 에서 로고(참조) true·PDF(Content-ID, 미참조) false. `imap-provider.test.ts` — 실제 MIME 원문(`multipart/mixed` 안 `multipart/related` 이미지 + `Content-Disposition: inline` PDF)을 mailparser 로 파싱해 이미지만 true, 원문 없으면 전부 false. `mail-sync.test.ts` — inline 만 있는 메일 `hasAttachments=false`. `tests/dto/mail/message.test.ts` — 응답 스키마 `contentId`. `tests/lib/mail-utils.test.ts` — `extractReferencedContentIds`.

## be-message-send-3 (K-5) — Gmail 답장이 원문 스레드로 묶이지 않음

- **증상**: Gmail 계정에서 답장하면 보낸 답장이 새 스레드로 생겨, Gmail 과 앱의 대화 보기(`thread_id` 기준)에서 빠졌다.
- **원인**: 내부 발송 자료형 `ComposeEmailData` 에 `threadId` 가 없고, `reply` 가 원문 `threadId` 를 넘기지 않았으며, Gmail `/messages/send` 바디가 `{ raw }` 뿐이었다.
- **해결**: `ComposeEmailData.threadId?: string` 을 더하고 `reply` 가 `original.threadId ?? undefined` 를 넘긴다. Gmail provider 는 `threadId` 가 있으면 `{ raw, threadId }` 로 보낸다. IMAP provider 는 무시한다. 외부 입력 스키마(`mailComposeSchema`·`mailReplySchema`)에는 열지 않았다(zod 기본 strip 이라 들어와도 버려진다). 제목 일치 조건은 be-message-send-9 로 맞춘다.
- **테스트**: `mail-message.test.ts` "reply" — 원문 `threadId` 전달, 원문에 없으면 `undefined`. `gmail-provider.test.ts` — `threadId` 있으면 바디에 포함, 없으면 키가 `raw` 하나.

## be-message-send-4 — 이동·삭제 뒤 폴더 카운트를 다시 세지 않음

- **증상**: 메일을 옮기거나 지우면 mail 프런트 사이드바 배지가 낙관적 값에서 옛 값으로 되돌아갔다(이동은 즉시 재조회, 삭제는 다음 포커스 때).
- **원인**: `moveToFolder`·`deleteMessages` 가 DB 변경 뒤 `countsByFolder`/`updateFolderCounts` 를 부르지 않았다. `GET /api/mail/folders` 는 저장된 `mail_folders` 카운트를 그대로 돌려준다. `docs/domains/mail.md` 는 "이동/삭제 경로가 모두 쓴다" 고 적고 있었다.
- **해결**: 내부 함수 `recountFolders(folderIds)`(중복 제거 → 폴더별 `countsByFolder` → `updateFolderCounts`, `Promise.all`)를 두고, 이동은 출발 폴더들 + 도착 폴더, 삭제는 출발 폴더들을 다시 센다. 읽음/안읽음·전체 읽음의 같은 블록도 이 함수로 바꿨다(동작 동일).
- **테스트**: `mail-message.test.ts` "이동·삭제 뒤 폴더 카운트 재계산" — 두 출발 폴더 + 도착 폴더 3회, 삭제 출발 폴더, 원격 이동 실패여도 재계산.

## be-message-send-5 — 전체 읽음이 원격 반영 뒤에야 DB 를 갱신함

- **증상**: 안읽음이 수천 건인 폴더에서 전체 읽음을 누르면, 원격 반영(Gmail 메시지마다 `/modify`, IMAP UID 마다 STORE)이 함수 시간 한도를 넘겨 끊기고 DB 에는 아무것도 저장되지 않았다.
- **원인**: `markAllRead` 가 provider 연결 → 폴더별 `markRead` await → `updateFlags` → 카운트 순서였다.
- **해결**: `updateFlags` + `recountFolders` 를 먼저 하고, 그 뒤에 원격 반영을 await 한다(실패는 종전대로 `captureException`). 상세 조회의 "로컬 우선" 과 같은 순서다. 원격이 끊기면 로컬은 읽음, 원격은 일부만 읽음으로 남는다([../domains/mail.md](../domains/mail.md) 주의사항). 호출 수 절감(`batchModify`, 일괄 STORE)은 P-10·P-11 과 함께 결정 대기라 넣지 않았다.
- **테스트**: `mail-message.test.ts` "markAllRead" — 호출 순서 `db → count → count → connect → remote → remote`, `connect` 가 끝나지 않아도 DB·카운트는 이미 끝남, `getProvider` 실패여도 `{ updated: 2 }`.

## be-message-send-7 — 일괄 처리에 없는 id 하나만 섞여도 전체 404

- **증상**: 백그라운드 동기화로 지워진 id 하나, 또는 같은 id 중복이 섞이면 읽음·별표·이동·삭제 전체가 404 로 실패해 나머지도 반영되지 않았다.
- **원인**: 세 경로가 `getAccountIdsByMessageIds` 결과 개수가 요청 개수와 다르면 `MAIL_MESSAGE_NOT_FOUND` 를 던졌다.
- **해결**: 결과가 0건일 때만 404 를 던지고, `updateFlags`·`moveMessages`·`deleteMessages` 에 요청 id 대신 찾은 행의 `messageId` 를 넘긴다. 소유하지 않은 id 와 사라진 id 는 구분하지 않고 건너뛴다. 응답 모양은 그대로다.
- **테스트**: `mail-message.test.ts` "일괄 처리에서 일부 id 가 없을 때" — 플래그·별표·이동·삭제가 찾은 id 만 처리, 중복 id 성공, 0건이면 세 경로 모두 404 이고 DB 호출 없음.

## be-message-send-8 — text/plain 없는 Gmail HTML 전용 메일이 본문 검색에 안 걸림

- **증상**: 본문 검색(FULLTEXT `subject, body_text` 또는 LIKE)이 HTML 파트만 있는 Gmail 메일의 본문을 찾지 못했다(IMAP 은 mailparser 가 text 를 만들어 영향 없음).
- **원인**: `getBody` 가 text/plain 이 없으면 `text=null` 을 주고, `parseMessage` 가 그대로 `bodyText` 로 저장했다.
- **해결**: `parseMessage` 에서 `bodyText: text ?? (html ? htmlToPlainText(html) : null)`. `snippet` 은 Gmail 값 그대로. 기존 행은 재동기화 때 바뀐다(`bodyText` 는 메시지 upsert 가변 필드).
- **테스트**: `gmail-provider.test.ts` — HTML 전용 → 태그 없는 텍스트·snippet 유지, text/plain 있으면 그 값.

## be-message-send-9 (K-5) — 답장·전달 제목에 Re:/Fwd: 가 계속 쌓임

- **증상**: `Re: Re: 회의`, `Fwd: Fwd: a` 처럼 접두가 쌓였다(Gmail 스레드 판정의 "같은 제목" 조건에도 불리).
- **원인**: `Re: ${subject}`·`Fwd: ${subject}` 로 무조건 붙였다.
- **해결**: 상수 `REPLY_SUBJECT_PREFIX_PATTERN = /^\s*(re|회신|답장)\s*:/i`, `FORWARD_SUBJECT_PREFIX_PATTERN = /^\s*(fwd?|전달)\s*:/i` 에 맞으면 원 제목을 그대로 쓴다(`withSubjectPrefix`, `sanitizeHeaderValue` 유지). 답장에서 `Fwd: x` 는 `Re: Fwd: x` 다.
- **테스트**: `mail-message.test.ts` — `RE: 회의`·`re:회의`·`Re : 회의`·`회신:`·`답장:` 유지, `Fwd: 회의` 답장 → `Re: Fwd: 회의`, `Fwd: a`·`FW: a`·`fwd:a`·`전달: a` 전달 유지. 기존 "Re: 접두사를 추가한다"·"Fwd: 접두사를 추가한다" 는 그대로 통과.

## be-message-send-10 — 첨부 다운로드 파일 이름이 퍼센트 인코딩으로 저장됨

- **증상**: `/manage` 의 첨부 직접 링크로 받으면 한글 파일이 `%EB%B3%B4…pdf` 같은 이름으로 저장됐다(mail 웹앱은 blob + `download` 속성이라 영향 없음).
- **원인**: `Content-Disposition: attachment; filename="${encodeURIComponent(name)}"` — 일반 `filename` 파라미터는 퍼센트 디코딩 대상이 아니다(RFC 6266).
- **해결**: `attachment; filename="<ASCII 대체>"; filename*=UTF-8''<RFC 5987>`. ASCII 대체는 `\x20-\x7e` 밖(한글·CR/LF)과 `"`·`\` 를 `_` 로, `filename*` 는 `encodeURIComponent` 에 `'()*` 까지 퍼센트 인코딩.
- **테스트**: `tests/route/mail/message.test.ts` — `보고서 (최종).pdf` → `filename="___ (__).pdf"; filename*=UTF-8''%EB%B3%B4%EA%B3%A0%EC%84%9C%20%28%EC%B5%9C%EC%A2%85%29.pdf`, 따옴표·역슬래시 대체. 기존 `attachment;` 시작·`nosniff` 테스트 통과.

## K-2 (contract-1) — 상세 조회가 항상 읽음 처리해 AI 컨텍스트 수집이 메일을 대량으로 읽음 처리함

- **증상**: mail 프런트 AI 패널이 컨텍스트용으로 상세 GET 을 대량 호출하면, 사용자가 열지 않은 메일까지 서버에서 읽음 처리됐다.
- **원인**: `GET /api/mail/messages/:messageId` 의 `getById` 가 안읽음이면 무조건 `applyFlagAction(markRead)` 를 불렀고 끌 방법이 없었다.
- **해결**: `mailMessageDetailQuerySchema = { markRead: z.stringbool({ truthy: ['true'], falsy: ['false'], case: 'sensitive' }).default(true) }` 를 라우트에 달고 `getById(userId, id, { markRead })` 로 넘긴다. `markRead === false` 면 읽음 처리를 건너뛴다. 생략·`true` 는 종전과 같고, 그 밖의 값은 400 이다. 서비스 내부 호출(reply·forward·첨부)은 기본값 유지. 백엔드 컨벤션(Zod 4 쿼리 불리언은 `z.stringbool`)을 따랐다 — 같은 파일의 기존 쿼리 불리언은 `z.enum(['true','false']).transform` 패턴이다.
- **테스트**: `tests/dto/mail/message.test.ts` — 생략 true, `'true'`/`'false'`, `'0'`·`'1'`·`'yes'`·`'FALSE'`·`'True'`·`''` 거부. `tests/route/mail/message.test.ts` — 생략·`true` → `{ markRead: true }`, `false` → `{ markRead: false }`, 잘못된 값 400·서비스 미호출. `mail-message.test.ts` — `markRead: false` 면 `updateFlags`·카운트·provider 호출 없음.

## K-7 (fe-compose-7 백엔드) — 임시보관의 보내는 계정 변경이 저장되지 않음

- **증상**: 자동저장된 draft 의 보내는 계정을 바꿔도 서버 draft 는 원래 계정·drafts 폴더·보낸 사람 그대로라, 이어쓰기하면 원래 계정으로 돌아갔다.
- **원인**: `mailDraftUpdateSchema` 와 `updateDraft` 에 `accountId` 가 없었다.
- **해결**: `mailDraftUpdateSchema.accountId`(양의 정수, 선택)를 더했다. `updateDraft` 는 `accountId` 가 지금 계정과 다르면 `accountService.getById` 로 소유를 확인(아니면 `MAIL_ACCOUNT_NOT_FOUND` 404, 아무것도 바꾸지 않음)하고 `ensureDraftsFolder`(기존 find-or-create)로 폴더를 확보한 뒤 `account_id`·`folder_id`·`from_address` 를 다른 필드와 한 번의 UPDATE 로 바꾸고, 옮기기 전·후 두 폴더 카운트를 다시 센다. compose `updateDraft` 의 `Pick` 에 세 필드를 더했다(쿼리는 PK UPDATE 그대로). 응답 `formatDraft` 모양은 그대로다. PUT 의 OpenAPI 오류 선언에 `MAIL_ACCOUNT_NOT_FOUND` 를 더했다.
- **테스트**: `mail-draft.test.ts` "accountId 로 보내는 계정 바꾸기" — 계정·폴더(19)·보낸 사람 변경 + 9·19 카운트, drafts 폴더 없으면 로컬 drafts 생성, 소유 아님 → 404·UPDATE 없음, 같은 계정이면 폴더·보낸 사람 미변경. `tests/route/mail/draft.test.ts` — `accountId` 전달·응답 키 불변, `0` → 400, 서비스 404 → 404. `tests/dto/mail/draft.test.ts` — 선택·양의 정수.

## 보완 — 계정이 섞인 이동이 다른 계정 메일까지 옮김 (fe-list-detail-3 백엔드, 수정 계획 3번)

- **증상**: 계정 A 메일과 계정 B 메일을 함께 골라 B 계정 폴더로 옮기면, A 메일까지 DB 에서 B 의 폴더 id 로 옮겨졌다(A 원격 이동은 실패해 `captureException` 으로 삼켜짐). mail 프런트에서 폴더·계정을 바꾼 뒤 이전 선택이 남는 버그(`fe-list-detail-3`)와 겹치면 일어난다.
- **원인**: `moveToFolder` 가 "대상 폴더 계정이 선택된 메일 계정 중 하나인가"(`accountIds.includes(targetFolder.accountId)`)만 확인했다.
- **해결**: 찾은 메일 가운데 하나라도 `accountId !== targetFolder.accountId` 면 `MAIL_FOLDER_NOT_FOUND`(404) 를 던진다. 원격 이동·`moveMessages`·카운트 재계산 전에 거부하므로 아무것도 바뀌지 않는다. be-message-send-7 의 "없는 id 는 건너뛰고 찾은 것만 처리" 는 그대로라, 계정 판정은 찾은 행끼리만 한다. 요청·성공 응답 모양은 그대로다(잘못된 요청이 거부될 뿐).
- **테스트**: `mail-message.test.ts` "선택한 메일에 대상 폴더와 다른 계정 메일이 섞이면 거부하고 DB·원격을 바꾸지 않는다" — 계정 1 메일 + 계정 2 메일을 계정 2 폴더로 → `MAIL_FOLDER_NOT_FOUND`, `moveMessages`·`updateFolderCounts`·provider `moveMessage` 미호출. 기존 IDOR·같은 계정·일부 id 없음 테스트는 그대로 통과.

## 보완 — 목록 · 검색 페이지 사이에서 같은 시각의 메일이 중복 · 누락

- **증상**: `received_at` 이 같은 메일(같은 초에 들어온 메일, `received_at` 이 `null` 인 행)이 페이지 경계에 걸리면, offset 페이지네이션에서 다음 페이지에 같은 메일이 또 나오거나 한 통이 어느 페이지에도 나오지 않을 수 있었다.
- **원인**: `compose/mail.ts` 의 `list`·`search` 가 `ORDER BY received_at desc`(FULLTEXT 면 `관련도 desc, received_at desc`)만 써서 동률 행의 순서가 쿼리마다 정해지지 않았다.
- **해결**: 두 쿼리 모두 마지막 정렬 키로 `id desc` 를 더했다(`list`: `received_at desc, id desc`, `search`: q 없음·LIKE 폴백 `received_at desc, id desc`, FULLTEXT `관련도 desc, received_at desc, id desc`). 응답 모양은 그대로다. PK 를 더한 것이라 새 인덱스는 두지 않았다(InnoDB 보조 인덱스는 끝에 PK 를 품는다. EXPLAIN 으로 확인하지는 않았다). 스레드(`sent_at` asc)·발신자 목록 정렬은 바꾸지 않았다.
- **테스트**: `tests/compose/mail.test.ts` "composeMail 메시지 목록·검색 정렬" — 생성 SQL 의 `order by … received_at desc, … id desc limit ?`(목록·q 없는 검색·LIKE 폴백), FULLTEXT 면 `MATCH(…) AGAINST(? …) desc, … received_at desc, … id desc`.

## 보완 — 전달 크기 검사와 Gmail 첨부 헤더

- **전달 25MB 합계에 본문 바이트를 더함**
    - 증상: IMAP 메일 원문 HTML 은 mailparser 가 인라인 이미지를 data URI 로 바꿔 품고 있어, 업로드 + 원문 첨부 합계가 25MB 아래여도 실제 메일은 그보다 훨씬 클 수 있었다(그대로 발송을 시도해 provider 단에서 실패하거나 큰 메일이 나감).
    - 해결: `forward` 의 합계 시작값을 `Buffer.byteLength(forwardBody)`(조립한 본문의 UTF-8 바이트)로 한다. 본문 + 업로드를 먼저 확인하고, 원문 첨부는 내려받으며 누적한다. base64 로 늘어나는 크기와 text 대체본은 세지 않는다.
    - 테스트: `mail-message.test.ts` — 본문(한글 3바이트 문자, 약 12.5MB)과 원문 첨부(12.5MB)가 각각 상한 아래여도 합이 넘으면 `MAIL_UPLOAD_TOO_LARGE`·미발송. 문자 수(`length`)로 세면 통과해 버리는 값이라 바이트 계산을 확인한다.
- **첨부 파일 이름의 `"`·`\`**
    - 증상: Gmail 발송 첨부 파트의 `name="…"`·`filename="…"` 에 파일 이름을 그대로 넣어, `"` 가 quoted-string 을 닫거나 `\` 가 다음 문자를 이스케이프해 수신 측에서 파일 이름이 잘리거나 헤더 파라미터가 깨질 수 있었다.
    - 해결: 다운로드 라우트의 ASCII 대체 이름이 쓰던 치환(`"`·`\` → `_`)을 `lib/mail-utils.ts` 의 `sanitizeQuotedFilename` 으로 올려 두 곳(다운로드 라우트, Gmail `buildAttachmentPart`)이 함께 쓴다. Gmail 쪽은 `sanitizeHeaderValue` 뒤에 적용하고 한글 등 나머지 문자는 그대로 둔다. IMAP 은 nodemailer 가 헤더를 인코딩해 해당 없음.
    - 테스트: `gmail-provider.test.ts` — `re"port\v1 보고서.pdf` → `name="re_port_v1 보고서.pdf"`·`filename="re_port_v1 보고서.pdf"`. `tests/lib/mail-utils.test.ts` — `sanitizeQuotedFilename`. 다운로드 라우트의 기존 "따옴표·역슬래시 대체" 테스트 통과.
- **`multipart/related` 의 `type` 파라미터**
    - 증상: Gmail 발송의 `multipart/related` Content-Type 에 RFC 2387 이 요구하는 `type` 파라미터가 없었다.
    - 해결: 본문 엔티티를 만들 때 루트 MIME 타입(`multipart/alternative`·`text/html`·`text/plain`)을 함께 돌려주고, `wrapMultipart('related', …)` 가 `; type="<루트 타입>"` 을 붙인다. `multipart/mixed` 에는 붙이지 않는다.
    - 테스트: `gmail-provider.test.ts` — HTML 본문 + 인라인 → `type="multipart/alternative"`, text 본문 + 인라인 → `type="text/plain"`.
