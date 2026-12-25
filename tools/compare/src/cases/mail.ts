import type { Actor } from '../session'
import type { CapturedResponse, CompareCase, CompareSuite, MailboxSeed, Normalizer, RequestSpec, Saved, UpstreamFixture } from '../types'

const MAIL = '/api/mail'
const ACCOUNTS = `${MAIL}/accounts`
const MESSAGES = `${MAIL}/messages`
const DRAFTS = `${MAIL}/drafts`
const SYNC = `${MAIL}/sync`
const UPLOADS = `${MAIL}/uploads`
const GMAIL = 1
const SERVER = 2
const FRESH = 8
const STATE_KEY = 'state'
const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3])
const GUARD_FIRST = { status: 401, reason: '가드가 본문 검증보다 먼저' }
const BLOCKED_PROGRAM = { status: 422, reason: '원본은 확장자 오류의 상태 코드가 빠져 있음' }
const COUNTED_FIRST = { status: 400, reason: '요청 한도를 본문 검증보다 먼저 셈' }
const NOTHING_TO_CHANGE = { status: 200, reason: '바꿀 것이 없으면 그대로 성공' }
const SAVED_LOGIN = { status: 200, reason: '로그인 실패를 메일 서버 오류로 통일' }

/** What the new hub adds to answers. */
const LIMITED = ['header x-ratelimit-limit', 'header x-ratelimit-remaining']
const OUTCOME: Partial<CompareCase> = { additions: ['body.data.updatedIds', 'body.data.remoteFailedIds'] }
const HISTORY: Partial<CompareCase> = { additions: LIMITED }
const SYNCHRONIZED = 'body.data.isSkipped'
const TESTED: Partial<CompareCase> = { additions: [...LIMITED, 'body.data.imap', 'body.data.smtp'] }
const STATUS: Partial<CompareCase> = { additions: ['errorMessage', 'folderId', 'lastBatchAt', 'hasMore'].map((name) => `body.data.${name}`) }
const CONNECTION: Partial<CompareCase> = { additions: ['body.data.connection'] }
/** MySQL leaves most messages of an account behind when it deletes them by itself. */
export const DELETES_CONTENTS = { count: 4, reason: '계정을 잠그고, 첨부의 저장소 키를 모으고, 메일과 폴더를 직접 지움' }

const MESSAGE_LOOKUP = /format=full$/
const NEW_IDS: Normalizer[] = [
    { pattern: /"id":\d+(?=,"(?:message_id|account_id":8,"remote_folder_id)")/g, label: 'id' },
    { pattern: /"folder_id":\d+/g, label: 'id' },
]
const COUNTED_LABEL = /\/labels\/SENT$/

export const VOLATILE_MAIL: Normalizer[] = [
    { pattern: /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, label: 'uuid' },
    { pattern: /(?<=state=)[A-Za-z0-9_.-]+/g, label: 'state' },
    { pattern: /"(?:imap|smtp)_port":\d+/g, label: 'port' },
    { pattern: /"credentials":"v2:[^"]+"/g, label: 'credentials' },
    { pattern: /(?<="error_message":)"(?:[^"\\]|\\.)*"/g, label: 'reason' },
]

const json = (value: unknown) => JSON.stringify(value)
const encode = (text: string) => Buffer.from(text).toString('base64url')

type Attachment = { id: string; name: string; type: string; size: number; contentId?: string }
type MessageOptions = {
    labels: string[]
    text?: string
    html?: string
    snippet?: string
    threadId?: string
    headers?: [string, string][]
    attachments?: Attachment[]
}

const createPart = (partId: number, mimeType: string, text: string | undefined) =>
    text === undefined ? [] : [{ partId: String(partId), mimeType, filename: '', headers: [], body: { size: text.length, data: encode(text) } }]

const createRawMessage = (id: string, { labels, text, html, snippet, threadId, headers = [], attachments = [] }: MessageOptions) =>
    json({
        id,
        threadId,
        labelIds: labels,
        snippet,
        historyId: '150',
        internalDate: '1785981600000',
        payload: {
            partId: '',
            mimeType: 'multipart/mixed',
            filename: '',
            headers: headers.map(([name, value]) => ({ name, value })),
            body: { size: 0 },
            parts: [
                ...createPart(0, 'text/plain', text),
                ...createPart(1, 'text/html', html),
                ...attachments.map(({ id: attachmentId, name, type, size, contentId }, index) => ({
                    partId: String(index + 2),
                    mimeType: type,
                    filename: name,
                    headers: [
                        { name: 'Content-Disposition', value: contentId ? 'inline' : 'attachment' },
                        ...(contentId ? [{ name: 'Content-ID', value: `<${contentId}>` }] : []),
                    ],
                    body: { attachmentId, size },
                })),
            ],
        },
    })

const createMessage = (id: string, { headers = [], text = '본문', ...options }: MessageOptions) =>
    createRawMessage(id, {
        threadId: `thread-${id}`,
        text,
        snippet: text,
        headers: [
            ['From', '"홍, 길동" <hong@example.test>'],
            ['To', 'me@gmail.test, "박 아무개" <park@example.test>'],
            ['Subject', `제목 ${id}`],
            ['Date', 'Wed, 5 Aug 2026 11:00:00 +0900'],
            ['Message-ID', `<${id}@example.test>`],
            ...headers,
        ],
        ...options,
    })

const LABELS = json({
    labels: [
        { id: 'INBOX', name: 'INBOX', type: 'system' },
        { id: 'SENT', name: 'SENT', type: 'system' },
        { id: 'TRASH', name: 'TRASH', type: 'system' },
        { id: 'DRAFT', name: 'DRAFT', type: 'system' },
        { id: 'UNREAD', name: 'UNREAD', type: 'system' },
        { id: 'STARRED', name: 'STARRED', type: 'system' },
        { id: 'CATEGORY_SOCIAL', name: 'CATEGORY_SOCIAL', type: 'system' },
        { id: 'Label_1', name: '업무 (새 이름)', type: 'user' },
    ],
})
const INBOX_HISTORY = json({
    history: [
        { id: '101', messagesAdded: [{ message: { id: 'n1', threadId: 'thread-n1', labelIds: ['INBOX', 'UNREAD'] } }] },
        { id: '102', labelsRemoved: [{ message: { id: 'm1' }, labelIds: ['INBOX'] }] },
        { id: '103', labelsAdded: [{ message: { id: 'm9' }, labelIds: ['IMPORTANT'] }] },
    ],
    nextPageToken: 'page-2',
    historyId: '190',
})
const INBOX_HISTORY_END = json({
    history: [
        { id: '104', messagesDeleted: [{ message: { id: 'm2' } }] },
        { id: '105', messagesAdded: [{ message: { id: 'gone' } }] },
    ],
    historyId: '200',
})
const LABEL_HISTORY = json({ history: [{ id: '110', labelsRemoved: [{ message: { id: 'm5' }, labelIds: ['UNREAD'] }] }], historyId: '200' })
const NO_HISTORY = json({ historyId: '200' })

export const MAIL_UPSTREAM: UpstreamFixture[] = [
    { match: /\/profile#mail-(valid|renewed)-token$/, body: json({ emailAddress: 'me@gmail.test', historyId: '200' }) },
    { match: /\/profile#mail-fresh-token$/, body: json({ emailAddress: 'fresh@gmail.test', historyId: '500' }) },
    { match: /gmail\/v1.*#(mail-expired-token|mail-revoked-token|connected-known)$/, status: 401, body: json({ error: { code: 401 } }) },
    {
        match: /oauth2\.googleapis\.com\/token .*refresh_token=mail-expired-refresh/,
        body: json({ access_token: 'mail-renewed-token', expires_in: 3600 }),
    },
    { match: /oauth2\.googleapis\.com\/token .*refresh_token=mail-revoked-refresh/, status: 400, body: json({ error: 'invalid_grant' }) },
    {
        match: /oauth2\.googleapis\.com\/token .*code=new/,
        body: json({
            access_token: 'connected-new',
            refresh_token: 'refresh-new',
            expires_in: 3600,
            scope: 'openid email https://www.googleapis.com/auth/gmail.modify',
        }),
    },
    { match: /oauth2\.googleapis\.com\/token .*code=known/, body: json({ access_token: 'connected-known', expires_in: 3600, scope: 'email drive' }) },
    { match: /oauth2\.googleapis\.com\/token .*code=/, status: 400, body: json({ error: 'invalid_grant' }) },
    { match: /userinfo#connected-new$/, body: json({ sub: 'google-new', email: 'new+box@gmail.test' }) },
    { match: /userinfo#connected-known$/, body: json({ sub: 'google-revoked', email: 'expired@gmail.test' }) },

    { match: /\/labels#mail-valid-token$/, body: LABELS },
    { match: /\/history\?.*labelId=INBOX&pageToken=page-2#mail-valid-token$/, body: INBOX_HISTORY_END },
    { match: /\/history\?startHistoryId=100&.*labelId=INBOX#mail-valid-token$/, body: INBOX_HISTORY },
    { match: /\/history\?startHistoryId=100&.*labelId=Label_1#mail-valid-token$/, body: LABEL_HISTORY },
    { match: /\/history\?startHistoryId=100&.*labelId=TRASH#mail-valid-token$/, status: 404, body: json({ error: { code: 404 } }) },
    { match: /\/history\?.*#mail-valid-token$/, body: NO_HISTORY },
    { match: /\/messages\?maxResults=100&labelIds=TRASH#mail-valid-token$/, body: json({ messages: [{ id: 'm4' }], resultSizeEstimate: 1 }) },
    {
        match: /\/messages\?maxResults=10&labelIds=INBOX&pageToken=page-2#mail-valid-token$/,
        body: json({ messages: [{ id: 'h1' }], nextPageToken: 'page-3', resultSizeEstimate: 40 }),
    },
    {
        match: /\/messages\?maxResults=10&labelIds=INBOX&pageToken=page-3#mail-valid-token$/,
        body: json({ messages: [{ id: 'h1' }, { id: 'h2' }], resultSizeEstimate: 40 }),
    },
    { match: /\/messages\?.*labelIds=SENT.*#mail-valid-token$/, status: 500, body: 'oops' },
    {
        match: /\/messages\/m1\?format=full#mail-valid-token$/,
        body: createRawMessage('m1', {
            labels: ['Label_1'],
            threadId: 't1',
            text: '내일 회의가 있습니다',
            html: '<p>내일 회의가 있습니다 <img src="cid:logo"></p>',
            snippet: '내일 회의가',
            headers: [
                ['Message-ID', '<m1@example.test>'],
                ['Subject', '회의 안내 메일입니다'],
            ],
            attachments: [
                { id: 'att-1', name: '보고서 (최종).pdf', type: 'application/pdf', size: 11 },
                { id: 'att-logo', name: 'logo.png', type: 'image/png', size: 4, contentId: 'logo' },
            ],
        }),
    },
    {
        match: /\/messages\/m4\?format=full#mail-valid-token$/,
        body: createRawMessage('m4', {
            labels: ['TRASH'],
            threadId: 't4',
            text: '회의 취소',
            snippet: '회의 취소',
            headers: [['Subject', '버린 회의 안내']],
        }),
    },
    {
        match: /\/messages\/m5\?format=full#mail-valid-token$/,
        body: createRawMessage('m5', { labels: ['Label_1'], attachments: [{ id: 'att-stale', name: '바뀐 첨부.txt', type: 'text/plain', size: 5 }] }),
    },
    {
        match: /\/messages\/n1\?format=full#mail-valid-token$/,
        body: createMessage('n1', {
            labels: ['INBOX', 'UNREAD', 'STARRED'],
            html: '<p>새 <b>메일</b> <img src="cid:pic@x"></p>',
            attachments: [
                { id: 'n1-a', name: '자료.zip', type: 'application/zip', size: 10 },
                { id: 'n1-b', name: 'pic.png', type: 'image/png', size: 20, contentId: 'pic@x' },
            ],
            headers: [
                ['In-Reply-To', '<m2@example.test>'],
                ['References', '<m1@example.test> <m2@example.test>'],
                ['Cc', 'cc@example.test'],
            ],
        }),
    },
    { match: /\/messages\/h1\?format=full#mail-valid-token$/, body: createMessage('h1', { labels: ['INBOX'] }) },
    { match: /\/messages\/h2\?format=full#mail-valid-token$/, body: createMessage('h2', { labels: ['INBOX'], html: '<p>옛 메일</p>' }) },
    { match: /\/messages\/gone\?format=full#mail-valid-token$/, status: 404, body: json({ error: { code: 404 } }) },
    { match: /\/attachments\/att-1#mail-valid-token$/, body: json({ size: 11, data: encode('pdf 내용') }) },
    { match: /\/attachments\/att-logo#mail-valid-token$/, body: json({ size: 4, data: encode('logo') }) },
    { match: /\/attachments\/att-stale#mail-valid-token$/, body: json({ size: 5, data: encode('stale') }) },
    { match: /\/attachments\/att-broken#mail-valid-token$/, status: 400, body: json({ error: { code: 400 } }) },
    { match: /\/messages\/(?:\w+\/modify|batchModify) .*#mail-valid-token$/, body: '{}' },
    { match: /\/messages\/\w+\/trash#mail-valid-token$/, body: '{}' },
    { match: /\/messages\/send .*#mail-valid-token$/, body: json({ id: 'sent-1', threadId: 't1' }) },

    {
        match: /\/labels#mail-fresh-token$/,
        body: json({
            labels: [
                { id: 'INBOX', name: 'INBOX' },
                { id: 'SENT', name: 'SENT' },
            ],
        }),
    },
    { match: /\/labels\/INBOX#mail-fresh-token$/, body: json({ id: 'INBOX', name: 'INBOX', messagesTotal: 12, messagesUnread: 3 }) },
    { match: /\/labels\/SENT#mail-fresh-token$/, body: json({ id: 'SENT', name: 'SENT', messagesTotal: 4, messagesUnread: 0 }) },
    {
        match: /\/messages\?maxResults=\d+&labelIds=INBOX#mail-fresh-token$/,
        body: json({ messages: [{ id: 'f1' }, { id: 'f2' }], resultSizeEstimate: 2 }),
    },
    { match: /\/messages\?maxResults=\d+&labelIds=SENT#mail-fresh-token$/, body: json({ messages: [{ id: 'f2' }], resultSizeEstimate: 1 }) },
    { match: /\/messages\/f1\?format=full#mail-fresh-token$/, body: createMessage('f1', { labels: ['INBOX'] }) },
    { match: /\/messages\/f2\?format=full#mail-fresh-token$/, body: createMessage('f2', { labels: ['INBOX', 'SENT', 'UNREAD'] }) },
    { match: /\/history\?.*#mail-fresh-token$/, body: json({ historyId: '500' }) },
]

const lines = (...parts: string[]) => parts.join('\r\n')
const simpleMessage = (index: number) => ({
    source: lines(
        `From: sender${index} <sender${index}@example.test>`,
        'To: me@mail.test',
        `Subject: Message ${index}`,
        `Date: Mon, ${index} Jun 2026 09:00:00 +0000`,
        `Message-ID: <server-${index}@example.test>`,
        '',
        `Body ${index}`,
        '',
    ),
    flags: index % 2 === 0 ? ['\\Seen'] : [],
    receivedAt: `2026-06-${String(index).padStart(2, '0')}T09:00:05Z`,
})
const KOREAN_MESSAGE = lines(
    'From: =?EUC-KR?B?yKux5rW/?= <hong@example.test>',
    'To: "Kim, A" <kim@example.test>, me@mail.test',
    'Cc: =?UTF-8?B?67CVIOyVhOustOqwnA==?= <park@example.test>',
    'Subject: =?UTF-8?B?7KCc66qp?=',
    'Date: Sat, 20 Jun 2026 18:00:00 +0900 (KST)',
    'Message-ID: <korean@example.test>',
    'In-Reply-To: <server-1@example.test>',
    'References: <server-0@example.test>',
    ' <server-1@example.test>',
    'MIME-Version: 1.0',
    'Content-Type: multipart/mixed; boundary="mixed"',
    '',
    '--mixed',
    'Content-Type: multipart/related; boundary="related"',
    '',
    '--related',
    'Content-Type: multipart/alternative; boundary="alternative"',
    '',
    '--alternative',
    'Content-Type: text/plain; charset=euc-kr',
    'Content-Transfer-Encoding: base64',
    '',
    'vsiz58fPvLy/5A==',
    '--alternative',
    'Content-Type: text/html; charset=utf-8',
    'Content-Transfer-Encoding: base64',
    '',
    Buffer.from('<p>안녕하세요 <img src="cid:logo@x"></p>').toString('base64'),
    '--alternative--',
    '--related',
    'Content-Type: image/png; name="logo.png"',
    'Content-ID: <logo@x>',
    'Content-Disposition: inline; filename="logo.png"',
    'Content-Transfer-Encoding: base64',
    '',
    Buffer.from(PNG).toString('base64'),
    '--related--',
    '--mixed',
    'Content-Type: text/plain; charset=euc-kr; name="memo.txt"',
    "Content-Disposition: attachment; filename*=UTF-8''%EB%A9%94%EB%AA%A8.txt",
    'Content-Transfer-Encoding: base64',
    '',
    'vsiz58fPvLy/5A==',
    '--mixed--',
    '',
)
export const MAILBOX: MailboxSeed = [
    {
        folder: 'INBOX',
        messages: [
            ...Array.from({ length: 12 }, (_, index) => simpleMessage(index + 1)),
            { source: KOREAN_MESSAGE, flags: ['\\Flagged'], receivedAt: '2026-06-20T09:00:00Z' },
            { source: lines('Subject:', '', ''), flags: ['\\Draft'], receivedAt: '2026-06-21T09:00:00Z' },
        ],
    },
    { folder: 'Sent', messages: [{ ...simpleMessage(15), flags: ['\\Seen'] }] },
    { folder: '업무/2026', messages: [simpleMessage(16)] },
]

const send = (
    name: string,
    method: string,
    path: string,
    body?: unknown,
    actor: Actor | undefined = 'user',
    extra: Partial<CompareCase> = {},
): CompareCase => ({
    name,
    request: { method, path, ...(body === undefined ? {} : { json: body }), ...(actor ? { actor } : {}) },
    normalize: VOLATILE_MAIL,
    ...extra,
})
const get = (name: string, path: string, actor: Actor | undefined = 'user', extra: Partial<CompareCase> = {}) =>
    send(name, 'GET', path, undefined, actor, extra)
const later = (name: string, request: (saved: Saved) => RequestSpec, extra: Partial<CompareCase> = {}): CompareCase => ({
    name,
    request,
    normalize: VOLATILE_MAIL,
    ...extra,
})
const anonymous = (method: string, path: string, body?: unknown): CompareCase => ({
    name: `${method} ${path} 비로그인`,
    request: { method, path, ...(body === undefined ? {} : { json: body }) },
})
const upload = (name: string, file: File | undefined, inline?: string, actor: Actor = 'user', extra: Partial<CompareCase> = {}): CompareCase => ({
    name,
    request: {
        method: 'POST',
        path: UPLOADS,
        actor,
        createForm: () => {
            const form = new FormData()
            if (file) form.set('file', file)
            if (inline !== undefined) form.set('inline', inline)
            return form
        },
    },
    normalize: VOLATILE_MAIL,
    ...extra,
})

const readData = ({ body }: CapturedResponse) => JSON.parse(body).data
const saveId =
    (key: string) =>
    (response: CapturedResponse): Saved => ({ [key]: String(readData(response)?.id) })
const saveState = ({ headers }: CapturedResponse) => {
    const location = headers.find(([name]) => name === 'location')?.[1]
    return { [STATE_KEY]: location ? (new URL(location).searchParams.get('state') ?? '') : '' }
}
const connect = (redirect: string): CompareCase => ({
    ...get(`연결 시작 ${redirect}`, `${ACCOUNTS}/connect/google${redirect}`),
    save: saveState,
})
const finish = (name: string, query: string, actor: Actor = 'user'): CompareCase =>
    later(name, (saved) => ({ path: `${ACCOUNTS}/connect/google/callback?${query.replace('{state}', saved[STATE_KEY] ?? '')}`, actor }))
const saveMessages = (response: CapturedResponse): Saved => {
    const messages: { id: number; subject: string | null; folderId: number }[] = readData(response) ?? []
    return Object.fromEntries(messages.map(({ id, subject, folderId }) => [`${subject ?? 'none'}`, `${id}:${folderId}`]))
}
const idOf = (saved: Saved, subject: string) => Number(saved[subject]?.split(':')[0])
const folderOf = (saved: Saved, subject: string) => Number(saved[subject]?.split(':')[1])
const onMessages = (name: string, action: string, subjects: string[], rest: Record<string, unknown> = {}) =>
    later(
        name,
        (saved) => ({
            method: 'POST',
            path: `${MESSAGES}/${action}`,
            json: { messageIds: subjects.map((subject) => idOf(saved, subject)), ...rest },
            actor: 'user',
        }),
        OUTCOME,
    )
const kim = { name: '김철수', address: 'kim@example.test' }
const NEW_ACCOUNT = {
    provider: 'imap',
    email: 'new@example.test',
    credentials: { username: 'u', password: 'p' },
    imapHost: 'imap.example.test',
    imapPort: 993,
    smtpHost: 'smtp.example.test',
}

export const mailSuite: CompareSuite = {
    name: 'mail',
    upstream: MAIL_UPSTREAM,
    mailbox: MAILBOX,
    cases: [
        ...(
            [
                ['GET', ACCOUNTS],
                ['POST', ACCOUNTS, NEW_ACCOUNT],
                ['PUT', `${ACCOUNTS}/order`, { accountIds: [1] }],
                ['GET', `${ACCOUNTS}/1`],
                ['PATCH', `${ACCOUNTS}/1`, {}],
                ['DELETE', `${ACCOUNTS}/1`],
                ['POST', `${ACCOUNTS}/1/test`],
                ['GET', `${ACCOUNTS}/connect/google`],
                ['GET', `${ACCOUNTS}/connect/google/callback`],
                ['GET', `${MAIL}/folders?accountId=1`],
                ['GET', MESSAGES],
                ['GET', `${MESSAGES}/search`],
                ['GET', `${MESSAGES}/thread?accountId=1&threadId=t1`],
                ['GET', `${MESSAGES}/senders`],
                ['GET', `${MESSAGES}/1`],
                ['POST', `${MESSAGES}/mark-read`, { messageIds: [1] }],
                ['POST', `${MESSAGES}/mark-unread`, { messageIds: [1] }],
                ['POST', `${MESSAGES}/mark-all-read`, { accountId: 1 }],
                ['POST', `${MESSAGES}/star`, { messageIds: [1] }],
                ['POST', `${MESSAGES}/unstar`, { messageIds: [1] }],
                ['POST', `${MESSAGES}/move`, { messageIds: [1], targetFolderId: 2 }],
                ['POST', `${MESSAGES}/delete`, { messageIds: [1] }],
                ['POST', `${MESSAGES}/send`, { accountId: 1, to: [kim], subject: '' }],
                ['POST', `${MESSAGES}/1/reply`, {}],
                ['POST', `${MESSAGES}/1/forward`, { to: [kim] }],
                ['GET', `${MESSAGES}/1/attachments/1`],
                ['POST', DRAFTS, { accountId: 1 }],
                ['PUT', `${DRAFTS}/6`, {}],
                ['DELETE', `${DRAFTS}/6`],
                ['POST', SYNC, { accountId: 1 }],
                ['POST', `${SYNC}/historical`, { accountId: 1 }],
                ['GET', `${SYNC}/status?accountId=1`],
                ['POST', UPLOADS],
                ['DELETE', `${UPLOADS}/1`],
            ] as const
        ).map(([method, path, body]) => anonymous(method, path, body)),
        { ...anonymous('POST', SYNC, {}), name: '동기화 비로그인 잘못된 본문', intended: GUARD_FIRST },

        get('계정 목록', ACCOUNTS),
        get('계정 없음', ACCOUNTS, 'banned'),
        get('계정', `${ACCOUNTS}/1`, 'user', CONNECTION),
        get('남의 계정', `${ACCOUNTS}/7`),
        get('없는 계정', `${ACCOUNTS}/999`),
        get('숫자가 아닌 계정', `${ACCOUNTS}/abc`),
        send('계정 만들기', 'POST', ACCOUNTS, NEW_ACCOUNT, 'admin'),
        send('같은 계정 또 만들기', 'POST', ACCOUNTS, NEW_ACCOUNT, 'admin'),
        send(
            '네이버 계정 만들기',
            'POST',
            ACCOUNTS,
            { provider: 'naver', email: 'n@naver.test', displayName: '네이버', signature: '서명', credentials: { password: 'p' } },
            'admin',
        ),
        send('내부 주소로 만들기', 'POST', ACCOUNTS, { ...NEW_ACCOUNT, email: 'b@example.test', imapHost: '192.168.0.1' }, 'admin'),
        send(
            '메타데이터 주소로 만들기',
            'POST',
            ACCOUNTS,
            { ...NEW_ACCOUNT, email: 'b@example.test', smtpHost: 'metadata.google.internal' },
            'admin',
        ),
        send('잘못된 메일 주소로 만들기', 'POST', ACCOUNTS, { ...NEW_ACCOUNT, email: 'nowhere' }, 'admin'),
        send('모르는 제공자로 만들기', 'POST', ACCOUNTS, { ...NEW_ACCOUNT, provider: 'yahoo' }, 'admin'),
        send('빈 비밀번호로 만들기', 'POST', ACCOUNTS, { ...NEW_ACCOUNT, credentials: { password: '' } }, 'admin'),
        send('잘못된 포트로 만들기', 'POST', ACCOUNTS, { ...NEW_ACCOUNT, imapPort: 70000 }, 'admin'),
        send(
            '남의 구글 계정으로 만들기',
            'POST',
            ACCOUNTS,
            { provider: 'gmail', email: 'x@gmail.test', betterAuthAccountId: 'compare-mail-valid' },
            'admin',
        ),
        send(
            '구글 계정으로 만들기',
            'POST',
            ACCOUNTS,
            { provider: 'gmail', email: 'x@gmail.test', betterAuthAccountId: 'compare-account-google' },
            'admin',
        ),
        ...Array.from({ length: 7 }, (_, index) =>
            send(
                `한도까지 만들기 ${index}`,
                'POST',
                ACCOUNTS,
                { provider: 'daum', email: `d${index}@daum.test`, credentials: { password: 'p' } },
                'admin',
            ),
        ),
        send('계정 바꾸기', 'PATCH', `${ACCOUNTS}/2`, { displayName: '회사', signature: '새 서명', isActive: false }),
        send('계정 이름 지우기', 'PATCH', `${ACCOUNTS}/2`, { displayName: null, isActive: true }),
        send('바꿀 것 없이 바꾸기', 'PATCH', `${ACCOUNTS}/2`, {}, 'user', { intended: NOTHING_TO_CHANGE }),
        send('남의 계정 바꾸기', 'PATCH', `${ACCOUNTS}/7`, { displayName: 'x' }),
        send('너무 긴 이름으로 바꾸기', 'PATCH', `${ACCOUNTS}/2`, { displayName: '가'.repeat(101) }),
        send('순서 바꾸기', 'PUT', `${ACCOUNTS}/order`, { accountIds: [1, 2, 6, 5, 4, 3] }),
        send('일부만 순서 바꾸기', 'PUT', `${ACCOUNTS}/order`, { accountIds: [1, 2] }),
        send('남의 계정과 순서 바꾸기', 'PUT', `${ACCOUNTS}/order`, { accountIds: [1, 2, 6, 5, 4, 7] }),
        send('빈 순서', 'PUT', `${ACCOUNTS}/order`, { accountIds: [] }),
        get('바뀐 순서', ACCOUNTS),
        send('지메일 연결 확인', 'POST', `${ACCOUNTS}/1/test`, undefined, 'user', TESTED),
        send('만료된 토큰으로 연결 확인', 'POST', `${ACCOUNTS}/4/test`, undefined, 'user', TESTED),
        send('거절된 토큰으로 연결 확인', 'POST', `${ACCOUNTS}/5/test`, undefined, 'user', {
            ...TESTED,
            normalize: [...VOLATILE_MAIL, { pattern: /(?<=OAuth token refresh failed).*?$/g, label: 'reason' }],
        }),
        send('메일 서버 연결 확인', 'POST', `${ACCOUNTS}/2/test`, undefined, 'user', TESTED),
        send('틀린 비밀번호로 연결 확인', 'POST', `${ACCOUNTS}/6/test`, undefined, 'user', { intended: SAVED_LOGIN }),
        send('비밀번호 없이 연결 확인', 'POST', `${ACCOUNTS}/3/test`, undefined, 'user', TESTED),
        send('구글 연결 없이 연결 확인', 'POST', `${ACCOUNTS}/9/test`, undefined, 'other', TESTED),
        send('남의 계정 연결 확인', 'POST', `${ACCOUNTS}/7/test`, undefined, 'user', TESTED),
        connect(''),
        finish('거절하고 돌아오기', 'error=access_denied&state={state}'),
        finish('코드 없이 돌아오기', 'state={state}'),
        finish('잘못된 코드로 돌아오기', 'code=bad&state={state}'),
        finish('잘못된 상태로 돌아오기', 'code=new&state=forged'),
        finish('다른 사람이 돌아오기', 'code=new&state={state}', 'other'),
        connect('?redirect=https://mail.gumyo.net/settings'),
        finish('새 계정 연결', 'code=new&state={state}'),
        connect('?redirect=https://evil.test/'),
        finish('있던 계정 다시 연결', 'code=known&state={state}'),
        send('연결 되돌리기', 'PATCH', `${ACCOUNTS}/1`, { displayName: '나' }),
        get('폴더 목록', `${MAIL}/folders?accountId=1`),
        get('빈 폴더 목록', `${MAIL}/folders?accountId=3`),
        get('남의 폴더 목록', `${MAIL}/folders?accountId=7`),
        get('계정 없이 폴더 목록', `${MAIL}/folders`),

        get('메일 목록', MESSAGES),
        get('메일 목록 2쪽', `${MESSAGES}?page=2&limit=2`),
        get('계정별 메일 목록', `${MESSAGES}?accountId=1&folderId=1`),
        get('안 읽은 메일 목록', `${MESSAGES}?isRead=false&isStarred=false`),
        get('별표 메일 목록', `${MESSAGES}?isStarred=true`),
        get('남의 메일 목록', `${MESSAGES}?accountId=7`),
        get('계정이 없는 사람의 메일 목록', MESSAGES, 'banned'),
        get('잘못된 쪽수', `${MESSAGES}?limit=101`),
        get('잘못된 읽음 여부', `${MESSAGES}?isRead=1`),
        get('검색', `${MESSAGES}/search?q=${encodeURIComponent('회의')}`),
        get('휴지통까지 검색', `${MESSAGES}/search?q=${encodeURIComponent('회의')}&excludeJunk=false&accountId=1`),
        get('여러 낱말 검색', `${MESSAGES}/search?q=${encodeURIComponent('회의 참석')}`),
        get('보낸 사람 검색', `${MESSAGES}/search?fromAddress=KIM`),
        get('보낸 사람 이름 검색', `${MESSAGES}/search?fromAddress=${encodeURIComponent('100%')}`),
        get('특수문자 검색', `${MESSAGES}/search?fromAddress=_`),
        get('받는 사람 검색', `${MESSAGES}/search?toAddress=park`),
        get('첨부 검색', `${MESSAGES}/search?hasAttachment=true&isRead=false`),
        get('기간 검색', `${MESSAGES}/search?dateFrom=2026-08-02&dateTo=2026-08-03T01:00:00.000Z`),
        get('폴더 검색', `${MESSAGES}/search?folderId=3`),
        get('결과 없는 검색', `${MESSAGES}/search?q=zzzz`),
        get('빈 검색어', `${MESSAGES}/search?q=`),
        get('잘못된 날짜 검색', `${MESSAGES}/search?dateFrom=someday`),
        get('대화', `${MESSAGES}/thread?accountId=1&threadId=t1`),
        get('없는 대화', `${MESSAGES}/thread?accountId=1&threadId=none`),
        get('남의 대화', `${MESSAGES}/thread?accountId=7&threadId=admin`),
        get('빈 대화', `${MESSAGES}/thread?accountId=1&threadId=`),
        get('보낸 사람 목록', `${MESSAGES}/senders`),
        get('계정별 보낸 사람 목록', `${MESSAGES}/senders?accountId=1&limit=2`),
        get('남의 보낸 사람 목록', `${MESSAGES}/senders?accountId=7`),
        get('읽음 표시 없이 열기', `${MESSAGES}/1?markRead=false`),
        get('잘못된 읽음 표시', `${MESSAGES}/1?markRead=no`),
        get('열기', `${MESSAGES}/1`),
        get('다시 열기', `${MESSAGES}/1`),
        get('비어 있는 메일 열기', `${MESSAGES}/5?markRead=false`),
        get('남의 메일 열기', `${MESSAGES}/7`),
        get('없는 메일 열기', `${MESSAGES}/999`),

        send('안 읽음 표시', 'POST', `${MESSAGES}/mark-unread`, { messageIds: [1, 2] }, 'user', OUTCOME),
        send('읽음 표시', 'POST', `${MESSAGES}/mark-read`, { messageIds: [1, 2, 7] }, 'user', OUTCOME),
        send('별표', 'POST', `${MESSAGES}/star`, { messageIds: [1] }, 'user', OUTCOME),
        send('별표 해제', 'POST', `${MESSAGES}/unstar`, { messageIds: [1, 2] }, 'user', OUTCOME),
        send('남의 메일 읽음 표시', 'POST', `${MESSAGES}/mark-read`, { messageIds: [7] }),
        send('빈 읽음 표시', 'POST', `${MESSAGES}/mark-read`, { messageIds: [] }),
        send('폴더 모두 읽음', 'POST', `${MESSAGES}/mark-all-read`, { folderId: 3 }),
        send('이미 읽은 폴더 모두 읽음', 'POST', `${MESSAGES}/mark-all-read`, { folderId: 3 }),
        send('남의 폴더 모두 읽음', 'POST', `${MESSAGES}/mark-all-read`, { folderId: 6 }),
        send('없는 폴더 모두 읽음', 'POST', `${MESSAGES}/mark-all-read`, { folderId: 999 }),
        send('대상 없이 모두 읽음', 'POST', `${MESSAGES}/mark-all-read`, {}),
        send('남의 계정 모두 읽음', 'POST', `${MESSAGES}/mark-all-read`, { accountId: 7 }),
        send('계정 모두 읽음', 'POST', `${MESSAGES}/mark-all-read`, { accountId: 1 }),
        send('옮기기', 'POST', `${MESSAGES}/move`, { messageIds: [2, 3], targetFolderId: 4 }, 'user', OUTCOME),
        send('되돌려 옮기기', 'POST', `${MESSAGES}/move`, { messageIds: [2], targetFolderId: 1 }, 'user', OUTCOME),
        send('남의 폴더로 옮기기', 'POST', `${MESSAGES}/move`, { messageIds: [2], targetFolderId: 6 }),
        send('없는 폴더로 옮기기', 'POST', `${MESSAGES}/move`, { messageIds: [2], targetFolderId: 999 }),

        get('첨부 받기', `${MESSAGES}/1/attachments/1`, 'user', { ignoredRequests: MESSAGE_LOOKUP }),
        get('보관된 첨부 받기', `${MESSAGES}/1/attachments/1`),
        get('남의 첨부 받기', `${MESSAGES}/7/attachments/5`),
        get('다른 메일의 첨부 받기', `${MESSAGES}/2/attachments/1`),
        get('없는 첨부 받기', `${MESSAGES}/1/attachments/999`),
        get('원본이 없는 첨부 받기', `${MESSAGES}/5/attachments/6`),
        get('이름만 있는 첨부 받기', `${MESSAGES}/5/attachments/3`, 'user', { ignoredRequests: MESSAGE_LOOKUP }),
        get('받을 수 없는 첨부 받기', `${MESSAGES}/5/attachments/4`, 'user', { ignoredRequests: MESSAGE_LOOKUP }),

        upload('파일 올리기', new File(['파일 내용'], '계획 (1).pdf', { type: 'application/pdf' }), undefined, 'user', { save: saveId('upload') }),
        upload('그림 올리기', new File([PNG], 'a.png', { type: 'image/png' }), 'true'),
        upload('그림이 아닌 그림 올리기', new File(['x'], 'a.png', { type: 'image/png' }), 'true'),
        upload('본문에 넣을 수 없는 파일', new File(['x'], 'a.pdf', { type: 'application/pdf' }), 'true'),
        upload('실행 파일 올리기', new File(['x'], 'a.scr', { type: 'application/pdf' }), undefined, 'user', { intended: BLOCKED_PROGRAM }),
        upload('웹 문서 올리기', new File(['x'], 'a.html', { type: 'text/html' })),
        upload('파일 없이 올리기', undefined),
        send('남의 파일 지우기', 'DELETE', `${UPLOADS}/2`),

        send('지메일 보내기', 'POST', `${MESSAGES}/send`, {
            accountId: GMAIL,
            to: [kim, { name: '', address: 'b@example.test' }],
            cc: [{ name: 'C "D"', address: 'c@example.test' }],
            bcc: [{ name: '', address: 'hidden@example.test' }],
            subject: '제목 "하나"',
            bodyHtml: '<p>안녕<br>하세요</p>',
        }),
        later('파일과 함께 보내기', ({ upload: id }) => ({
            method: 'POST',
            path: `${MESSAGES}/send`,
            json: { accountId: GMAIL, to: [kim], subject: 'file', bodyText: '본문만', attachmentIds: [Number(id)] },
            actor: 'user',
        })),
        send('없어진 파일과 보내기', 'POST', `${MESSAGES}/send`, { accountId: GMAIL, to: [kim], subject: '', attachmentIds: [1] }),
        send('남의 파일과 보내기', 'POST', `${MESSAGES}/send`, { accountId: GMAIL, to: [kim], subject: '', attachmentIds: [2] }),
        send('받는 사람 없이 보내기', 'POST', `${MESSAGES}/send`, { accountId: GMAIL, to: [], subject: '' }, 'other', { intended: COUNTED_FIRST }),
        send('남의 계정으로 보내기', 'POST', `${MESSAGES}/send`, { accountId: 7, to: [kim], subject: '제목' }),
        send('답장', 'POST', `${MESSAGES}/2/reply`, { bodyHtml: '<p>답</p>' }),
        send('여럿에게 답장', 'POST', `${MESSAGES}/1/reply`, { bodyText: '답', to: [kim], cc: [{ name: '', address: 'c@example.test' }] }),
        send('남의 메일에 답장', 'POST', `${MESSAGES}/7/reply`, { bodyHtml: '<p>답</p>' }),
        send('전달', 'POST', `${MESSAGES}/1/forward`, { to: [kim], bodyHtml: '<p>보세요</p>' }, 'user', { ignoredRequests: MESSAGE_LOOKUP }),
        send('글만 있는 메일 전달', 'POST', `${MESSAGES}/2/forward`, { to: [kim] }),
        later('서버로 보내기', ({ upload: id }) => ({
            method: 'POST',
            path: `${MESSAGES}/send`,
            json: {
                accountId: SERVER,
                to: [kim],
                bcc: [{ name: '', address: 'hidden@example.test' }],
                subject: '서버로',
                bodyHtml: '<p>본문</p>',
                attachmentIds: [Number(id)],
            },
            actor: 'user',
        })),
        send('서버가 거절하는 사람에게 보내기', 'POST', `${MESSAGES}/send`, {
            accountId: SERVER,
            to: [{ name: '', address: 'refused@example.test' }],
            subject: 'x',
            bodyText: 'x',
        }),
        send('틀린 비밀번호로 보내기', 'POST', `${MESSAGES}/send`, { accountId: 6, to: [kim], subject: 'x', bodyText: 'x' }),
        later('올린 파일 지우기', ({ upload: id }) => ({ method: 'DELETE', path: `${UPLOADS}/${id}`, actor: 'user' })),

        send('초안 만들기', 'POST', DRAFTS, { accountId: GMAIL, to: [kim], subject: '초안', bodyHtml: '<p>쓰는 <b>중</b></p>' }, 'user', {
            save: saveId('draft'),
        }),
        send('답장 초안 만들기', 'POST', DRAFTS, { accountId: GMAIL, replyToMessageId: 2, bodyText: '답' }),
        send('남의 메일에 답장 초안', 'POST', DRAFTS, { accountId: GMAIL, replyToMessageId: 7 }),
        send('폴더 없는 계정의 초안', 'POST', DRAFTS, { accountId: 3 }),
        send('남의 계정 초안', 'POST', DRAFTS, { accountId: 7 }),
        later('초안 바꾸기', ({ draft }) => ({
            method: 'PUT',
            path: `${DRAFTS}/${draft}`,
            json: { subject: '바꾼 초안', bodyText: '글', cc: [kim], references: '<a@b>' },
            actor: 'user',
        })),
        later('초안 계정 바꾸기', ({ draft }) => ({ method: 'PUT', path: `${DRAFTS}/${draft}`, json: { accountId: 3 }, actor: 'user' })),
        send('초안이 아닌 메일 바꾸기', 'PUT', `${DRAFTS}/1`, { subject: 'x' }),
        later('초안 지우기', ({ draft }) => ({ method: 'DELETE', path: `${DRAFTS}/${draft}`, actor: 'user' })),
        send('초안이 아닌 메일 지우기', 'DELETE', `${DRAFTS}/1`),

        get('동기화한 적 없는 상태', `${SYNC}/status?accountId=3`, 'user', STATUS),
        get('진행 중인 지난 메일 동기화 상태', `${SYNC}/status?accountId=7`, 'admin', STATUS),
        get('남의 동기화 상태', `${SYNC}/status?accountId=7`),
        send('서버의 지난 메일', 'POST', `${SYNC}/historical`, { accountId: SERVER, batchSize: 10 }, 'user', HISTORY),
        send('서버의 지난 메일 마저', 'POST', `${SYNC}/historical`, { accountId: SERVER, batchSize: 10 }, 'user', HISTORY),
        send('서버 동기화', 'POST', SYNC, { accountId: SERVER }, 'user', { additions: [SYNCHRONIZED] }),
        get('서버 폴더', `${MAIL}/folders?accountId=2`),
        get('서버 메일', `${MESSAGES}?accountId=2&limit=50`, 'user', { save: saveMessages }),
        later('서버 메일 열기', (saved) => ({ path: `${MESSAGES}/${idOf(saved, '제목')}`, actor: 'user' }), {
            save: (response) => {
                const attachments: { id: number; filename: string }[] = readData(response)?.attachments ?? []
                return Object.fromEntries(attachments.map(({ id, filename }) => [`file:${filename}`, String(id)]))
            },
        }),
        ...['logo.png', '메모.txt'].map((filename) =>
            later(`서버 첨부 받기 ${filename}`, (saved) => ({
                path: `${MESSAGES}/${idOf(saved, '제목')}/attachments/${saved[`file:${filename}`]}`,
                actor: 'user',
            })),
        ),
        onMessages('서버 읽음 표시', 'mark-read', ['Message 1', 'Message 3', 'Message 15']),
        onMessages('서버 안 읽음 표시', 'mark-unread', ['Message 2']),
        onMessages('서버 별표', 'star', ['Message 2']),
        later(
            '서버 메일 옮기기',
            (saved) => ({
                method: 'POST',
                path: `${MESSAGES}/move`,
                json: { messageIds: [idOf(saved, 'Message 1'), idOf(saved, 'Message 2')], targetFolderId: folderOf(saved, 'Message 16') },
                actor: 'user',
            }),
            OUTCOME,
        ),
        onMessages('서버 메일 지우기', 'delete', ['Message 3', 'Message 16']),
        send('서버 다시 동기화', 'POST', SYNC, { accountId: SERVER }, 'user', { additions: [SYNCHRONIZED] }),
        get('다시 동기화한 서버 메일', `${MESSAGES}?accountId=2&limit=50`),
        later('서버 메일 전달', (saved) => ({
            method: 'POST',
            path: `${MESSAGES}/${idOf(saved, '제목')}/forward`,
            json: { to: [kim] },
            actor: 'user',
        })),

        send('지메일 동기화', 'POST', SYNC, { accountId: GMAIL }, 'user', { additions: [SYNCHRONIZED], normalize: [...VOLATILE_MAIL, NEW_IDS[0]!] }),
        get('동기화 뒤 폴더', `${MAIL}/folders?accountId=1`),
        get('동기화 뒤 메일', `${MESSAGES}?accountId=1`),
        send('달라진 것 없는 동기화', 'POST', SYNC, { accountId: GMAIL }, 'user', { additions: [SYNCHRONIZED] }),
        send('폴더 하나 동기화', 'POST', SYNC, { accountId: GMAIL, folderId: 2 }, 'user', { additions: [SYNCHRONIZED] }),
        send('처음 하는 동기화', 'POST', SYNC, { accountId: FRESH }, 'other', {
            additions: [SYNCHRONIZED],
            ignoredRequests: COUNTED_LABEL,
            normalize: [...VOLATILE_MAIL, ...NEW_IDS],
        }),
        send('거절된 토큰으로 동기화', 'POST', SYNC, { accountId: 5 }),
        send('비밀번호 없이 동기화', 'POST', SYNC, { accountId: 3 }),
        send('틀린 비밀번호로 동기화', 'POST', SYNC, { accountId: 6 }),
        send('남의 계정 동기화', 'POST', SYNC, { accountId: 7 }),
        send('지난 메일 동기화', 'POST', `${SYNC}/historical`, { accountId: GMAIL, folderId: 1, batchSize: 10, cursor: 'page-2' }, 'user', HISTORY),
        get('지난 메일 동기화 중 상태', `${SYNC}/status?accountId=1`, 'user', STATUS),
        send('지난 메일 마저 동기화', 'POST', `${SYNC}/historical`, { accountId: GMAIL, folderId: 1, batchSize: 10 }, 'user', HISTORY),
        send('지난 메일 동기화 실패', 'POST', `${SYNC}/historical`, { accountId: GMAIL, folderId: 2, batchSize: 10 }, 'user', HISTORY),
        send('없는 폴더의 지난 메일', 'POST', `${SYNC}/historical`, { accountId: GMAIL, folderId: 6, batchSize: 10 }, 'user', HISTORY),
        send('너무 작은 묶음', 'POST', `${SYNC}/historical`, { accountId: GMAIL, batchSize: 1 }, 'user', HISTORY),
        // The original gives up on sessions that rest for long as soon as somebody asks, so nobody asks before they went on.
        get('동기화 상태', `${SYNC}/status?accountId=1`, 'user', STATUS),

        send('지메일 지우기', 'POST', `${MESSAGES}/delete`, { messageIds: [1, 5] }, 'user', OUTCOME),
        send('남의 메일 지우기', 'POST', `${MESSAGES}/delete`, { messageIds: [7] }),
        send('계정 지우기', 'DELETE', `${ACCOUNTS}/3`, undefined, 'user', { extraStatements: DELETES_CONTENTS }),
        send('남의 계정 지우기', 'DELETE', `${ACCOUNTS}/7`),
        ...Array.from({ length: 18 }, (_, index) => send(`동기화 한도 ${index}`, 'POST', SYNC, { accountId: 999 }, 'other')),
        send('동기화 한도 초과', 'POST', SYNC, { accountId: 999 }, 'other'),
        send('동기화 한도 또 초과', 'POST', SYNC, { accountId: 999 }, 'other'),
    ],
}
