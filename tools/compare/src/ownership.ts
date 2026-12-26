import { resolve } from 'node:path'
import { OWNER_SECRETS, canNameBelongings } from './belongings'
import { CACHE_DIR } from './config'
import { AI_UPSTREAM } from './cases/ai'
import { resetDatabases, createDatabaseReader } from './database'
import { findChangedRows } from './diff'
import { HUB_ENDPOINTS, readEndpoints, type Endpoint } from './endpoints'
import { createCsrfToken } from './page-requests'
import { buildOrigin, startServer } from './servers'
import { createSessionCookie } from './session'
import { createUpstreamServer } from './upstream'

/** Everything here belongs to the administrator. A normal user asks for it. */
const OWNER = 'admin'
const STRANGER = 'user'
const FIRST_ERROR_STATUS = 400
const SHOWN_LENGTH = 200
const PAGE_PATTERN = /^\/manage\//
/** Changes to these do not concern anybody's belongings. */
const IGNORED_TABLES = new Set(['log_events', 'api_request_log', 'session', 'weather_api_log'])
const SETTLE_MS = 40

type Fields = Record<string, unknown>
type Belonging = { pattern: RegExp; path: string; body?: Partial<Record<string, Fields>>; ownerIsRefused?: string }

const EVENT_FORM = { summary: '제목', dtstart: '2026-09-01T10:00', dtend: '2026-09-01T11:00' }
const RECIPIENT = [{ address: 'a@example.test' }]
const BELONGINGS: Belonging[] = [
    { pattern: /^\/api\/ai\/providers\/:/, path: '/api/ai/providers/4', body: { PATCH: { displayName: '이름' } } },
    { pattern: /^\/api\/ai\/prompts\/:/, path: '/api/ai/prompts/6', body: { PATCH: { name: '이름' } } },
    { pattern: /^\/api\/ai\/attachments\/:/, path: '/api/ai/attachments/2' },
    { pattern: /^\/api\/ai\/sessions\/:sessionId$/, path: '/api/ai/sessions/compare-ai-admin', body: { PATCH: { title: '제목' } } },
    {
        pattern: /^\/api\/ai\/sessions\/:sessionId\/messages$/,
        path: '/api/ai/sessions/compare-ai-admin/messages',
        body: { POST: { content: '질문' } },
    },
    {
        pattern: /^\/api\/ai\/sessions\/:sessionId\/messages\/stream$/,
        path: '/api/ai/sessions/compare-ai-admin/messages/stream',
        body: { POST: { content: '질문' } },
    },
    { pattern: /^\/api\/weather\/keys\/:/, path: '/api/weather/keys/1' },
    { pattern: /^\/api\/blog\/comments\/:/, path: '/api/blog/comments/4', body: { PATCH: { comment: '댓글' } } },
    { pattern: /^\/api\/mail\/accounts\/:accountId$/, path: '/api/mail/accounts/7', body: { PATCH: { displayName: '이름' } } },
    { pattern: /^\/api\/mail\/accounts\/:accountId\/test$/, path: '/api/mail/accounts/7/test' },
    { pattern: /^\/api\/mail\/messages\/:messageId$/, path: '/api/mail/messages/7' },
    { pattern: /^\/api\/mail\/messages\/:messageId\/reply$/, path: '/api/mail/messages/7/reply', body: { POST: { bodyText: '답장' } } },
    { pattern: /^\/api\/mail\/messages\/:messageId\/forward$/, path: '/api/mail/messages/7/forward', body: { POST: { to: RECIPIENT } } },
    { pattern: /^\/api\/mail\/messages\/:messageId\/attachments\/:/, path: '/api/mail/messages/7/attachments/5' },
    {
        pattern: /^\/api\/mail\/drafts\/:/,
        path: '/api/mail/drafts/7',
        body: { PUT: { subject: '제목' } },
        ownerIsRefused: '받은 메일이라 임시 저장이 아니다',
    },
    { pattern: /^\/api\/mail\/uploads\/:/, path: '/api/mail/uploads/2' },
    { pattern: /^\/api\/spotify\/accounts\/:/, path: '/api/spotify/accounts/5', body: { PATCH: { displayName: '이름' } } },
    { pattern: /^\/api\/spotify\/keys\/:/, path: '/api/spotify/keys/3' },
    { pattern: /^\/api\/spotify\/widget-tokens\/:id$/, path: '/api/spotify/widget-tokens/2' },
    { pattern: /^\/api\/spotify\/widget-tokens\/:id\/active$/, path: '/api/spotify/widget-tokens/2/active', body: { PATCH: { isActive: false } } },
    { pattern: /^\/api\/resume\/:/, path: '/api/resume/1', body: { PATCH: { title: '제목' } } },
    { pattern: /^\/api\/calendar\/events\/detail\/:/, path: '/api/calendar/events/detail/admin-5' },
    { pattern: /^\/api\/calendar\/events\/:/, path: '/api/calendar/events/admin-5', body: { PUT: { summary: '제목' }, PATCH: { title: '제목' } } },
    { pattern: /^\/api\/calendar\/groups\/:/, path: '/api/calendar/groups/compare-group-admin', body: { PATCH: { name: '이름' } } },
    { pattern: /^\/api\/drive\/assets\/:assetId$/, path: '/api/drive/assets/6', body: { PATCH: { originalName: '이름' } } },
    { pattern: /^\/api\/drive\/assets\/:assetId\/download$/, path: '/api/drive/assets/6/download' },
    { pattern: /^\/api\/drive\/folders\/:/, path: '/api/drive/folders/compare-folder-admin', body: { PATCH: { name: '이름' } } },
    { pattern: /^\/manage\/ai\/providers\/:/, path: '/manage/ai/providers/5/delete' },
    { pattern: /^\/manage\/tokens\/:/, path: '/manage/tokens/1/delete' },
    { pattern: /^\/manage\/weather\/keys\/:/, path: '/manage/weather/keys/1/delete' },
    { pattern: /^\/manage\/mail\/accounts\/:id\/update$/, path: '/manage/mail/accounts/7/update', body: { POST: { displayName: '이름' } } },
    { pattern: /^\/manage\/mail\/accounts\/:id\/test$/, path: '/manage/mail/accounts/7/test' },
    { pattern: /^\/manage\/mail\/accounts\/:id\/delete$/, path: '/manage/mail/accounts/7/delete' },
    { pattern: /^\/manage\/mail\/messages\/:id$/, path: '/manage/mail/messages/7' },
    { pattern: /^\/manage\/mail\/messages\/:id\/reply$/, path: '/manage/mail/messages/7/reply', body: { POST: { bodyText: '답장' } } },
    { pattern: /^\/manage\/mail\/messages\/:id\/forward$/, path: '/manage/mail/messages/7/forward', body: { POST: { to: 'a@example.test' } } },
    { pattern: /^\/manage\/calendar\/events\/:uid$/, path: '/manage/calendar/events/admin-5' },
    { pattern: /^\/manage\/calendar\/events\/:uid\/update$/, path: '/manage/calendar/events/admin-5/update', body: { POST: EVENT_FORM } },
    { pattern: /^\/manage\/calendar\/events\/:uid\/delete$/, path: '/manage/calendar/events/admin-5/delete' },
    {
        pattern: /^\/manage\/calendar\/groups\/:id\/update$/,
        path: '/manage/calendar/groups/compare-group-admin/update',
        body: { POST: { name: '이름', color: 'red' } },
    },
    { pattern: /^\/manage\/calendar\/groups\/:id\/delete$/, path: '/manage/calendar/groups/compare-group-admin/delete' },
    {
        pattern: /^\/manage\/drive\/folders\/:id\/update$/,
        path: '/manage/drive/folders/compare-folder-admin/update',
        body: { POST: { name: '이름' } },
    },
    { pattern: /^\/manage\/drive\/folders\/:id\/delete$/, path: '/manage/drive/folders/compare-folder-admin/delete' },
    { pattern: /^\/manage\/drive\/assets\/:id$/, path: '/manage/drive/assets/6' },
    { pattern: /^\/manage\/drive\/assets\/:id\/update$/, path: '/manage/drive/assets/6/update', body: { POST: { originalName: '이름' } } },
    { pattern: /^\/manage\/drive\/assets\/:id\/delete$/, path: '/manage/drive/assets/6/delete' },
    { pattern: /^\/manage\/resume\/:id$/, path: '/manage/resume/1' },
    { pattern: /^\/manage\/resume\/:id\/update$/, path: '/manage/resume/1/update', body: { POST: { title: '제목' } } },
    { pattern: /^\/manage\/resume\/:id\/delete$/, path: '/manage/resume/1/delete' },
    { pattern: /^\/manage\/spotify\/accounts\/:id\/update$/, path: '/manage/spotify/accounts/5/update', body: { POST: { displayName: '이름' } } },
    { pattern: /^\/manage\/spotify\/accounts\/:id\/delete$/, path: '/manage/spotify/accounts/5/delete' },
    { pattern: /^\/manage\/spotify\/keys\/:/, path: '/manage/spotify/keys/3/delete' },
    {
        pattern: /^\/manage\/spotify\/widget-tokens\/:id\/toggle$/,
        path: '/manage/spotify/widget-tokens/2/toggle',
        body: { POST: { isActive: 'false' } },
    },
    { pattern: /^\/manage\/spotify\/widget-tokens\/:id\/delete$/, path: '/manage/spotify/widget-tokens/2/delete' },
]
/** Parameters that do not name something that somebody owns. */
const NOT_OWNED = [/^\/api\/ai\/:provider\//]

type Attempt = {
    name: string
    method: string
    path: string
    body?: Fields | unknown[]
    ownerIsRefused?: string
    /** Everybody gets an answer, as from a list of what belongs to them. */
    isForEverybody?: boolean
}

const MAIL = { subject: '제목', bodyText: '본문' }
/** Requests that name belongings of others in the query or the body instead of the path. */
const HIDDEN_REFERENCES: Attempt[] = [
    ['GET', '/api/mail/folders?accountId=7'],
    ['GET', '/api/mail/messages?accountId=7'],
    ['GET', '/api/mail/messages?folderId=6'],
    ['GET', '/api/mail/messages/search?q=%EA%B4%80%EB%A6%AC%EC%9E%90&accountId=7'],
    ['GET', '/api/mail/messages/thread?accountId=7&threadId=admin'],
    ['GET', '/api/mail/messages/senders?accountId=7'],
    ['GET', '/api/mail/sync/status?accountId=7'],
    ['POST', '/api/mail/sync', { accountId: 7 }],
    ['POST', '/api/mail/sync/historical', { accountId: 7 }],
    ['POST', '/api/mail/messages/mark-read', { messageIds: [7] }],
    ['POST', '/api/mail/messages/star', { messageIds: [7] }],
    ['POST', '/api/mail/messages/mark-all-read', { accountId: 7 }],
    ['POST', '/api/mail/messages/mark-all-read', { folderId: 6 }],
    ['POST', '/api/mail/messages/delete', { messageIds: [7] }],
    ['POST', '/api/mail/messages/send', { ...MAIL, accountId: 7, to: RECIPIENT }],
    ['POST', '/api/mail/drafts', { ...MAIL, accountId: 7 }],
    ['GET', '/api/spotify/now-playing?accountId=5'],
    ['GET', '/api/spotify/playlists?accountId=5'],
    ['POST', '/api/spotify/keys', { spotifyAccountId: 5 }],
    ['POST', '/api/spotify/widget-tokens', { spotifyAccountId: 5 }],
    ['GET', '/api/drive/folders?parentId=compare-folder-admin'],
    ['GET', '/api/drive/assets?folderId=compare-folder-admin'],
    ['POST', '/api/drive/folders', { name: '이름', parentId: 'compare-folder-admin' }],
    ['GET', '/manage/mail/messages?accountId=7'],
    ['GET', '/manage/mail/sync?accountId=7'],
    ['POST', '/manage/mail/messages/mark-read', { messageId: '7' }],
    ['POST', '/manage/mail/messages/delete', { messageId: '7' }],
    ['POST', '/manage/mail/messages/send', { accountId: '7', to: 'a@example.test', ...MAIL }],
    ['POST', '/manage/mail/messages/uploads/delete', { uploadId: '2' }],
    ['POST', '/manage/mail/sync', { accountId: '7' }],
    ['POST', '/manage/spotify/keys', { spotifyAccountId: '5' }],
    ['POST', '/manage/spotify/widget-tokens', { spotifyAccountId: '5' }],
    ['GET', '/manage/drive/folders?parentId=compare-folder-admin'],
    ['GET', '/manage/drive/assets?folderId=compare-folder-admin'],
    ['POST', '/manage/drive/folders', { name: '이름', parentId: 'compare-folder-admin' }],
].map(([method, path, body]) => ({
    name: `${method} ${path}`,
    method: String(method),
    path: String(path),
    ...(typeof body === 'object' ? { body } : {}),
}))

await resetDatabases()
await buildOrigin()
const upstream = createUpstreamServer('rust', AI_UPSTREAM)
const [origin, server] = await Promise.all([startServer('origin'), startServer('rust')])
const reader = createDatabaseReader('rust')

const send = async ({ method, path, body = {} }: Attempt, actor: typeof OWNER | typeof STRANGER) => {
    const isPage = PAGE_PATTERN.test(path)
    const fields = new URLSearchParams({
        _csrf: createCsrfToken(actor),
        ...Object.fromEntries(Object.entries(body).map(([key, value]) => [key, String(value)])),
    })
    const response = await fetch(`${server.baseUrl}${path}`, {
        method,
        redirect: 'manual',
        headers: {
            origin: 'https://gumyo.net',
            cookie: createSessionCookie(actor),
            'content-type': isPage ? 'application/x-www-form-urlencoded' : 'application/json',
        },
        ...(method === 'GET' ? {} : { body: isPage ? fields.toString() : JSON.stringify(body) }),
    })
    const text = await response.text()
    await Bun.sleep(SETTLE_MS)
    const isRefused = response.status >= FIRST_ERROR_STATUS || (response.headers.get('location') ?? '').includes('flash=err')
    const location = response.headers.get('location')
    return { status: response.status, isRefused, text, answer: `${response.status} ${location ? decodeURIComponent(location) : text}` }
}

const readBelongings = async () => new Map([...(await reader.readTables())].filter(([table]) => !IGNORED_TABLES.has(table)))
const toAttempt = ({ method, path }: Endpoint): Attempt | undefined => {
    const belonging = BELONGINGS.find(({ pattern }) => pattern.test(path))
    if (!belonging) return undefined
    const body = belonging.body?.[method]
    return { name: `${method} ${path}`, method, path: belonging.path, ...(body ? { body } : {}), ownerIsRefused: belonging.ownerIsRefused }
}

const isRestrictedToOwner = ({ path }: Endpoint, access?: string) =>
    access === '로그인' && path.includes('/:') && !NOT_OWNED.some((pattern) => pattern.test(path))

/** Sends the request and reports what it changed, apart from the answer itself. */
const observe = async (attempt: Attempt, actor: typeof OWNER | typeof STRANGER) => {
    const before = await readBelongings()
    upstream.takeRequests()
    const answer = await send(attempt, actor)
    const changed = [...findChangedRows(before, await readBelongings())].filter(([, changes]) => changes.length > 0).map(([table]) => table)
    return { ...answer, changed, outgoing: upstream.takeRequests() }
}

const examineStranger = async (attempt: Attempt) => {
    const { status, isRefused, text, answer, changed, outgoing } = await observe(attempt, STRANGER)
    const leaked = OWNER_SECRETS.filter((secret) => text.includes(secret))
    const namesOneThing = attempt.method === 'GET' && !attempt.path.includes('?') && !attempt.isForEverybody
    const problems = [
        changed.length > 0 && `남이 바꿨다 (${status}, ${changed.join(', ')})`,
        leaked.length > 0 && `남에게 보였다 (${status}, ${leaked.join(', ')})`,
        outgoing.length > 0 && `남의 자격으로 외부에 요청했다 (${status}, ${outgoing.join(', ')})`,
        namesOneThing && !isRefused && `거절하지 않았다 (${status})`,
    ].filter((problem) => problem !== false)
    return { answer, problems }
}

/** The same request has to do more for the owner, otherwise it proves nothing about the stranger. */
const examineOwner = async (attempt: Attempt, answerOfStranger: string) => {
    if (attempt.ownerIsRefused) return []
    await resetDatabases()
    const { answer, changed } = await observe(attempt, OWNER)
    if (answer !== answerOfStranger || changed.length > 0) return []
    return [`주인도 남과 같다 (${answer.slice(0, SHOWN_LENGTH)})`]
}

const attempts: Attempt[] = []
const problems: string[] = []
try {
    const { rows }: { rows: { name: string; access: string }[] } = JSON.parse(await Bun.file(resolve(CACHE_DIR, 'permissions.json')).text())
    const access = new Map(rows.map((row) => [row.name, row.access]))
    for (const endpoint of await readEndpoints(origin.baseUrl)) {
        const name = `${endpoint.method} ${endpoint.path}`
        if (!isRestrictedToOwner(endpoint, access.get(name))) continue
        const attempt = toAttempt(endpoint)
        if (attempt) attempts.push(attempt)
        else problems.push(`${name}: 남의 자원으로 시험하는 요청이 없다`)
    }
    attempts.push(...HIDDEN_REFERENCES)
    for (const endpoint of HUB_ENDPOINTS) {
        const { method, path, foreign, visitors } = endpoint
        // Applications have visitors of their own. `src/api/ownership.test.ts` knows them.
        if (visitors) continue
        const name = `${method} ${path}`
        if (foreign === undefined && canNameBelongings(endpoint)) problems.push(`${name}: 남의 자원으로 시험하는 요청이 없다`)
        if (foreign === undefined || foreign === 'none') continue
        const isForEverybody = foreign.status !== undefined && foreign.status < FIRST_ERROR_STATUS
        attempts.push({ name, method, path: foreign.path, ...(foreign.json ? { body: foreign.json } : {}), isForEverybody })
    }

    for (const attempt of attempts) {
        const stranger = await examineStranger(attempt)
        const owner = await examineOwner(attempt, stranger.answer)
        problems.push(...[...stranger.problems, ...owner].map((problem) => `${attempt.name}: ${problem}`))
    }
} finally {
    reader.close()
    await Promise.all([origin.stop(), server.stop(), upstream.stop()])
}

process.stdout.write(`남의 자원 요청 ${attempts.length}건, 문제 ${problems.length}건\n${problems.join('\n')}\n`)
process.exit(problems.length > 0 ? 1 : 0)
