import { describe, expect, test } from 'bun:test'
import { CRON_SECRET } from '../config'
import { BLOG_ORIGIN, CONSOLE_ORIGIN, FOREIGN_ORIGIN } from './request'
import { useHub } from './server'

const PRIVATE = 'private, no-store'
const REVALIDATE = 'public, max-age=0, must-revalidate'
const NOT_FOUND = { success: false, error: { code: 'NOT_FOUND', message: '요청한 리소스를 찾을 수 없습니다' } }
/** Where the endpoints of each domain are going to be. */
const RESERVED = [
    '/api/admin',
    '/api/me',
    '/api/calendar/admin/nothing',
    '/api/drive/admin',
    '/api/drive/items',
    '/api/mail/admin',
    '/api/spotify/admin',
    '/api/ai/admin',
    '/api/blog/lifecycle',
    '/api/blog/admin/nothing',
]
const VISITOR = { 'x-forwarded-for': '203.0.113.50' }
const NEIGHBOR = { 'x-forwarded-for': '203.0.113.51' }

type Failure = { error: { code: string; message: string; fields?: { path: string; reason: string; limit?: number }[] } }
type LoggedDetails = { path: string; status: number; userId?: string }

const getHub = useHub()

describe('검증 오류의 위치', () => {
    const send = async (method: string, path: string, json?: unknown) => {
        const response = await getHub().request(path, { method, actor: 'admin', origin: CONSOLE_ORIGIN, json })
        expect(response.status).toBe(400)
        const { error } = response.json as Failure
        expect(error).toMatchObject({ code: 'VALIDATION_ERROR', message: '요청 데이터가 유효하지 않습니다' })
        return error.fields
    }

    test('누락, 종류, 길이, 범위', async () => {
        expect(await send('POST', '/api/blog/tags', {})).toEqual([{ path: 'tag', reason: 'required' }])
        expect(await send('POST', '/api/blog/tags', { tag: 1 })).toEqual([{ path: 'tag', reason: 'invalid_type' }])
        expect(await send('POST', '/api/blog/tags', { tag: '' })).toEqual([{ path: 'tag', reason: 'too_short', limit: 1 }])
        expect(await send('POST', '/api/blog/tags', { tag: '가'.repeat(256) })).toEqual([{ path: 'tag', reason: 'too_long', limit: 255 }])
        expect(await send('PATCH', '/api/weather/keys/1/limit', { dailyLimit: 0 })).toEqual([
            { path: 'dailyLimit', reason: 'out_of_range', limit: 1 },
        ])
    })

    test('경계에 있는 값은 받는다', async () => {
        const response = await getHub().request('/api/blog/tags', { method: 'POST', actor: 'admin', json: { tag: '가'.repeat(255) } })
        expect(response.status).toBe(200)
    })

    test('쿼리와 경로', async () => {
        expect(await send('GET', '/api/logs?limit=501')).toEqual([{ path: 'limit', reason: 'out_of_range', limit: 500 }])
        expect(await send('GET', '/api/logs?limit=many')).toEqual([{ path: 'limit', reason: 'invalid_format' }])
        expect(await send('GET', '/api/logs?offset=4294967296')).toEqual([{ path: 'offset', reason: 'out_of_range' }])
        expect(await send('GET', '/api/blog/admin/posts/abc')).toEqual([{ path: 'id', reason: 'invalid_format' }])
    })

    test('시작보다 빠른 끝', async () => {
        const event = { summary: '일정', dtstart: '2026-05-02T00:00:00Z', dtend: '2026-05-01T00:00:00Z' }
        expect(await send('POST', '/api/calendar/events', event)).toEqual([{ path: 'dtend', reason: 'before_start' }])
        const { dtstart, dtend } = event
        expect(await send('PUT', '/api/calendar/events/admin-5', { dtstart, dtend })).toEqual([{ path: 'dtend', reason: 'before_start' }])
        const dates = { startDate: '2026-05-02', endDate: '2026-05-01' }
        const expected = [{ path: 'endDate', reason: 'before_start' }]
        expect(await send('POST', '/api/calendar/events/create', { title: '일정', ...dates })).toEqual(expected)
        expect(await send('PATCH', '/api/calendar/events/admin-5', dates)).toEqual(expected)
    })

    test('일정의 반복 규칙과 바꾸는 값', async () => {
        const event = { summary: '일정', dtstart: '2026-05-01T00:00:00Z', dtend: '2026-05-02T00:00:00Z' }
        const rule = { freq: 'WEEKLY', interval: 0, byDay: ['MO', 'XX'] }
        const expected = [
            { path: 'rrule.byDay[1]', reason: 'invalid_value' },
            { path: 'rrule.interval', reason: 'out_of_range', limit: 1 },
        ]
        expect(await send('POST', '/api/calendar/events', { ...event, rrule: rule })).toEqual(expected)
        expect(await send('PUT', '/api/calendar/events/meeting-1', { rrule: rule })).toEqual(expected)
        expect(await send('PATCH', '/api/calendar/events/meeting-1', { rrule: rule })).toEqual(expected)
        expect(await send('PATCH', '/api/calendar/events/meeting-1', { priority: 10 })).toEqual([
            { path: 'priority', reason: 'out_of_range', limit: 9 },
        ])
        expect(await send('PATCH', '/api/calendar/events/meeting-1', { priority: -1 })).toEqual([
            { path: 'priority', reason: 'out_of_range', limit: 0 },
        ])
    })

    test('글을 공개할 때 빠진 칸과 시각', async () => {
        const content = { title: ' ', description: '', categoryId: null, tagIds: [], isNotice: false, isHide: false, isComment: true }
        expect(await send('POST', '/api/blog/posts', { title: '제목', isPublished: true })).toEqual([
            { path: 'description', reason: 'required' },
            { path: 'categoryId', reason: 'required' },
        ])
        expect(await send('PUT', '/api/blog/posts/4', { isPublished: true })).toContainEqual({ path: 'categoryId', reason: 'required' })
        expect(await send('POST', '/api/blog/posts/1/publish', { content, revision: '0', force: true })).toEqual([
            { path: 'content.title', reason: 'required' },
            { path: 'content.description', reason: 'required' },
            { path: 'content.categoryId', reason: 'required' },
        ])
        const post = { title: '제목', description: '본문', categoryId: 1, isPublished: true }
        for (const publishedAt of ['1999-12-31T23:59:59Z', '2100-01-01T00:00:00Z'])
            expect(await send('POST', '/api/blog/posts', { ...post, publishedAt })).toEqual([{ path: 'publishedAt', reason: 'out_of_range' }])
        const tomorrow = new Date(Date.now() + 24 * 60 * 60 * 1000).toISOString()
        expect(await send('PUT', '/api/blog/posts/1', { publishedAt: tomorrow })).toEqual([{ path: 'publishedAt', reason: 'invalid_value' }])
    })

    test('예약 글의 작업본에서 빠진 칸은 본문의 맨 위에 있다', async () => {
        const content = { title: ' ', description: '', categoryId: null, tagIds: [], isNotice: false, isHide: false, isComment: true }
        expect(await send('PUT', '/api/blog/posts/5/draft', { ...content, revision: '0', force: true })).toEqual([
            { path: 'title', reason: 'required' },
            { path: 'description', reason: 'required' },
            { path: 'categoryId', reason: 'required' },
        ])
    })

    test('본문과 판 번호를 함께 보내는 편집기', async () => {
        const content = { title: '제목', description: '본문', categoryId: 1, tagIds: [], isNotice: false, isHide: false, isComment: true }
        expect(await send('PUT', '/api/blog/posts/1/draft', { ...content, title: '가'.repeat(256), tagIds: [1, 0], revision: 1 })).toEqual([
            { path: 'tagIds[1]', reason: 'out_of_range', limit: 1 },
            { path: 'title', reason: 'too_long', limit: 255 },
            { path: 'revision', reason: 'invalid_type' },
        ])
        expect(await send('PUT', '/api/blog/posts/1/draft', {})).toEqual([
            { path: 'title', reason: 'required' },
            { path: 'revision', reason: 'required' },
        ])
        for (const action of ['publish', 'unpublish'])
            expect(
                await send('POST', `/api/blog/posts/1/${action}`, { content: { ...content, categoryId: 0 }, revision: '0', force: 'yes' }),
            ).toEqual([
                { path: 'content.categoryId', reason: 'out_of_range', limit: 1 },
                { path: 'force', reason: 'invalid_type' },
            ])
    })

    test('블로그 사이트 설정의 링크', async () => {
        const link = { id: null, label: '링크', href: 'https://example.test', icon: 'link', isHide: false }
        const profile = { name: '이름', handle: 'handle', roleLabel: '역할', tagline: '소개', logBio: '', startedOn: null, location: '' }
        const links = {
            version: 'a',
            about: [link, { ...link, href: 'mailto:me@example.test' }],
            tools: [link, { ...link, href: 'mailto:me@example.test' }, { ...link, label: ' ', icon: 'rocket' }],
        }
        const expected = [
            { path: 'tools[1].href', reason: 'invalid_value' },
            { path: 'tools[2].icon', reason: 'invalid_value' },
            { path: 'tools[2].label', reason: 'too_short', limit: 1 },
        ]
        expect(await send('PUT', '/api/blog/admin/site-links', links)).toEqual(expected)
        expect(await send('PUT', '/api/blog/admin/site-settings', { ...links, profile: { ...profile, roleLabel: '' } })).toEqual([
            { path: 'profile.roleLabel', reason: 'too_short', limit: 1 },
            ...expected,
        ])
        const repeated = { version: 'a', about: [{ ...link, id: 1 }], tools: [link, { ...link, id: 1 }] }
        expect(await send('PUT', '/api/blog/admin/site-links', repeated)).toEqual([{ path: 'tools[1].id', reason: 'invalid_value' }])
        expect(await send('PUT', '/api/blog/admin/site-settings', { ...repeated, profile })).toEqual([
            { path: 'tools[1].id', reason: 'invalid_value' },
        ])
    })

    test('종류에 따라 모양이 다른 본문', async () => {
        expect(await send('POST', '/api/resume', { title: '이력서', type: 'none', data: {} })).toEqual([{ path: 'type', reason: 'invalid_value' }])
        expect(await send('POST', '/api/resume', { title: '이력서', data: { profile: {} }, type: 'web' })).toEqual([
            { path: 'data.profile.firstName', reason: 'required' },
        ])
        expect(await send('POST', '/api/resume', { title: '이력서', type: 'cv' })).toEqual([{ path: 'data', reason: 'required' }])
        expect(await send('POST', '/api/resume', { title: '이력서', type: 'cv', data: null })).toEqual([{ path: 'data', reason: 'invalid_type' }])

        expect(await send('POST', '/api/ai/providers', { provider: 'openai', credentials: {} })).toEqual([
            { path: 'provider', reason: 'invalid_value' },
        ])
        expect(await send('POST', '/api/ai/providers', { provider: 'anthropic' })).toEqual([{ path: 'credentials', reason: 'required' }])
        expect(await send('POST', '/api/ai/providers', { provider: 'anthropic', credentials: {} })).toEqual([
            { path: 'credentials.apiKey', reason: 'required' },
        ])
        expect(await send('POST', '/api/ai/providers', { credentials: { accessToken: '' }, provider: 'codex' })).toEqual([
            { path: 'credentials.accessToken', reason: 'too_short', limit: 1 },
        ])
        expect(await getHub().takeUpstreamRequests()).toEqual([])
    })

    test('직접 만든 규칙도 이유와 한도를 준다', async () => {
        expect(await send('PATCH', '/api/mail/accounts/2', { displayName: '가'.repeat(101) })).toEqual([
            { path: 'displayName', reason: 'too_long', limit: 100 },
        ])
        expect(await send('POST', '/api/mail/messages/mark-all-read', {})).toEqual([{ path: 'accountId', reason: 'required' }])
        const key = { headers: { 'x-weather-key': 'weather-key-active' } }
        const found = await getHub().request(`/api/weather/locations/${'a'.repeat(100)}`, key)
        const tooLong = await getHub().request(`/api/weather/locations/${'a'.repeat(101)}`, key)
        expect([found.status, tooLong.status]).toEqual([200, 400])
        expect((tooLong.json as Failure).error.fields).toEqual([{ path: 'keyword', reason: 'too_long', limit: 100 }])
    })

    test('핸들러가 직접 확인하는 값', async () => {
        expect(await send('GET', '/api/spotify/now-playing')).toEqual([{ path: 'accountId', reason: 'required' }])
        expect(await send('GET', '/api/spotify/now-playing?accountId=first')).toEqual([{ path: 'accountId', reason: 'invalid_format' }])
        const mail = { accountId: 7, to: [{ address: 'a@example.test' }], subject: '제목\r\nBcc: b@example.test', bodyText: '본문' }
        expect(await send('POST', '/api/mail/messages/send', mail)).toEqual([{ path: 'subject', reason: 'invalid_format' }])

        const status = await getHub().request('/api/drive/assets/4/status', {
            method: 'POST',
            headers: { 'x-upload-server-secret': CRON_SECRET },
            json: { uploadToken: 'token-4', status: 'done' },
        })
        expect([status.status, (status.json as Failure).error.fields]).toEqual([400, [{ path: 'status', reason: 'invalid_value' }]])
        const series = await getHub().request('/api/metrics/series?deviceId=a&field=cpu..load', {
            headers: { authorization: 'Bearer metrics-admin' },
        })
        expect([series.status, (series.json as Failure).error.fields]).toEqual([400, [{ path: 'field', reason: 'invalid_format' }]])
    })

    test.each(['/api/ai/attachments', '/api/drive/assets', '/api/mail/uploads'])('파일이 빠진 업로드: %s', async (path) => {
        const response = await getHub().request(path, {
            method: 'POST',
            actor: 'user',
            headers: { 'content-type': 'multipart/form-data; boundary=compare' },
            body: '--compare\r\ncontent-disposition: form-data; name="other"\r\n\r\n값\r\n--compare--\r\n',
        })
        expect([response.status, (response.json as Failure).error.fields]).toEqual([400, [{ path: 'file', reason: 'required' }]])
    })

    test('권한이 없거나 다른 사이트에서 오면 어느 칸이 틀렸는지 알리지 않는다', async () => {
        for (const [options, status, code] of [
            [{}, 401, 'UNAUTHORIZED'],
            [{ actor: 'expired' }, 401, 'UNAUTHORIZED'],
            [{ actor: 'user' }, 403, 'FORBIDDEN'],
            [{ actor: 'admin', origin: FOREIGN_ORIGIN }, 403, 'FORBIDDEN'],
        ] as const) {
            const response = await getHub().request('/api/blog/posts', { method: 'POST', json: { title: 1 }, ...options })
            const { error } = response.json as Failure
            expect([response.status, error.code, error.fields]).toEqual([status, code, undefined])
        }
    })

    test('파일이 없는 양식과 읽을 수 없는 주소도 봉투에 담아 준다', async () => {
        const body = { success: false, error: { code: 'VALIDATION_ERROR', message: '요청 데이터가 유효하지 않습니다' } }
        for (const path of ['/api/ai/attachments', '/api/drive/assets', '/api/mail/uploads']) {
            const response = await getHub().request(path, { method: 'POST', actor: 'user', json: {} })
            expect([response.status, response.json]).toEqual([400, body])
        }
        for (const path of ['/api/ai/%FF/models', '/api/spotify/playing/%FF'])
            expect(await send('GET', path)).toEqual([{ path: 'id', reason: 'invalid_format' }])
        for (const path of ['/api/mail/accounts/connect/google', '/api/spotify/accounts/connect'])
            expect(await send('GET', `${path}?redirect=a&redirect=b`)).toEqual([{ path: 'redirect', reason: 'invalid_value' }])
    })

    test('배열 안의 값', async () => {
        const fields = await getHub().request('/api/logs/batch', {
            method: 'POST',
            headers: { 'x-device-key': 'device-key-named' },
            json: { events: [{ service: 'a', errorCode: 'b' }, { service: 'a' }] },
        })
        expect((fields.json as Failure).error.fields).toEqual([{ path: 'events[1].errorCode', reason: 'required' }])
    })

    test('JSON 이 아니면 위치가 없고, 보낸 값을 되돌려 주지 않는다', async () => {
        for (const body of ['{bad', '[1]', '']) {
            const response = await getHub().request('/api/blog/tags', {
                method: 'POST',
                actor: 'admin',
                body,
                headers: { 'content-type': 'application/json' },
            })
            expect([response.status, response.json]).toEqual([
                400,
                { success: false, error: { code: 'VALIDATION_ERROR', message: '요청 데이터가 유효하지 않습니다' } },
            ])
        }
        const secret = await getHub().request('/api/blog/tags', { method: 'POST', actor: 'admin', json: { tag: ['s3cret'] } })
        expect(secret.text).not.toContain('s3cret')
    })
})

describe('요청 한도', () => {
    const search = async (headers: Record<string, string>) => getHub().request('/api/blog/posts?keyword=a', { origin: BLOG_ORIGIN, headers })

    test('방문자마다 따로 세고, 넘긴 요청에만 기다릴 시간을 준다', async () => {
        const allowed = await Promise.all(Array.from({ length: 30 }, async () => search(VISITOR)))
        expect(allowed.every(({ status, headers }) => status === 200 && !headers.has('retry-after'))).toBe(true)
        const refused = await search(VISITOR)
        expect([refused.status, refused.json]).toEqual([
            429,
            { success: false, error: { code: 'RATE_LIMIT_EXCEEDED', message: '요청 한도를 초과했습니다' } },
        ])
        const seconds = Number(refused.headers.get('retry-after'))
        expect(seconds).toBeGreaterThanOrEqual(1)
        expect(seconds).toBeLessThanOrEqual(60)
        expect(refused.headers.get('x-ratelimit-remaining')).toBe('0')
        expect(refused.headers.get('access-control-allow-origin')).toBe(BLOG_ORIGIN)
        expect(refused.headers.get('access-control-expose-headers')).toContain('retry-after')
        expect((await search(NEIGHBOR)).status).toBe(200)
    })

    test('댓글을 쓰는 한도도 기다릴 시간을 준다', async () => {
        const write = async () =>
            getHub().request('/api/blog/comments', { method: 'POST', actor: 'user', origin: BLOG_ORIGIN, json: { postId: 1, comment: '댓글' } })
        const answers = []
        for (let index = 0; index < 6; index += 1) answers.push(await write())
        expect(answers.map(({ status }) => status)).toEqual([200, 200, 200, 200, 200, 429])
        expect(Number(answers.at(-1)?.headers.get('retry-after'))).toBeLessThanOrEqual(60)
    })

    test('하루 한도까지 넘기면 하루가 끝날 때까지의 시간을 준다', async () => {
        const write = async () => getHub().request('/api/blog/comments/1', { method: 'PATCH', actor: 'other', origin: BLOG_ORIGIN, json: {} })
        for (let index = 0; index < 49; index += 1) await write()
        const [atLimit, beyond] = [await write(), await write()]
        expect([atLimit.status, atLimit.headers.get('x-ratelimit-limit')]).toEqual([429, '5'])
        expect(Number(atLimit.headers.get('retry-after'))).toBeLessThanOrEqual(60)
        expect([beyond.status, beyond.headers.get('x-ratelimit-limit')]).toEqual([429, '50'])
        expect(Number(beyond.headers.get('retry-after'))).toBeGreaterThan(23 * 60 * 60)
        expect(Number(beyond.headers.get('retry-after'))).toBeLessThanOrEqual(24 * 60 * 60)
    })

    test('AI 와 메일의 한도도 기다릴 시간을 준다', async () => {
        for (const [path, limit] of [
            ['/api/ai/completions/stream', 30],
            ['/api/mail/sync', 20],
        ] as const) {
            const send = async () => getHub().request(path, { method: 'POST', actor: 'user', json: {} })
            const answers = await Promise.all(Array.from({ length: limit }, send))
            expect(answers.every(({ status, headers }) => status === 400 && !headers.has('retry-after'))).toBe(true)
            const refused = await send()
            expect([refused.status, (refused.json as Failure).error.code]).toEqual([429, 'RATE_LIMIT_EXCEEDED'])
            expect(Number(refused.headers.get('retry-after'))).toBeGreaterThanOrEqual(1)
        }
    })

    test('최근 24시간을 세는 키의 한도에는 붙이지 않는다', async () => {
        const event = { service: 'firmware', errorCode: 'BOOT' }
        for (const [path, options, code] of [
            ['/api/weather/current?nx=60&ny=127', { headers: { 'x-weather-key': 'weather-key-exhausted' } }, 'WEATHER_KEY_RATE_LIMIT'],
            ['/api/logs', { method: 'POST', json: event, headers: { 'x-device-key': 'device-key-exhausted' } }, 'LOG_DEVICE_KEY_RATE_LIMIT'],
        ] as const) {
            const response = await getHub().request(path, options)
            expect([response.status, (response.json as Failure).error.code]).toEqual([429, code])
            expect(response.headers.has('retry-after')).toBe(false)
        }
    })

    test('로그인 경로도 같은 머리글을 준다', async () => {
        const signIn = async () =>
            getHub().request('/api/auth/sign-in/social', { method: 'POST', headers: VISITOR, json: { provider: 'github', callbackURL: BLOG_ORIGIN } })
        const answers = [await signIn(), await signIn(), await signIn(), await signIn()]
        expect(answers.map(({ status }) => status)).toEqual([200, 200, 200, 429])
        const [first, last] = [answers[0], answers[3]]
        expect(first?.headers.has('retry-after')).toBe(false)
        expect(last?.headers.get('retry-after')).toBe(last?.headers.get('x-retry-after') ?? '')
    })

    test('브라우저의 코드가 머리글을 읽을 수 있고, 사전 요청을 기억한다', async () => {
        const { headers } = await search(NEIGHBOR)
        const exposed = headers
            .get('access-control-expose-headers')
            ?.split(',')
            .map((name) => name.trim())
        expect(exposed).toEqual(['retry-after', 'x-ratelimit-limit', 'x-ratelimit-remaining', 'x-ratelimit-reset'])
        const preflight = await getHub().request('/api/admin/users', {
            method: 'OPTIONS',
            origin: CONSOLE_ORIGIN,
            headers: { 'access-control-request-method': 'PATCH', 'access-control-request-headers': 'content-type' },
        })
        expect(preflight.status).toBe(200)
        expect(preflight.headers.get('access-control-max-age')).toBe('600')
        expect(preflight.headers.get('access-control-allow-origin')).toBe(CONSOLE_ORIGIN)
    })
})

describe('캐시', () => {
    const readCaching = async (path: string, actor?: 'admin' | 'user' | 'expired') =>
        (await getHub().request(path, actor ? { actor } : {})).headers.get('cache-control')

    test('로그인한 응답과 관리 경로는 저장하지 않는다', async () => {
        expect(await readCaching('/api/calendar/groups', 'user')).toBe(PRIVATE)
        expect(await readCaching('/api/blog/posts', 'admin')).toBe(PRIVATE)
        expect(await readCaching('/api/calendar/events/detail/none', 'user')).toBe(PRIVATE)
        expect(await readCaching('/api/admin/users')).toBe(PRIVATE)
        expect(await readCaching('/api/auth/admin/list-users')).toBe(PRIVATE)
    })

    test('방문자가 보는 공개 응답은 그대로다', async () => {
        expect(await readCaching('/api/blog/posts')).toBe(REVALIDATE)
        expect(await readCaching('/api/health')).toBe(REVALIDATE)
    })

    test('스스로 정한 값은 바꾸지 않는다', async () => {
        expect(await readCaching('/api/blog/posts/1/thumbnail', 'admin')).toBe('public, max-age=3600')
        expect(await readCaching('/api/auth/get-session', 'admin')).toBe('no-store')
    })
})

describe('새 경로의 자리', () => {
    test.each(RESERVED)('%s 는 아직 없다', async (path) => {
        for (const actor of ['admin', undefined] as const) {
            const response = await getHub().request(path, actor ? { actor, origin: CONSOLE_ORIGIN } : {})
            expect([response.status, response.json]).toEqual([404, NOT_FOUND])
        }
    })

    test('일정 구독 주소를 가리지 않는다', async () => {
        expect((await getHub().request('/api/calendar/ics-token-user.ics')).status).not.toBe(500)
        expect((await getHub().request('/api/calendar/admin')).status).toBe(404)
    })
})

describe('실패 기록', () => {
    const findLog = async (path: string) =>
        getHub().waitFor(async () => {
            const rows: { service: string; details: LoggedDetails | string }[] = await getHub()
                .sql`SELECT service, details FROM log_events WHERE JSON_UNQUOTE(JSON_EXTRACT(details, '$.path')) = ${path} LIMIT 1`
            const [row] = rows
            if (!row) return undefined
            const details = typeof row.details === 'string' ? (JSON.parse(row.details) as LoggedDetails) : row.details
            return { service: row.service, ...details }
        })

    test('누가 보낸 요청인지 남긴다', async () => {
        await getHub().request('/api/calendar/events/detail/unknown-user', { actor: 'user' })
        expect(await findLog('/api/calendar/events/detail/unknown-user')).toMatchObject({ status: 404, userId: 'compare-user-normal' })
        await getHub().request('/api/blog/admin/posts/987654', { actor: 'admin', origin: BLOG_ORIGIN })
        expect(await findLog('/api/blog/admin/posts/987654')).toMatchObject({ status: 404, userId: 'compare-user-admin' })
    })

    test('로그인하지 않았으면 남기지 않는다', async () => {
        await getHub().request('/api/calendar/events/detail/unknown-visitor')
        expect(await findLog('/api/calendar/events/detail/unknown-visitor')).not.toHaveProperty('userId')
    })

    test('보낸 쪽이 정하는 머리글이 길어도 남긴다', async () => {
        const findRecord = async (path: string) =>
            getHub().waitFor(async () => {
                const [row]: { correlation_id: string | null; ingest_ip: string | null }[] = await getHub().sql`
                    SELECT correlation_id, ingest_ip FROM log_events WHERE JSON_UNQUOTE(JSON_EXTRACT(details, '$.path')) = ${path}`
                return row
            })
        const chain = Array.from({ length: 5 }, () => '198.51.100.100').join(', ')
        for (const [id, headers, expected] of [
            [9000001, { 'x-correlation-id': 'a'.repeat(36) }, { correlation_id: 'a'.repeat(36) }],
            [9000002, { 'x-correlation-id': 'a'.repeat(37) }, { correlation_id: expect.stringMatching(/^[\da-f-]{36}$/) }],
            [9000003, { 'x-forwarded-for': chain }, { ingest_ip: chain.slice(0, 45) }],
        ] as const) {
            const path = `/api/blog/posts/${id}`
            expect((await getHub().request(path, { headers })).status).toBe(404)
            expect(await findRecord(path)).toMatchObject(expected)
        }
        const event = {
            method: 'POST',
            headers: { 'x-device-key': 'device-key-named', 'x-forwarded-for': chain },
            json: { service: 'a', errorCode: 'B' },
        }
        expect((await getHub().request('/api/logs', event)).status).toBe(200)
    })

    test('틀린 칸만 남기고 보낸 비밀 값은 남기지 않는다', async () => {
        const mail = { provider: 'naver', email: 'me@naver.test', credentials: { password: 77889900 } }
        for (const [path, json, reason] of [
            ['/api/ai/providers', { provider: 'anthropic', credentials: 'sk-ant-PLAIN' }, 'credentials: invalid_type'],
            ['/api/mail/accounts', mail, 'credentials.password: invalid_type'],
        ] as const) {
            expect((await getHub().request(path, { method: 'POST', actor: 'other', json })).status).toBe(400)
            const description = await getHub().waitFor(async () => {
                const [row]: { error_description: string }[] = await getHub().sql`
                    SELECT error_description FROM log_events
                    WHERE JSON_UNQUOTE(JSON_EXTRACT(details, '$.path')) = ${path}
                      AND JSON_UNQUOTE(JSON_EXTRACT(details, '$.userId')) = 'compare-user-other'`
                return row?.error_description
            })
            expect(description).toBe(`요청 데이터가 유효하지 않습니다 (${reason})`)
        }
    })

    test('관리 경로는 그대로, 구독 토큰은 가려서 남긴다', async () => {
        await getHub().request('/api/calendar/admin/nothing', { actor: 'user' })
        expect(await findLog('/api/calendar/admin/nothing')).toMatchObject({ service: 'b-hub-calendar', status: 404 })
        await getHub().request('/api/calendar/some-secret-token')
        expect(await findLog('/api/calendar/[REDACTED]')).toMatchObject({ service: 'b-hub-calendar' })
    })
})
