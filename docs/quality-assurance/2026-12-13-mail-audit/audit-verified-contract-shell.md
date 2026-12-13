# 감사 보고 검증 결과 — contract-* / fe-shell-* (20건)

검증 기준: 보고서 설명을 믿지 않고 적힌 파일과 호출 경로를 처음부터 직접 열어 확인했다. 의도된 동작인지는 b-hub `docs/domains/mail.md`, mail `docs/history/2026-07-process-rounds-1-6-and-uiux.md` 와 대조했다.

요약

| id | 판정 | 심각도 | 규모 | 계약 영향 |
|---|---|---|---|---|
| contract-1 | confirmed | high | M | additive |
| contract-2 | confirmed | high | S | none |
| contract-3 | confirmed | high | M | none |
| contract-4 | confirmed | medium | S | none |
| contract-5 | confirmed | medium | M | none |
| contract-6 | confirmed | medium | M | none |
| contract-7 | confirmed | medium | S | none |
| contract-8 | confirmed | medium | S | none |
| contract-9 | confirmed | low | S | none |
| contract-10 | confirmed | medium | S | none |
| fe-shell-1 | confirmed | high | M | none |
| fe-shell-2 | confirmed | high | M | none |
| fe-shell-3 | confirmed | medium | M | none |
| fe-shell-4 | confirmed | medium | M | none |
| fe-shell-5 | refuted (중복: contract-10) | medium | - | - |
| fe-shell-6 | confirmed | medium | M | none |
| fe-shell-7 | confirmed | medium | S | none |
| fe-shell-8 | confirmed | low | S | none |
| fe-shell-9 | confirmed | low | S | none |
| fe-shell-10 | confirmed | low | S | none |

경로 약어: `BE` = /Users/hyunseokbyun/development/b-hub, `FE` = /Users/hyunseokbyun/development/mail

---

## contract-1 — confirmed

- 제목: AI 패널이 컨텍스트용으로 상세 GET 을 대량 호출해, 사용자가 열지 않은 메일까지 서버에서 읽음 처리된다
- 심각도: high
- 위치: FE/widgets/ai-chat/use-mail-context.ts:41-59, FE/entities/message/queries.ts:49-53 · 88-111, BE/service/domain/mail/mail-message.ts:159-171, BE/route/mail/message.ts:109-124
- 실패 시나리오: AI 패널을 연 채 메일을 선택하지 않으면 폴더 상위 20통에 대해 `useQueries` 로 `GET /mail/messages/:id` 가 나간다. 메일을 선택하면(스레드가 아닐 때) 같은 폴더·같은 발신 도메인 메일을 최대 50페이지×100통까지 모은 뒤 전부 상세 GET 한다. 서버 `getById` 는 안 읽은 메일이면 `applyFlagAction(markRead, {remoteSync:'background'})` 로 로컬 `is_read` 를 바꾸고, 원격 반영을 메시지마다 따로 백그라운드로 보낸다(`syncFlagActionToProvider` 가 호출마다 provider connect). 결과적으로 열지 않은 메일이 대량으로 읽음 처리되고, IMAP 연결이 동시에 다수 열린다.
- 판정 근거:
  - use-mail-context.ts:53-59 가 `messageDetailQueryOptions(id)` 를 contextIds 전체에 그대로 쓴다. 상한이 없다(도메인 경로는 queries.ts:8-9 의 100×50).
  - mail-message.ts:166-168 읽음 부수효과가 실재한다. 응답 객체는 갱신 전 값이라 `isRead:false` 로 내려가므로 프런트 캐시에는 안읽음으로 남는다.
  - 상세 화면은 detail.tsx:121-126(단건)과 thread-message-item.tsx:41-45(스레드 펼침)에서 POST mark-read 를 따로 부른다. 즉 프런트 화면은 GET 부수효과에 의존하지 않는다.
  - mail.md:84·149 는 GET 상세의 읽음 처리를 의도된 동작으로 적고 있다. 그러니 결함은 부수효과 자체보다 그 엔드포인트를 AI 일괄 조회에 재사용한 데 있다.
- 수정 계획:
  1. BE `dto/mail/message.ts` 에 `mailMessageDetailQuerySchema = z.object({ markRead: z.enum(['true','false']).default('true').transform(v => v === 'true') })` 를 추가한다. 기존 쿼리 boolean 패턴을 따른다.
  2. BE `route/mail/message.ts` 의 `GET /:messageId` 에 `validator('query', ...)` 를 달고 `getById(user.id, messageId, { markRead })` 로 넘긴다.
  3. BE `mail-message.ts` `getById(userId, messageId, options: { markRead?: boolean } = {})` 로 바꾸고 `options.markRead !== false` 일 때만 읽음 처리한다. 내부 호출자(`downloadAttachment`·`reply`·`forward`)는 지금 동작을 그대로 둔다(기본 true). 첨부 다운로드에서도 읽음 처리할지는 따로 결정한다.
  4. FE `entities/message/queries.ts` 에 `messageContextDetailQueryOptions(id)` 를 추가한다. queryKey 는 `messageKeys.detail(id)` 를 공유하고, `?markRead=false` 로 조회한다. use-mail-context.ts 는 이 옵션을 쓴다.
  5. FE `useSenderDomainMessages` 가 모으는 개수에 상한을 둔다(예: 최근 20통, `FOLDER_CONTEXT_LIMIT` 과 같은 값).
  - 주의: queryKey 를 공유하므로 AI 가 먼저 캐시를 채운 뒤 사용자가 그 메일을 열면 GET 이 나가지 않는다. 이때 읽음 처리는 detail.tsx 의 POST mark-read 가 담당하므로 문제없다. 반대로 queryKey 를 분리하면 같은 본문을 두 번 받는다.
- 테스트 아이디어: BE `tests/route/mail/message.test.ts` 에 `GET /:id?markRead=false` 일 때 서비스의 markRead 경로(applyFlagAction→updateFlags)가 호출되지 않는다는 테스트를 넣는다. 서비스 테스트에서는 db stub 의 `updateFlags` 호출 횟수를 0 으로 확인한다. 기본값(파라미터 없음)이면 기존처럼 1회 호출된다.
- 계약 영향: additive. 선택 쿼리 파라미터를 추가하고 기본값은 기존 동작이다.

## contract-2 — confirmed

- 제목: 전달 시 원문 본문이 빠지고 사용자 코멘트만 'Forwarded message' 헤더 아래에 들어간다
- 심각도: high
- 위치: BE/service/domain/mail/mail-message.ts:546-547, FE/features/compose/reply-form.tsx:80-88, FE/widgets/reply/reply-section.tsx:63-69 · 121, FE/shared/lib/email-template.tsx:1-3
- 실패 시나리오: 전달 폼을 제출하면 FE 는 항상 `bodyHtml = renderEmailHtml(코멘트+서명)` 을 보낸다. 래퍼 HTML 이 붙으므로 빈 문자열이 되는 경우가 없다. BE 는 `data.bodyHtml ?? original.bodyHtml ?? ...` 로 이 값을 원문 대신 쓴다. 수신자는 헤더와 코멘트만 받고 원문은 받지 못한다.
- 판정 근거: reply-section.tsx:121 은 전달 모드에서 `quotedHtml=undefined` 로 원문을 붙이지 않는다. reply-form.tsx:81-83 은 `renderEmailHtml(composed)` 를 항상 보낸다. mail-message.ts:546 의 `??` 는 bodyHtml 이 있으면 원문을 버린다. mail.md:174 는 "forward 는 원문 인용 + 제목 Fwd:" 를 의도로 적고 있어 현재 동작과 어긋난다.
- 수정 계획: BE `mail-message.ts` forward 를 아래처럼 바꾼다.
  - `const originalBody = original.bodyHtml ?? (original.bodyText ? `<pre>${escapeHtml(original.bodyText)}</pre>` : '')`
  - `const forwardBody = `${data.bodyHtml ?? ''}<br/><br/>---------- Forwarded message ----------<br/>From: ...<br/>Subject: ...<br/><br/>${originalBody}``
  - 필드와 경로는 바꾸지 않는다. FE 가 보내는 bodyHtml 은 `<!DOCTYPE html><html>...` 전체 문서라서, 원문을 붙이면 html 문서가 중첩된다. 대부분 클라이언트는 이를 견디지만, 깔끔하게 하려면 FE 전달 모드에서 renderEmailHtml 을 빼거나 서버에서 바깥 래퍼만 감싸는 방식을 검토한다. 이 결정은 수정 담당자가 기록으로 남긴다.
  - 원문 첨부 재전달은 이번 범위 밖이다. 따로 결정한다.
- 테스트 아이디어: BE `tests/service/domain/mail/mail-message.test.ts` 에 원문 bodyHtml='<p>ORIG</p>', 요청 bodyHtml='<p>COMMENT</p>' 으로 forward 했을 때, provider.sendMessage 로 넘어간 bodyHtml 에 COMMENT, 'Forwarded message', ORIG 가 이 순서로 모두 들어 있는지 확인한다. bodyHtml 을 주지 않는 경우와 원문이 bodyText 만 있는 경우(escape 확인)도 넣는다.
- 계약 영향: none. 필드는 같고 bodyHtml 의 의미만 FE 의도(코멘트)에 맞춘다.

## contract-3 — confirmed

- 제목: Gmail 첨부가 isInline 으로 잘못 분류돼 상세에서 사라지고, cid 인라인 이미지는 깨진 채 접근할 방법이 없다
- 심각도: high
- 위치: BE/service/domain/mail/providers/gmail-helpers.ts:82-91, BE/service/domain/mail/providers/imap-provider.ts:275-286, FE/features/detail/attachment-list.tsx:53, FE/features/detail/detail-body.tsx:25-30 · 95
- 실패 시나리오: Gmail 파트에 Content-ID 가 있으면 무조건 `isInline=true` 로 저장된다(gmail-helpers.ts:83-90, Content-Disposition 은 보지 않는다). FE 첨부 목록은 `!isInline` 만 보여 준다(attachment-list.tsx:53). Gmail 웹에서 보낸 일반 첨부에는 Content-ID(`<f_...>`)가 붙는다. 그래서 목록에는 클립 아이콘이 뜨지만 상세에는 첨부가 없고 내려받을 방법도 없다. 진짜 인라인 이미지는 detail-body 가 `cid:` 를 해석하지 않아 깨져 보이고, 목록에서도 숨겨져 있다. IMAP 은 `disposition==='inline'` 이면 숨기므로, Apple Mail 이 inline 으로 보낸 PDF·사진 가운데 본문에서 참조하지 않는 것도 볼 수 없다.
- 판정 근거: 코드 경로(Content-ID 만으로 isInline 판정, FE 필터, cid 미해석)는 코드에서 확정이다. "Gmail 웹 일반 첨부에 Content-ID 가 붙는다"는 외부 동작이라 코드로는 확인할 수 없다. 다만 cid 미해석과 IMAP inline 숨김만으로도 첨부·이미지 유실이 성립한다. 운영 DB 에서 `mail_attachments` 중 `is_inline=1 AND mime_type NOT LIKE 'image/%'` 건수를 보면 영향 범위를 확인할 수 있다.
- 수정 계획:
  1. BE gmail-helpers.ts: `const disposition = getHeader(headers, 'Content-Disposition').toLowerCase()`, `isInline: !!contentId && disposition.startsWith('inline')` 로 바꾼다. `getHeader` 는 '' 를 돌려주므로 `?? null` 은 쓸모가 없다. `|| null` 로 고친다.
  2. FE `shared/lib/types` 의 Attachment 에 `contentId: string | null` 을 추가한다. 응답 원본에는 이미 들어 있다: getById 가 첨부 행 전체를 돌려주고 route 가 그대로 직렬화한다.
  3. FE attachment-list.tsx: 본문 HTML 에서 `cid:` 참조 집합을 뽑아 `visible = !a.isInline || !referencedCids.has(a.contentId)` 로 바꾼다. 상위(detail.tsx·thread-message-item.tsx)에서 bodyHtml 을 넘겨받는다.
  4. FE detail-body.tsx: sanitize 와 iframe 쓰기가 끝난 뒤 `doc.querySelectorAll('img[src^="cid:"]')` 를 찾아, 해당 첨부를 fetch(credentials include) → blob URL 로 src 를 바꾼다. DOMPurify 기본 URI 정규식은 `blob:` 을 막으므로 sanitize 전에 치환하면 안 된다. sandbox 가 allow-same-origin 이라 부모 오리진의 blob URL 이 iframe 안에서 로드된다. 언마운트할 때 revoke 한다. T3-5(원격 이미지 클릭-투-로드)가 구현되어 있다면 cid 는 원격이 아니므로 예외로 둔다.
  - 기존 저장 행: upsertAttachments 의 ON DUPLICATE 가 `is_inline` 을 갱신하지만, 증분 동기화는 옛 메시지를 다시 받지 않는다. FE 3번(참조되지 않은 inline 은 보여 주기)이 기존 데이터에 대한 완화책이 된다. 백필이 필요한지는 따로 결정한다.
- 테스트 아이디어: BE `tests/service/domain/mail/providers/gmail-helpers.test.ts` 에 (a) Content-ID 와 `Content-Disposition: attachment` → isInline false, (b) Content-ID 와 `inline` → true, (c) Content-ID 없음 → false 를 넣는다. FE 는 첨부 필터 함수를 순수 함수로 빼서 cid 참조 여부별 표시 여부를 확인한다.
- 계약 영향: none. 필드는 같고 isInline 판정 규칙만 바뀐다. contentId 는 이미 응답에 있다(OpenAPI 응답 스키마 문서에 추가하는 것은 선택).

## contract-4 — confirmed

- 제목: 초안을 다시 열면 오래된 캐시로 폼이 채워져, 이어서 입력하면 더 최근 저장분을 덮어쓴다
- 심각도: medium
- 위치: FE/entities/draft/mutations.ts:28-42, FE/widgets/compose/compose-dialog.tsx:29-49 · 76-87, FE/features/compose/compose-form.tsx:59-65, FE/widgets/compose/use-draft-autosave.ts:93-105, FE/app/[locale]/mail/page.tsx:210-214 · 431-440
- 실패 시나리오: 초안 D 를 연다(GET → detail 캐시 v1). 편집하면 자동저장 PUT 으로 서버는 v2 가 된다. 닫으면 `draftMessageId=undefined` 가 되어 쿼리는 비활성이 되지만 캐시는 gcTime 5분 동안 남는다. 다시 열면 useMessage 가 캐시 v1 을 바로 돌려주고, `isDraftLoading=false` 이므로 ComposeForm 이 v1 으로 마운트된다. 폼은 useState 초기값만 쓰므로 백그라운드 refetch 로 v2 가 와도 바뀌지 않는다. 이어서 입력하면 v1+새 입력이 PUT 되어 v2 편집분이 사라진다.
- 판정 근거: useUpdateDraft onSuccess 는 `messageKeys.all` 을 `refetchType:'none'` 으로 무효화만 하고 detail 캐시를 갱신하지 않는다. compose-dialog.tsx:35 의 로딩 판정은 `!draftDetail` 하나뿐이다. compose-form.tsx:59-65 는 초기값만 쓴다. autosave 는 첫 values 를 baseline 으로 잡은 뒤(use-draft-autosave.ts:96-99) 변경분 전체를 PUT 한다.
- 수정 계획:
  1. FE `entities/draft/mutations.ts`: useCreateDraft·useUpdateDraft onSuccess 에서 `queryClient.removeQueries({ queryKey: messageKeys.detail(id) })` 를 부른다. id 는 update 면 variables.id, create 면 res.data.id. DraftObject 와 MailMessageDetail 의 모양이 같다는 보장이 없으므로 setQueryData 대신 removeQueries 를 쓴다.
  2. FE compose-dialog.tsx: `const { data: draftDetail, isFetchedAfterMount } = useMessage(draftMessageId)` 로 받고 `isDraftLoading = isResuming && (!draftDetail || !isFetchedAfterMount)` 로 바꿔 이중으로 막는다.
  - 부작용: 초안을 다시 열 때 잠깐 스피너가 보인다. 자동저장 PUT 이 진행 중일 때 닫았다가 바로 열면 flush 가 끝나기 전에 GET 이 나갈 수 있다. 필요하면 `autosave.flush()` 의 promise 가 끝날 때까지 재오픈 조회를 미루는 방안을 검토한다.
- 테스트 아이디어: QueryClient 에 detail(id)=v1 을 미리 넣고 useUpdateDraft 를 성공시킨 뒤, `queryClient.getQueryData(messageKeys.detail(id))` 가 undefined 인지 확인하는 훅 테스트를 만든다.
- 계약 영향: none

## contract-5 — confirmed

- 제목: 서버 상한(messageIds≤100, AI context≤100,000자)을 넘는 요청이 400 으로 실패하고, 검증 오류 봉투를 해석하지 못해 영어 메시지만 보인다
- 심각도: medium
- 위치: FE/widgets/list/list.tsx:147-184 · 215-217, BE/dto/mail/message.ts:61-68, FE/widgets/ai-chat/ai-prompt.ts:21-43, FE/widgets/ai-chat/ai-chat-widget.tsx:102-116, BE/dto/ai/chat.ts:6, BE/route/ai/chat.ts:82, FE/shared/lib/api.ts:21-30, FE/entities/ai/use-chat-stream.ts:98-101, BE/node_modules/@hono/standard-validator/dist/index.cjs:132-139
- 실패 시나리오: (a) 무한 스크롤로 100통 넘게 불러온 뒤 전체 선택(`handleSelectAll` 은 로드된 전부)하고 일괄 작업을 하면 Zod max(100) 에 걸려 400 이 난다. (b) AI 컨텍스트는 본문을 자르지 않고 `buildContextSystem` 에 넣는다. 시스템 프롬프트와 합쳐 100,000자를 넘으면 400 이 난다. 두 경우 모두 400 본문이 `{data, error: issues[], success:false}` 라서 parseResponse 가 'UNKNOWN_ERROR'/'An unknown error occurred' 로 바꾸고, 전역 MutationCache 토스트가 영어로 뜬다. AI 는 'AI chat failed' 가 뜬다. AI 는 send 전에 createSession 을 먼저 해서 빈 세션이 남는다.
- 판정 근거: 위 파일에서 상한, 분할·절단이 없다는 점, validator 기본 응답 형태, `err.error?.code` 파싱을 모두 확인했다. 재시도해도 같은 요청이므로 계속 실패한다.
- 수정 계획 (FE 만 고치고 계약은 유지):
  1. FE `entities/message/mutations.ts` 의 일괄 mutation(markRead/Unread/star/unstar/move/delete) mutationFn 에서 messageIds 를 100개 단위로 나눠 순차 POST 한다(`MESSAGE_IDS_BATCH_LIMIT = 100` 상수). 대안은 list.tsx `handleSelectAll` 에서 상한 100 으로 자르고 안내하는 것이다. 분할 쪽이 사용자 의도에 더 맞다.
  2. FE ai-prompt.ts: `buildContextSystem` 결과가 100,000자를 넘지 않도록, contextText 를 `AI_CONTEXT_MAX_CHARS - SYSTEM_PROMPT.length - 태그 길이` 로 자르고 잘렸다는 표시(예: `[... truncated]`)를 붙인다. 메일 단위로 앞에서부터 채우는 방식이 읽기 좋다.
  3. FE api.ts parseResponse 와 use-chat-stream.ts:99-100: `Array.isArray(json.error)` 이면 code 'VALIDATION_ERROR' 로 매핑하고 메시지는 i18n 문구를 쓰게 한다(ApiRequestError 에 code 만 담고 표시 계층에서 번역).
  4. FE ai-chat-widget.tsx: 세션 생성은 그대로 두더라도 실패 시 그 세션을 지우거나, 첫 메시지 성공 후에 세션 목록을 무효화한다. 빈 세션 정리 방식은 선택한다.
  - BE validator hook 으로 표준 오류 봉투를 돌려주는 방식은 모든 라우트의 400 본문을 바꾸는 계약 변경이라 이번에는 하지 않는다. 필요하면 따로 결정한다.
- 테스트 아이디어: 분할 함수 단위 테스트(250개 → 100/100/50). parseResponse 에 `{success:false, error:[{message:'x'}]}` 를 넣었을 때 code 가 'VALIDATION_ERROR' 인지 확인한다. 컨텍스트 절단 함수에 긴 본문을 넣었을 때 결과 길이가 상한 이하인지 확인한다.
- 계약 영향: none

## contract-6 — confirmed

- 제목: 상세 화면의 별표·삭제가 상세 캐시에 반영되지 않고, 안읽음 카운트 낙관 보정이 중복 차감된다
- 심각도: medium
- 위치: FE/entities/message/mutations.ts:30-47 · 63-77 · 208-250 · 303-325, FE/widgets/detail/detail.tsx:48-51 · 185-186, FE/widgets/detail/thread-message-item.tsx:37 · 70, FE/app/[locale]/mail/page.tsx:156-162
- 실패 시나리오: (a) 상세 헤더의 별표는 `message.isStarred`(detail 캐시)로 그려지고 토글 방향도 그 값으로 정해진다(detail.tsx:186). `applyStarChange` 는 pages 가 있는 목록 캐시만 고치고 무효화는 `refetchType:'none'` 이라, 활성 상세 쿼리는 다시 조회되지 않는다. 그래서 아이콘이 그대로이고, 다시 누르면 star 를 또 보낸다. 상세에서는 별표를 해제할 수 없다. 스레드 항목(detail 캐시)도 마찬가지다. 상세에서 삭제해도 URL messageId 와 detail 캐시가 남아 메일이 계속 보인다. 거기서 답장하면 MAIL_MESSAGE_NOT_FOUND 가 난다. (b) /mail 첫 로드에서 folders 가 오기 전 `listParams={accountId, folderId:undefined}` 로 계정 전체 목록이 조회돼 캐시에 남는다. 이후 받은편지함 목록과 겹치므로 `collectFolderUnreadDecrements` 가 같은 메시지를 캐시 수만큼 센다. 메일 1통을 읽으면 배지가 2 이상 줄고, AI 폴더 컨텍스트 캐시까지 있으면 더 줄어든다.
- 판정 근거: mutations.ts:63-77 은 id 중복 제거 없이 모든 캐시를 순회한다. page.tsx:156 은 folders 로딩 전 selectedFolderId=undefined 이고, queries.ts:76 은 accountId 만 있어도 쿼리를 켠다. delete onSuccess(321) 도 refetchType 'none' 이다.
- 수정 계획:
  1. FE mutations.ts: `patchMessageDetail(queryClient, ids, patch)` 를 추가해 `messageKeys.detail(id)` 의 `{data}` 에 isRead/isStarred 를 반영하고, 같은 함수로 thread 캐시(`['messages','thread',...]`, `ApiResponse<MailMessage[]>`)도 고친다. useStar/useUnstar/useMarkRead/useMarkUnread 의 onMutate 에 넣는다(롤백 스냅샷에도 포함). 별표는 서버가 같은 thread 전체로 전파하므로(mail.md:161) thread 캐시 전체를 같은 값으로 맞추는 것이 서버와 일치한다.
  2. useDeleteMessages·useMoveMessages onSuccess 에서 `removeQueries({queryKey: messageKeys.detail(id)})` 를 부른다. detail.tsx 의 삭제 핸들러는 성공 시 선택 해제 콜백(예: `onDeleted`)을 불러 page.tsx 가 `updateParams({messageId: undefined})` 하게 한다.
  3. collectFolderUnreadDecrements/Increments: `Map<messageId, {folderId, isRead}>` 로 먼저 중복을 없앤 뒤 folderId 별로 센다.
  - 주의: 1번 스냅샷 복원 범위가 넓어지므로 restoreMessageCaches 가 detail·thread 키도 되돌리는지 확인한다(현재 snapshot 은 `messageKeys.all` 전체라서 이미 포함된다).
- 테스트 아이디어: QueryClient 에 같은 메시지를 담은 목록 캐시 2개와 folder unreadCount=5 를 넣고 useMarkRead 를 실행했을 때 4 가 되는지 확인한다(현재는 3). detail 캐시 isStarred=false 에서 useStar 실행 후 true 인지 확인한다.
- 계약 영향: none

## contract-7 — confirmed

- 제목: 스레드의 마지막 메일이 내가 보낸 메일이면 답장 받는 사람이 나 자신으로 채워진다
- 심각도: medium
- 위치: FE/widgets/reply/reply-section.tsx:112-118, FE/widgets/detail/detail.tsx:110-113, FE/app/[locale]/mail/page.tsx:283 · 401, BE/service/domain/mail/mail-message.ts:516, BE/compose/mail.ts:575-581
- 실패 시나리오: 스레드 보기 하단 답장의 대상은 스레드의 마지막 메일이다. getThread 는 폴더와 무관하게 같은 threadId 를 묶으므로 보낸편지함의 내 메일이 마지막이 되기 쉽다. 이때 `defaultTo=[detail.fromAddress]`(=나)가 된다. 내 주소 제외는 Cc 계산(`excluded`)에만 적용된다. 전체 답장도 To=나, Cc=원래 수신자가 된다.
- 판정 근거: reply-section.tsx:117 에 from 이 내 계정인지 확인하는 분기가 없다. BE 기본값(:516)도 같은 규칙이다.
- 수정 계획: FE reply-section.tsx 를 아래처럼 고친다.
  - `const isFromMe = !!fromKey && myAddresses.has(fromKey)`
  - `defaultTo`: forward 면 [], isFromMe 면 `dedupeAddresses(detail.toAddresses, myAddresses)`, 아니면 [from]
  - `defaultCc`(reply-all): isFromMe 면 `dedupeAddresses(detail.ccAddresses, new Set([...myAddresses, ...defaultTo 주소]))`, 아니면 지금 로직에 defaultTo 주소를 excluded 에 추가
  - BE 기본 `to` 는 FE 가 항상 to 를 보내므로 선택 사항이다. 바꾼다면 `accountService.getById(original.accountId)` 의 email 과 비교해 같으면 `original.toAddresses` 를 쓴다.
- 테스트 아이디어: 수신자 계산을 순수 함수로 빼서 (a) 상대 → 나: To=상대, (b) 나 → 상대: To=상대, (c) 나 → 상대 + Cc 제3자, 전체 답장: To=상대, Cc=제3자, 나 제외 를 확인한다.
- 계약 영향: none

## contract-8 — confirmed

- 제목: 목록 offset 페이지네이션과 낙관적 행 제거가 겹쳐, 삭제한 개수만큼 다음 페이지에서 메일이 빠진다
- 심각도: medium
- 위치: FE/entities/message/queries.ts:55-78, FE/entities/message/mutations.ts:30-47 · 303-325, BE/compose/mail.ts:526 · 553-560
- 실패 시나리오: 1페이지(20통)에서 3통을 삭제하면 행은 낙관적으로 제거되지만 `refetchType:'none'` 이라 받은 페이지를 다시 읽지 않는다. 스크롤하면 page=2(offset 20)를 요청하는데, 서버 목록은 이미 3칸 당겨져 있어 원래 21~23번째가 다음 전체 재조회 전까지 보이지 않는다. 별표 뷰에서 별표를 해제(행 제거)해도 같다.
- 판정 근거: BE list 는 `offset=(page-1)*limit`, received_at desc 다. FE getNextPageParam 은 page+1 이다. 반면 이동(useMoveMessages)은 onSuccess 가 기본 refetchType(active)이라 재조회되므로 해당하지 않는다. 삭제와 별표 해제만 해당한다.
- 수정 계획: FE mutations.ts
  - useDeleteMessages onSuccess: `invalidateQueries({ queryKey: messageKeys.all })`(기본 active refetch)로 바꾼다. 대안은 `queryKey: ['messages','list']` 로 범위를 좁히는 것이다. folderKeys 는 그대로 'none' 이어도 된다.
  - useUnstar onSuccess: isStarred 목록만 다시 받도록 `invalidateQueries({ predicate: q => q.queryKey[1]==='list' && (q.queryKey[2] as MessageListParams)?.isStarred === true })` 를 추가한다.
  - 주의: T2-2(성능 때문에 refetchType 'none')의 취지는 star/markRead 에 대한 것이다. 행을 지우는 동작은 재조회가 정확성에 필요하다. 무한 쿼리 재조회는 로드된 페이지 수만큼 순차 요청한다.
- 테스트 아이디어: 목 서버에서 25건 중 3건을 지운 뒤 fetchNextPage 했을 때 화면에 22건이 모두 보이는지 확인하는 통합 테스트. 최소한 delete onSuccess 가 목록 쿼리를 refetch 하는지 spy 로 확인한다.
- 계약 영향: none(커서 페이지네이션은 장기 과제이고 그때는 additive)

## contract-9 — confirmed

- 제목: 검색 after:/before: 날짜 필터가 UTC 하루 경계로 전송돼 한국 시간과 9시간 어긋난다
- 심각도: low
- 위치: FE/widgets/search/search-panel.tsx:25-26 · 57-58, BE/dto/mail/message.ts:41-42, BE/compose/mail.ts:654-655
- 실패 시나리오: after:2026-12-13 → dateFrom=2026-12-13T00:00:00.000Z(KST 09:00)가 된다. 13일 00:00~08:59 KST 메일이 빠진다. before 는 14일 08:59 KST 까지 포함된다.
- 판정 근거: 접미사 상수가 'Z' 로 고정돼 있고, BE 는 z.coerce.date 결과를 received_at 과 그대로 비교한다. 날짜 연산자를 쓰는 경우에만 나타나서 심각도를 low 로 낮췄다.
- 수정 계획: FE search-panel.tsx 에서 `dateFrom = new Date(`${parsed.after}T00:00:00`).toISOString()`, `dateTo = new Date(`${parsed.before}T23:59:59.999`).toISOString()` 로 바꾼다(로컬 해석). 접미사 상수 두 개는 지운다. parseSearchQuery 가 이미 날짜 형식과 존재 여부를 검증하므로(parse-search-query.ts:17-22) toISOString 이 RangeError 를 낼 일은 없다. queryKey 에 들어가는 값이 바뀌는 것 말고는 부작용이 없다.
- 테스트 아이디어: TZ=Asia/Seoul 로 날짜 변환 함수를 테스트한다. '2026-12-13' → '2026-12-12T15:00:00.000Z'.
- 계약 영향: none

## contract-10 — confirmed

- 제목: 계정의 '활성(자동 동기화)'을 꺼도 자동 동기화가 계속 돈다
- 심각도: medium (fe-shell-5 와 같은 결함. 여기 하나로 합쳤다)
- 위치: FE/messages/ko.json:272-273, FE/widgets/account-settings/account-list.tsx:243-249, FE/app/[locale]/mail/page.tsx:118-142, BE/service/domain/mail/mail-sync.ts:218-223, BE/service/domain/mail/mail-account.ts:114-118, BE/service/domain/mail/mail-provider-factory.ts:46
- 실패 시나리오: '활성' 스위치를 끄고 저장해도 handleSyncAll(2분 주기 백그라운드, 창 복귀, 헤더 전체 동기화)이 isActive 와 상관없이 모든 계정에 POST /mail/sync 를 보낸다. BE syncAccount·getProvider·factory 도 isActive 를 보지 않는다. 자격증명이 만료된 계정이면 실패 토스트가 계속 반복된다.
- 판정 근거: 문구는 "이 계정을 자동으로 동기화합니다"인데, isActive 는 update 에서 저장만 되고(mail-account.ts:94-101) 어디서도 읽히지 않는다.
- 수정 계획: FE page.tsx handleSyncAll 의 `accounts.map` 앞에 `accounts.filter((account) => account.isActive !== false)` 를 넣는다. 사이드바 수동 동기화(handleSync)와 과거 동기화는 허용한다. FE MailAccount 타입에 isActive 가 있는지 확인하고, 없으면 추가한다(응답에는 이미 있다). BE 에서도 막을지(syncAccount 에서 비활성 계정은 0건 성공)는 선택 사항이다. 수동 동기화까지 막게 되므로 이번에는 FE 만 고치는 것을 권장한다.
- 테스트 아이디어: handleSyncAll 의 대상 선정을 순수 함수로 빼서 isActive=false 계정이 빠지는지 확인한다.
- 계약 영향: none

## fe-shell-1 — confirmed

- 제목: 선택 계정이 URL 과 따로 노는 state 로 관리되어, 뒤로/앞으로 가기나 삭제된 계정 URL 로 들어오면 엉뚱한 계정·폴더 조합으로 목록을 요청한다
- 심각도: high
- 위치: FE/app/[locale]/mail/page.tsx:64-83 · 156-162 · 186-203 · 337-347 · 431-440, BE/compose/mail.ts:529-536
- 실패 시나리오: (1) A/X → B/Y 로 이동한 뒤 뒤로 가기를 하면 URL 은 A/X 로 돌아가지만 `selectedAccountId` state 는 B 로 남는다. listParams={accountId:B, folderId:X} 가 되어 빈 목록이 나오고, 사이드바는 X 를 강조하고, 헤더·작성·AI 는 B 를 가리킨다. (2) 설정(/mail/settings, 다른 페이지라 MailPage 가 다시 마운트됨)에서 계정 5를 삭제한 뒤 뒤로 가기로 ?accountId=5 에 오면 state 초기값이 5 가 된다. accounts[0] 폴백이 일어나지 않고(`selectedAccountId ?? accounts[0]`), 폴더 조회는 404, 목록은 BE 가 빈 배열을 준다. ComposeDialog 기본 계정이 5 라 발송이 실패한다.
- 판정 근거: page.tsx:72 는 useState 초기값으로만 URL 을 읽는다. folderId/starred/messageId 는 매 렌더 URL 에서 파생한다(:155-158). accounts 에 있는지 검증하지 않는다.
- 수정 계획: FE page.tsx
  - `selectedAccountId` state 와 setter 호출 3곳(:187·193·199)을 지운다.
  - `const accountIdFromUrl = accountIdParam ? Number(accountIdParam) : undefined`
  - `const effectiveAccountId = accounts.some((a) => a.id === accountIdFromUrl) ? accountIdFromUrl : accounts[0]?.id`
  - folderId: `folderIdParam` 이 있고 (folders 로딩 전이거나 folders 에 그 id 가 있으면) 그대로 쓰고, folders 가 로드됐는데 없으면 inbox 로 대체한다. 로딩 전 처리는 첫 로드 깜빡임(contract-6 b)과도 엮여 있으니 일관되게 정한다.
  - 핸들러는 updateParams 만 부른다.
  - 주의: accounts 로딩 중에는 effectiveAccountId 가 undefined 가 된다. 지금도 같으므로 isPreparing 경로가 이를 덮는다. ComposeDialog 는 `effectiveAccountId &&` 로 이미 막혀 있다.
- 테스트 아이디어: 계정 선택 로직을 `resolveAccountId(param, accounts)` 순수 함수로 빼서 존재하는 id / 없는 id / 빈 목록을 확인한다. 수동으로는 A→B 이동 후 뒤로 가기에서 목록이 A/X 인지 본다.
- 계약 영향: none

## fe-shell-2 — confirmed

- 제목: 과거 메일 동기화(useHistoricalSync) 상태·커서·실행 플래그가 계정별로 나뉘지 않아, 계정을 바꾸면 다른 계정에 잘못 표시되고 다른 계정의 커서로 동기화된다
- 심각도: high
- 위치: FE/entities/sync/use-historical-sync.ts:21-124, FE/app/[locale]/mail/page.tsx:85-95 · 124 · 234-236 · 294-300 · 342-346, FE/features/sync/sync-progress-banner.tsx:20, BE/service/domain/mail/mail-sync.ts:381
- 실패 시나리오: A 동기화 중에 B 로 바꾸면 ① syncingIds 에 B 가 들어가(page.tsx:93-95) B 에 스피너가 돌고, 배너에는 A 의 진행률이 보인다. ② handleSyncAll 이 현재 선택 계정 B 를 건너뛰고(:124) A 에 증분을 건다. ③ A 가 오류로 끝나면 resumeCursorRef 에 A 의 커서가 남는다. B 에서 재시도하거나 B 가 자동 재개되면 start() 가 `{accountId:B, cursor:A커서}` 를 보내고, BE 는 `options.cursor ?? session.cursor` 이므로 A 커서를 쓴다. ④ A 가 'completed' 로 남으면 B 의 needsSync 자동 시작(state==='idle' 조건)이 막히고 배너도 null 이 된다. ⑤ 선택되지 않은 계정의 '과거 동기화' 메뉴는 조용히 무시된다(:343).
- 판정 근거: 훅 state 는 accountId 와 묶여 있지 않다. accountId 가 바뀔 때 초기화되는 것은 didAutoResumeRef 하나뿐이다(:108-110). start 클로저는 시작 시점의 accountId 로 루프를 계속 돈다.
- 수정 계획 (최소 수정):
  1. 훅에 `runningAccountIdRef`(또는 state)를 두고 start 할 때 기록한다. 반환값에 `runningAccountId` 를 추가한다.
  2. accountId 가 바뀌면(useEffect) 실행 중이 아닐 때 state/progress/error/resumeCursorRef 를 초기화한다. 실행 중이면 state 는 유지하되, 반환하는 표시용 state 를 `runningAccountId === accountId ? state : 'idle'` 로 계산한다.
  3. resumeCursorRef 를 `Map<accountId, cursor>` 로 바꾼다. start 는 자기 계정의 커서만 쓴다.
  4. page.tsx: syncingIds 와 handleSyncAll 건너뛰기에 effectiveAccountId 대신 `historicalSync.runningAccountId` 를 쓴다. ⑤는 메뉴를 비활성화하거나 계정 전환 후 시작한다.
  - 구조적으로는 계정별 외부 store(모듈 Map + useSyncExternalStore)가 깔끔하고, fe-shell-3 의 재마운트 문제도 함께 풀린다. fe-shell-3 과 같이 작업하는 것을 권장한다.
- 테스트 아이디어: 훅 테스트로 accountId=1 로 start(목 mutation 이 오류) → accountId=2 로 rerender → start 했을 때 mutation 인자 cursor 가 undefined 인지 확인한다. 표시 state 가 계정 2 에서 'idle' 인지도 본다.
- 계약 영향: none

## fe-shell-3 — confirmed

- 제목: 과거 메일 동기화 루프가 언마운트돼도 멈추지 않아, 설정에 다녀오면 같은 계정의 루프가 두 개 동시에 돈다
- 심각도: medium
- 위치: FE/entities/sync/use-historical-sync.ts:45-103 · 112-116, FE/app/[locale]/mail/page.tsx:234-236, BE/service/domain/mail/mail-sync.ts:342-346 · 381-394
- 실패 시나리오: 초기 과거 동기화 중에 /mail/settings 로 갔다가 돌아오면 이전 루프는 abort 되지 않고 계속 배치를 보낸다(mutateAsync 는 observer 가 언마운트돼도 실행된다). 새 훅은 runningRef=false 이고, needsSync(lastSyncAt null) 또는 서버 세션 running/paused 자동 재개 때문에 cursor=undefined 로 두 번째 루프를 시작한다. 첫 루프 배치가 진행 중이면 서버는 그 세션을 error 로 바꾸고 새 세션을 최신부터 만든다. 첫 루프 응답은 옛 세션을 paused 로 덮어쓴다. 그 결과 두 줄 배치, 이중 집계, 세션 상태 경합이 생긴다.
- 판정 근거: stop() 을 부르는 곳이 없고, 언마운트 cleanup 도 없다. settings 는 별도 페이지라 MailPage 가 언마운트된다.
- 수정 계획:
  1. FE use-historical-sync.ts 에 `useEffect(() => () => { abortRef.current = true }, [])` 를 넣는다. 루프는 진행 중인 배치가 끝난 뒤 멈춘다.
  2. 진행 중인 배치가 끝나기 전에 재마운트된 훅이 새 루프를 시작하지 않도록, 모듈 단위 `runningLoops: Map<accountId, Promise<void>>` 를 두어 start 할 때 같은 계정의 루프가 있으면 그것을 await 한 뒤(또는 거기에 다시 붙어) 시작한다. 이전 루프가 끝난 뒤 cursor=undefined 로 시작하면 서버가 paused 세션의 커서를 이어받는다(mail-sync.ts:381).
  - fe-shell-2 의 계정별 store 로 옮기면 1·2 가 자연스럽게 해결된다.
- 테스트 아이디어: 훅을 렌더해 start → unmount → 목 mutation 을 resolve 했을 때 다음 mutation 이 호출되지 않는지 확인한다. 재마운트 후 start 할 때 이전 promise 가 끝나기 전에는 mutation 이 호출되지 않는지도 확인한다.
- 계약 영향: none

## fe-shell-4 — confirmed

- 제목: 초기 과거 동기화 자동 시작을 '선택 계정 && lastSyncAt===null' 로만 판정해, 새 Gmail 계정은 최신 100건만 남거나 매 로드마다 처음부터 다시 받는다
- 심각도: medium
- 위치: FE/app/[locale]/mail/page.tsx:87 · 118-142 · 234-236, FE/entities/sync/use-historical-sync.ts:40-43, FE/entities/sync/use-background-sync.ts:13-24, FE/features/account-management/gmail-oauth-button.tsx:32-35, FE/app/[locale]/mail/settings/page.tsx:21-26, BE/compose/mail.ts:383-399, BE/service/domain/mail/mail-account.ts:120-127, BE/service/domain/mail/mail-sync.ts:330-429
- 실패 시나리오: (1) Gmail OAuth 는 redirect=현재 URL(설정 페이지)로 돌아온다. '메일로 돌아가기'(/mail)를 누르면 accounts[0] 이 선택된다. 2분 안에 새 계정을 고르지 않으면 handleSyncAll 이 새 계정에 증분 동기화를 건다. folder 커서가 없으므로 초기 경로(폴더당 100건)를 타고, 락 획득과 성공·실패 기록 때 lastSyncAt 이 설정된다. 그 뒤로는 needsSync 가 false 라서 과거 동기화가 시작되지 않고 배너도 뜨지 않는다. (2) syncHistorical 은 lastSyncAt 을 갱신하지 않고, 완료 시 accounts 도 무효화하지 않는다. 자동 동기화를 끈 사용자는 lastSyncAt 이 null 로 남아 새로고침마다 새 세션으로 처음부터 다시 받는다(getActiveSession 은 running/paused 만 본다. compose/mail.ts:411).
- 판정 근거: needsSync 는 page.tsx:87 하나뿐이고 선택 계정만 본다. syncHistorical 에는 updateSyncStatus 호출이 없다. tryAcquireSyncLock 과 updateSyncStatus 가 lastSyncAt 을 바꾼다.
- 수정 계획:
  1. FE settings: OAuth 성공(`?success=true`)으로 돌아오면 accounts 를 다시 받고, lastSyncAt===null 인 계정 가운데 id 가 가장 큰 것으로 `/mail?accountId=<id>` 로 이동한다(IMAP 추가 경로와 동작을 맞춘다). OAuth 콜백 redirect 쿼리에 새 계정 id 를 넣는 방식은 BE 계약 변경이므로 쓰지 않는다.
  2. FE page.tsx handleSyncAll: `account.lastSyncAt === null` 인 계정은 증분 대상에서 뺀다. 과거 동기화가 먼저 돌아야 하기 때문이다. 수동 단일 동기화는 허용한다.
  3. FE use-historical-sync.ts 완료 분기: 해당 계정에 증분 동기화를 1회 실행하고(useSyncIncremental) accountKeys 를 무효화한다. 그러면 lastSyncAt 이 생기고 folder 커서도 생겨 이후 증분이 정상 경로를 탄다.
  - 주의: 2번 때문에 선택된 적 없는 새 계정은 선택될 때까지 동기화되지 않는다. 1번으로 새 계정이 바로 선택되므로 실제로는 짧은 구간이다.
- 테스트 아이디어: handleSyncAll 대상 선정 순수 함수에서 lastSyncAt=null 계정이 빠지는지 확인한다. 훅 테스트로 hasMore=false 응답 뒤 incremental mutation 이 1회 호출되는지 확인한다.
- 계약 영향: none

## fe-shell-5 — refuted (중복: contract-10)

- 설정의 '활성' 스위치를 꺼도 자동 동기화가 계속 실행된다는 결함으로, contract-10 과 원인·위치·수정이 같다. 수정은 contract-10 항목대로 한다.

## fe-shell-6 — confirmed

- 제목: 세션이 만료되면 401 을 처리하지 않아 로그인으로 보내지 않고, 백그라운드 동기화 실패 토스트가 주기마다 반복된다
- 심각도: medium
- 위치: FE/shared/lib/api.ts:21-43, FE/shared/lib/query-provider.tsx:12-27, FE/app/[locale]/mail/page.tsx:118-142, FE/entities/auth/use-session.ts:6-15, FE/app/[locale]/mail/layout.tsx:9-13
- 실패 시나리오: 탭을 열어 둔 채 세션이 만료되면 모든 API 가 401 을 돌려준다. layout 의 getServerSession 은 layout 이 다시 렌더될 때만 실행되는데, 같은 페이지 안의 searchParams 이동에서는 layout 이 다시 렌더되지 않는다. apiFetch 는 일반 오류로 던지고, QueryCache 에 onError 가 없어 목록은 3회 재시도 뒤 오류 상태가 된다. handleSyncAll 은 주기마다 'N개 계정 동기화 실패' 토스트를 띄운다. useSession 은 null 이 되어 헤더가 빈칸이 된다. 로그인으로 보내지 않는다.
- 판정 근거: 위 파일 어디에도 401 분기나 세션 null 처리가 없다.
- 수정 계획: FE query-provider.tsx 에 `queryCache: new QueryCache({ onError })` 를 추가하고, MutationCache onError 에도 `error instanceof ApiRequestError && error.status === 401` 이면 `queryClient.clear()` 후 `window.location.href = '/<locale>/login'`(또는 router)로 보내는 공용 핸들러를 둔다. 한 번만 실행되게 플래그를 둔다. 기본 `retry` 를 401 에서는 하지 않도록 `retry: (count, err) => !(err instanceof ApiRequestError && err.status === 401) && count < 3` 로 바꾼다. handleSyncAll 은 실패 중 401 이 있으면 실패 토스트를 띄우지 않는다. use-chat-stream·첨부 fetch 처럼 apiFetch 를 거치지 않는 경로는 최소한 401 일 때 같은 핸들러를 부르게 한다.
- 테스트 아이디어: QueryClient 에 401 을 던지는 쿼리를 실행했을 때 리다이렉트 함수(주입 가능한 형태로 분리)가 1회 호출되는지 확인한다.
- 계약 영향: none

## fe-shell-7 — confirmed

- 제목: 검색창이 URL q 변경을 무조건 입력값에 덮어써서, 입력 중 글자가 사라지고 한글 조합이 깨진다
- 심각도: medium
- 위치: FE/widgets/header/mail-header.tsx:97-127, FE/app/[locale]/mail/page.tsx:169-179 · 225-227
- 실패 시나리오: 'hel' 입력 후 300ms 가 지나면 onSearch → router.push(?q=hel) 가 실행되고, URL 커밋은 RSC 왕복 뒤에 일어난다. 그 사이 입력한 글자는, 커밋 시점에 `searchQuery !== prevSearchQuery` 이므로 `setSearchValue('hel')` 로 덮어써진다. IME 조합 중이면 음절이 깨진다. 디바운스마다 push 하므로 히스토리도 쌓인다.
- 판정 근거: mail-header.tsx:101-104 는 입력 중인지, 마지막으로 내보낸 값이 무엇인지 보지 않는다. updateParams 는 항상 router.push 다. 덮어쓰기가 일어나는지는 RSC 왕복 시간 동안 사용자가 계속 입력하는지에 달렸지만, 코드상 경쟁 구간은 실재한다.
- 수정 계획: FE mail-header.tsx 에서 `lastEmittedRef` 를 두어 onSearch 할 때 값을 기록하고, 렌더 중 동기화는 `searchQuery !== prevSearchQuery && searchQuery !== lastEmittedRef.current` 일 때만 setSearchValue 하게 한다. ref 를 렌더 중에 읽으면 React Compiler 경고가 날 수 있으니, 내보낸 값을 state 로 두는 방식도 검토한다. compositionstart~end 동안에는 디바운스를 미룬다. page.tsx handleSearch 는 `router.replace` 를 쓰도록 updateParams 에 옵션을 추가한다.
- 테스트 아이디어: 컴포넌트 테스트로 'hel' 입력 → onSearch 호출 → 'hello' 입력 → searchQuery prop 을 'hel' 로 rerender 했을 때 입력값이 'hello' 로 남는지 확인한다.
- 계약 영향: none

## fe-shell-8 — confirmed

- 제목: 헤더의 'N분 전 업데이트됨'이 성공이 아니라 시도·락 시각을 표시한다
- 심각도: low
- 위치: FE/widgets/header/mail-header.tsx:288-292, FE/app/[locale]/mail/page.tsx:319, BE/compose/mail.ts:383-399, BE/service/domain/mail/mail-account.ts:120-127
- 실패 시나리오: 자격증명이 깨진 계정도 동기화를 시도할 때마다 lastSyncAt 이 now 가 된다(락 획득·error 기록). 그래서 헤더에 '방금 업데이트됨'이 계속 보인다.
- 판정 근거: 헤더는 lastSyncStatus 를 보지 않는다.
- 수정 계획: FE page.tsx 에서 `lastSyncStatus={selectedAccount?.lastSyncStatus ?? null}` 도 넘기고, mail-header.tsx 에서 'error' 면 '동기화 실패' 문구(i18n 키 추가), 'running' 이면 '동기화 중' 문구를 쓰거나 숨긴다. 정확한 마지막 성공 시각이 필요하면 BE lastSuccessfulSyncAt 을 추가해야 하는데, 이는 additive 이고 이번 범위 밖이다.
- 테스트 아이디어: 헤더 렌더 테스트로 status 별 문구를 확인한다.
- 계약 영향: none

## fe-shell-9 — confirmed

- 제목: 로그인 버튼이 better-auth 의 HTTP 오류 응답을 놓쳐 스피너 상태로 잠긴다
- 심각도: low
- 위치: FE/app/[locale]/login/page.tsx:24-32, FE/shared/auth/auth-client.ts:5-7, FE/node_modules/@better-fetch/fetch/dist/index.js:592-599
- 실패 시나리오: 5xx·429·403 이면 signIn.social 이 throw 하지 않고 `{data:null, error}` 를 돌려준다. catch 가 실행되지 않아 isPending 이 true 로 남는다.
- 판정 근거: better-fetch 는 `options.throw` 일 때만 throw 한다. auth-client 는 throw 옵션 없이 생성된다.
- 수정 계획: FE login/page.tsx 에서 `const { error } = await signIn.social(...)` 로 받고, error 면 `toast.error(t('loginFailed'))` 와 `setIsPending(false)` 를 실행한다. 네트워크 예외용 catch 는 그대로 둔다. mail-header.tsx:108-111 handleLogout 도 signOut 의 error 를 확인해 실패하면 토스트를 띄운다.
- 테스트 아이디어: authClient.signIn.social 을 목으로 `{error:{status:500}}` 를 돌려주게 했을 때 버튼이 다시 활성화되는지 확인한다.
- 계약 영향: none

## fe-shell-10 — confirmed

- 제목: 백그라운드 동기화 워커가 탭이 숨겨졌는지 확인하지 않아, 숨긴 탭·여러 탭이 각자 주기적으로 전체 동기화한다(T2-7 완료 표기와 실제 코드가 다름)
- 심각도: low
- 위치: FE/entities/sync/use-background-sync.ts:21-24, FE/docs/history/2026-07-process-rounds-1-6-and-uiux.md:116 · 155
- 실패 시나리오: 숨긴 탭에서도 Worker interval 이 돌아 모든 계정에 POST /mail/sync 를 보낸다. 탭이 여러 개면 탭 수만큼 늘어난다.
- 판정 근거: worker.onmessage 는 바로 syncAll 을 부른다. `git log -S visibilityState` 결과, 이 훅에서 visibilityState 는 최초 커밋(149a177)의 visibilitychange 핸들러에만 있고 tick 게이팅이 추가된 적은 없다. 문서 :155 의 요약에는 "worker visibility(별도)"라고 되어 있어 미완료로 보인다. 숨긴 탭 알림처럼 백그라운드 동기화가 필요한 기능은 현재 없다(handleSyncAll 은 토스트만 띄운다).
- 수정 계획: FE use-background-sync.ts onmessage 첫 줄에 `if (document.visibilityState !== 'visible') return` 을 넣는다. 복귀할 때는 visibilitychange 핸들러가 따라잡는다. 다중 탭 리더 선출(Web Locks `navigator.locks.request('mail-bg-sync', {ifAvailable:true}, ...)`)은 선택 사항이다. 히스토리 문서 T2-7 표기를 실제 상태에 맞게 고친다. 덧붙여 `useBackgroundSync(stableSyncAll)` 의 stableSyncAll 은 렌더마다 새 함수라서, React Compiler 가 메모하지 않으면 렌더마다 워커가 다시 만들어진다(T2-7 이 언급한 취약점). 훅 내부에서 syncAll 을 ref 로 받아 effect 의존성에서 빼는 것을 같이 검토한다.
- 테스트 아이디어: visibilityState 를 'hidden' 으로 목킹하고 worker 메시지를 흉내 냈을 때 syncAll 이 호출되지 않는지 확인한다.
- 계약 영향: none
