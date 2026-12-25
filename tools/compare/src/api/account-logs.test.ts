import { SQL } from 'bun'
import { describe, expect, test } from 'bun:test'
import { connect } from 'node:net'
import { CRON_SECRET } from '../config'
import type { Actor } from '../session'
import { CONSOLE_ORIGIN, type ApiRequest } from './request'
import { startHub, useHub, type Hub } from './server'

const [ADMIN, NORMAL] = ['compare-user-admin', 'compare-user-normal'] as const
const NOT_FOUND = { success: false, error: { code: 'LOG_EVENT_NOT_FOUND', message: '로그 이벤트를 찾을 수 없습니다' } }
const SECOND_MS = 1000
const DAY_MS = 24 * 60 * 60 * SECOND_MS
/** Requests are stored a second after they were made. */
const SETTLE_MS = 1500
const CONNECTIONS = 50

type Failure = { error: { code: string; fields?: { path: string; reason: string; limit?: number }[] } }
type Row = Record<string, unknown> & { id: number }
type List = { data: Row[]; pagination: { page: number; limit: number; total: number } }

/** Sends requests like the pages for managing the hub do. */
const createConsole = (getHub: () => Hub) => {
    const ask = async (path: string, options: ApiRequest = {}) => getHub().request(path, { actor: 'operator', origin: CONSOLE_ORIGIN, ...options })
    const list = async (path: string, actor: Actor = 'operator') => {
        const { status, json, text } = await ask(path, { actor })
        if (status !== 200) throw new Error(`${path}: ${status} ${text}`)
        return json as List
    }
    const listIds = async (path: string) => (await list(path)).data.map(({ id }) => id)
    const readFailure = async (path: string, options?: ApiRequest) => {
        const { status, json } = await ask(path, options)
        const { error } = json as Failure
        return [status, error.code, error.fields]
    }
    return { ask, list, listIds, readFailure }
}

describe('이벤트 로그', () => {
    const getHub = useHub()
    const { ask, list, listIds, readFailure } = createConsole(getHub)
    const add = async (id: number, createdAt: string, details: Record<string, unknown> | null = null) => {
        await getHub().sql`
            INSERT INTO log_events (id, service, error_code, severity, source, details, created_at)
            VALUES (${id}, 'b-hub-test', 'TEST', 40, 'test', ${details === null ? null : JSON.stringify(details)}, ${new Date(createdAt)})`
    }

    test('해결된 것과 해결되지 않은 것을 따로 본다', async () => {
        expect(await listIds('/api/logs?state=resolved')).toEqual([2])
        const unresolved = await listIds('/api/logs?state=unresolved')
        expect(unresolved).toEqual(await listIds('/api/logs?unresolved=true'))
        expect(unresolved).not.toContain(2)
        expect(unresolved.length + 1).toBe((await list('/api/logs')).pagination.total)
        expect(await listIds('/api/logs?state=resolved&unresolved=true')).toEqual([])
        expect(await readFailure('/api/logs?state=done')).toEqual([400, 'VALIDATION_ERROR', [{ path: 'state', reason: 'invalid_value' }]])
    })

    test('끝을 날짜로 고르면 그날의 마지막 기록까지 나온다', async () => {
        await add(101, '2031-05-05T23:59:59.999Z')
        await add(102, '2031-05-06T00:00:00.000Z')
        expect(await listIds('/api/logs?from=2031-05-05&to=2031-05-05')).toEqual([101])
        expect(await listIds('/api/logs?from=2031-05-05&to=2031-05-06')).toEqual([102, 101])
        expect(await listIds('/api/logs?from=2031-05-05&to=2031-05-05T23:59:59.998Z')).toEqual([])
        expect(await listIds('/api/logs?from=2031-05-06&source=test')).toEqual([102])
        expect(await listIds('/api/logs?from=2031-05-06&source=device&to=2031-05-07')).toEqual([])
    })

    test('경로와 사용자는 시작을 함께 보내야 찾는다', async () => {
        await add(111, '2032-01-01T00:00:00Z', { path: '/api/blog/posts/100%', userId: NORMAL })
        await add(112, '2032-01-02T00:00:00Z', { path: '/api/blog/posts/1001', userId: ADMIN })
        await add(113, '2032-01-03T00:00:00Z', { heap: 1 })
        const required = [400, 'VALIDATION_ERROR', [{ path: 'from', reason: 'required' }]]
        for (const query of ['path=posts', `userId=${NORMAL}`, 'path=posts&to=2033-01-01'])
            expect(await readFailure(`/api/logs?${query}`)).toEqual(required)
        const range = 'from=2032-01-01&to=2032-12-31'
        expect(await listIds(`/api/logs?${range}`)).toEqual([113, 112, 111])
        expect(await listIds(`/api/logs?${range}&path=/posts/100`)).toEqual([112, 111])
        expect(await listIds(`/api/logs?${range}&path=${encodeURIComponent('100%')}`)).toEqual([111])
        expect(await listIds(`/api/logs?${range}&userId=${ADMIN}`)).toEqual([112])
        expect(await listIds(`/api/logs?${range}&userId=${ADMIN}&path=100%25`)).toEqual([])
        expect((await ask('/api/logs?path=&userId=')).status).toBe(200)
    })

    test('한 건은 목록의 항목과 같다', async () => {
        const { data } = await list('/api/logs?correlationId=corr-seed')
        const event = await ask('/api/logs/1')
        expect([event.status, event.json]).toEqual([200, { success: true, data: data[0] }])
        expect(data[0]).toMatchObject({ id: 1, details: { b: 1, aa: [1, 2.5] }, occurredAt: '2026-01-01T00:00:00.500Z', resolvedAt: null })
        const missing = await ask('/api/logs/999999')
        expect([missing.status, missing.json]).toEqual([404, NOT_FOUND])
        expect(await readFailure('/api/logs/abc')).toEqual([400, 'VALIDATION_ERROR', [{ path: 'id', reason: 'invalid_format' }]])
    })

    test('상관 ID 로 이어진 기록과 그 사용자의 실패를 찾는다', async () => {
        const headers = { 'x-correlation-id': 'followed' }
        for (const id of ['follow-1', 'follow-2']) await getHub().request(`/api/calendar/events/detail/${id}`, { actor: 'user', headers })
        const events = await getHub().waitFor(async () => {
            const { data } = await list('/api/logs?correlationId=followed')
            return data.length === 2 ? data : undefined
        })
        const detail = (await ask(`/api/logs/${events[0]?.id}`)).json as { data: { correlationId: string } }
        expect(detail.data.correlationId).toBe('followed')
        const today = new Date().toISOString().slice(0, 10)
        expect(await listIds(`/api/logs?from=${today}&userId=${NORMAL}&path=/detail/follow-1`)).toHaveLength(1)
        expect(await listIds(`/api/logs?from=${today}&userId=${ADMIN}&path=/detail/follow-1`)).toEqual([])
    })
})

describe('기간으로 고를 수 없는 날짜', () => {
    const getHub = useHub()
    const { ask, readFailure } = createConsole(getHub)
    const FAR_AWAY = ['-0001-12-31', '+10000-01-01', '+262142-12-31', '9999-12-31T23:59:59-00:01']

    test.each(['/api/logs?', '/api/logs/stats?groupBy=hour&', '/api/admin/requests?'])('DB 가 모르는 연도는 거절한다: %s', async (path) => {
        for (const name of ['from', 'to'])
            for (const date of FAR_AWAY) {
                const failure = await readFailure(`${path}${name}=${encodeURIComponent(date)}`)
                expect([name, date, failure]).toEqual([name, date, [400, 'VALIDATION_ERROR', [{ path: name, reason: 'invalid_format' }]]])
            }
        expect((await ask(`${path}from=0000-01-01&to=9999-12-31`)).status).toBe(200)
        expect((await ask(`${path}from=9999-12-31&to=0000-01-01`)).status).toBe(200)
    })

    test('해결할 때 보내는 시각도 같다. 밀리초로 적어도 거절한다', async () => {
        const resolve = { service: 'nowhere', errorCode: 'NONE' }
        const [first, last] = [Date.parse('0000-01-01T00:00:00.000Z'), Date.parse('9999-12-31T23:59:59.999Z')]
        for (const before of [...FAR_AWAY, first - 1, last + 1, Number.MAX_SAFE_INTEGER]) {
            const failure = await readFailure('/api/logs/resolve', { method: 'POST', json: { ...resolve, before } })
            expect([before, failure]).toEqual([before, [400, 'VALIDATION_ERROR', [{ path: 'before', reason: 'invalid_format' }]]])
        }
        for (const before of [first, last]) {
            const { status, json } = await ask('/api/logs/resolve', { method: 'POST', json: { ...resolve, before } })
            expect([before, status, json]).toEqual([before, 200, { success: true, data: { resolved: 0 } }])
        }
    })
})

describe('이벤트 로그 집계', () => {
    const getHub = useHub()
    const { ask, list, readFailure } = createConsole(getHub)
    type Count = { key: string; count: number; errorCount: number; firstAt: string; lastAt: string }
    const count = async (query: string) => ((await ask(`/api/logs/stats?${query}`)).json as { data: Count[] }).data
    const add = async (createdAt: string, severity: number, service = 'counted') => {
        await getHub().sql`
            INSERT INTO log_events (service, error_code, severity, created_at) VALUES (${service}, 'COUNTED', ${severity}, ${new Date(createdAt)})`
    }

    test('묶은 수를 더하면 같은 기간의 목록과 같다', async () => {
        for (const range of ['', '&from=2036-01-01', '&from=2036-01-04&to=2036-01-05', '&to=2026-12-31'])
            for (const group of ['hour', 'service', 'errorCode']) {
                const groups = await count(`groupBy=${group}${range}`)
                const sum = groups.reduce((total, { count }) => total + count, 0)
                const { pagination } = await list(`/api/logs?limit=1${range}`)
                const errors = await list(`/api/logs?limit=1&severityGte=40${range}`)
                expect([group, range, sum]).toEqual([group, range, pagination.total])
                expect(groups.reduce((total, { errorCount }) => total + errorCount, 0)).toBe(errors.pagination.total)
            }
    })

    test('시간의 경계는 한국의 날짜가 바뀌는 때와 맞고, 한 기록을 두 번 세지 않는다', async () => {
        await add('2031-01-01T14:59:59.999Z', 40)
        await add('2031-01-01T15:00:00.000Z', 30)
        await add('2031-01-01T15:59:59.999Z', 50)
        await add('2031-01-01T17:00:00.000Z', 20)
        expect(await count('groupBy=hour&from=2031-01-01&to=2031-01-01')).toEqual([
            { key: '2031-01-01T14:00:00.000Z', count: 1, errorCount: 1, firstAt: '2031-01-01T14:59:59.999Z', lastAt: '2031-01-01T14:59:59.999Z' },
            { key: '2031-01-01T15:00:00.000Z', count: 2, errorCount: 1, firstAt: '2031-01-01T15:00:00.000Z', lastAt: '2031-01-01T15:59:59.999Z' },
            { key: '2031-01-01T17:00:00.000Z', count: 1, errorCount: 0, firstAt: '2031-01-01T17:00:00.000Z', lastAt: '2031-01-01T17:00:00.000Z' },
        ])
        const korean = `from=${encodeURIComponent('2031-01-02T00:00:00+09:00')}&to=2031-01-01`
        expect((await count(`groupBy=hour&${korean}`)).map(({ key }) => key)).toEqual(['2031-01-01T15:00:00.000Z', '2031-01-01T17:00:00.000Z'])
    })

    test('많은 것부터 나온다', async () => {
        for (const service of ['b', 'a', 'c', 'c']) await add('2031-06-01T00:00:00Z', 40, service)
        const services = await count('groupBy=service&from=2031-06-01&to=2031-06-01')
        expect(services.map(({ key, count }) => [key, count])).toEqual([
            ['c', 2],
            ['a', 1],
            ['b', 1],
        ])
    })

    test('기록이 없는 기간은 빈 배열이고, 묶는 기준은 꼭 있어야 한다', async () => {
        expect(await count('groupBy=hour&from=2034-01-01&to=2034-12-31')).toEqual([])
        expect(await readFailure('/api/logs/stats')).toEqual([400, 'VALIDATION_ERROR', [{ path: 'groupBy', reason: 'required' }]])
        expect(await readFailure('/api/logs/stats?groupBy=device')).toEqual([400, 'VALIDATION_ERROR', [{ path: 'groupBy', reason: 'invalid_value' }]])
    })
})

describe('이벤트 로그의 해결', () => {
    const getHub = useHub()
    const { ask, listIds, readFailure } = createConsole(getHub)
    const resolve = async (json: unknown) => {
        const { status, json: body } = await ask('/api/logs/resolve', { method: 'POST', json })
        return [status, (body as { data?: unknown }).data]
    }
    const FIRST = 200

    test('이미 해결된 것과 없는 것은 세지 않는다', async () => {
        const [before]: { resolved_at: Date }[] = await getHub().sql`SELECT resolved_at FROM log_events WHERE id = 2`
        expect(await resolve({ ids: [1, 2, 3, 3, 999999] })).toEqual([200, { resolved: 2 }])
        expect(await resolve({ ids: [1, 2, 3] })).toEqual([200, { resolved: 0 }])
        const [after]: { resolved_at: Date }[] = await getHub().sql`SELECT resolved_at FROM log_events WHERE id = 2`
        expect(after).toEqual(before)
        expect(await listIds('/api/logs?state=resolved')).toEqual([1, 2, 3])
    })

    test('되돌린 기록은 미해결 목록에 나온다', async () => {
        await resolve({ ids: [3] })
        const reopened = await ask('/api/logs/3/resolve', { method: 'DELETE' })
        expect([reopened.status, reopened.json]).toEqual([200, { success: true, data: { resolved: false } }])
        expect(await listIds('/api/logs?state=unresolved&deviceId=esp32-3')).toEqual([3])
        expect((await ask('/api/logs/3/resolve', { method: 'DELETE' })).status).toBe(200)
        const missing = await ask('/api/logs/999999/resolve', { method: 'DELETE' })
        expect([missing.status, missing.json]).toEqual([404, NOT_FOUND])
        expect((await ask('/api/logs/3/resolve', { method: 'PATCH', json: {} })).json).toEqual({ success: true, data: { resolved: true } })
    })

    test('같은 종류를 한 번에 해결하고, 그 뒤에 생긴 것은 남긴다', async () => {
        const at = (seconds: number) => new Date(Date.UTC(2031, 0, 1, 0, 0, seconds))
        for (const [id, service, code, seconds] of [
            [FIRST, 'mail', 'SAME', 0],
            [FIRST + 1, 'mail', 'SAME', 10],
            [FIRST + 2, 'mail', 'SAME', 11],
            [FIRST + 3, 'mail', 'OTHER', 0],
            [FIRST + 4, 'drive', 'SAME', 0],
        ] as const)
            await getHub().sql`
                INSERT INTO log_events (id, service, error_code, severity, created_at) VALUES (${id}, ${service}, ${code}, 40, ${at(seconds)})`
        expect(await resolve({ service: 'mail', errorCode: 'SAME', before: at(10).toISOString() })).toEqual([200, { resolved: 2 }])
        expect(await listIds('/api/logs?state=unresolved&from=2031-01-01&to=2031-01-01')).toEqual([FIRST + 2, FIRST + 4, FIRST + 3])
    })

    test('같은 종류라도 이미 해결된 것은 세지 않고, 해결한 시각을 바꾸지 않는다', async () => {
        const kind = { service: 'solved', errorCode: 'SOLVED' }
        const resolvedAt = new Date('2031-02-02T00:00:00.123Z')
        await getHub().sql`
            INSERT INTO log_events (id, service, error_code, severity, resolved_at, created_at) VALUES
                (300, ${kind.service}, ${kind.errorCode}, 40, ${resolvedAt}, '2031-02-01'), (301, ${kind.service}, ${kind.errorCode}, 40, NULL, '2031-02-01')`
        const before = '2031-02-03'
        expect(await resolve({ ...kind, before })).toEqual([200, { resolved: 1 }])
        expect(await resolve({ ...kind, before })).toEqual([200, { resolved: 0 }])
        const [solved]: { resolved_at: Date }[] = await getHub().sql`SELECT resolved_at FROM log_events WHERE id = 300`
        expect(solved?.resolved_at).toEqual(resolvedAt)
    })

    test('목록을 본 뒤 같은 초에 실패한 요청은 해결되지 않는다', async () => {
        // Both have to happen in the same second.
        const remaining = SECOND_MS - (Date.now() % SECOND_MS)
        if (remaining < SECOND_MS / 2) await Bun.sleep(remaining)
        const seenAt = new Date().toISOString()
        await Bun.sleep(10)
        await getHub().request('/api/calendar/events/detail/unseen', { actor: 'user', headers: { 'x-correlation-id': 'unseen' } })
        const event = await getHub().waitFor(async () => ((await ask('/api/logs?correlationId=unseen')).json as List).data[0])
        const kind = { service: event.service, errorCode: event.errorCode }
        expect(event).toMatchObject({ errorCode: 'CALENDAR_EVENT_NOT_FOUND', resolvedAt: null })
        expect(Date.parse(String(event.createdAt))).toBeGreaterThan(Date.parse(seenAt))
        expect(await resolve({ ...kind, before: seenAt })).toEqual([200, { resolved: 0 }])
        expect(await resolve({ ...kind, before: event.createdAt })).toEqual([200, { resolved: 1 }])
    })

    test('모자라거나 섞인 요청은 거절하고 아무것도 바꾸지 않는다', async () => {
        const send = async (json: unknown) => readFailure('/api/logs/resolve', { method: 'POST', json })
        const readResolved = async () => listIds('/api/logs?state=resolved')
        const before = await readResolved()
        const kind = { service: 'b-hub-api', errorCode: 'ERROR' }
        const required = (path: string) => ({ path, reason: 'required' })
        for (const [json, fields] of [
            [{}, [required('service'), required('errorCode'), required('before')]],
            [kind, [required('before')]],
            [{ before: '2036-01-01' }, [required('service'), required('errorCode')]],
            [{ ids: [] }, [{ path: 'ids', reason: 'too_short', limit: 1 }]],
            [{ ids: Array.from({ length: 201 }, (_, id) => id) }, [{ path: 'ids', reason: 'too_long', limit: 200 }]],
            [{ ids: ['1'] }, [{ path: 'ids[0]', reason: 'invalid_type' }]],
            [{ ...kind, before: '2036-01-01', ids: [7] }, [{ path: 'ids', reason: 'invalid_value' }]],
            [{ ...kind, before: 'now' }, [{ path: 'before', reason: 'invalid_format' }]],
        ] as const)
            expect([json, await send(json)]).toEqual([json, [400, 'VALIDATION_ERROR', [...fields]]])
        expect(await readResolved()).toEqual(before)
        expect((await resolve({ ids: Array.from({ length: 200 }, (_, id) => 500_000 + id) }))[0]).toBe(200)
    })
})

describe('metrics 관리', () => {
    const TOKEN = { authorization: 'Bearer metrics-admin' }
    const describeAnswer = ({ status, json }: { status: number; json: unknown }) => [status, (json as Partial<Failure>).error?.code]

    describe('수집 저장소의 주소가 있으면', () => {
        const getHub = useHub()
        const { ask } = createConsole(getHub)

        test('역할이 있으면 토큰 없이 발급하고 폐기한다. 원문은 발급할 때만 나온다', async () => {
            for (const actor of ['admin', 'operator'] as const) {
                const created = await ask('/api/metrics/tokens', { method: 'POST', actor, json: { alias: actor, scope: 'admin' } })
                const { id, token } = (created.json as { data: { id: number; token: string } }).data
                expect([created.status, token.length]).toEqual([200, 64])
                const listed = await ask('/api/metrics/tokens', { actor })
                expect((listed.json as { data: Row[] }).data.map((row) => row.id)).toContain(id)
                expect(listed.text).not.toContain(token)
                const issued = { headers: { authorization: `Bearer ${token}` } }
                expect((await getHub().request('/api/metrics/tokens', issued)).status).toBe(200)
                expect((await ask(`/api/metrics/tokens/${id}`, { method: 'DELETE', actor })).status).toBe(200)
                expect(describeAnswer(await getHub().request('/api/metrics/tokens', issued))).toEqual([401, 'METRICS_TOKEN_INVALID'])
            }
            expect(describeAnswer(await ask('/api/metrics/tokens/987654', { method: 'DELETE' }))).toEqual([404, 'METRICS_TOKEN_NOT_FOUND'])
        })

        test('역할이 없으면 아무것도 바꾸지 못한다', async () => {
            const readTokens = async () => (await getHub().readTables()).get('metrics_token')
            const before = await readTokens()
            for (const [method, path, json] of [
                ['GET', '/api/metrics/tokens', undefined],
                ['POST', '/api/metrics/tokens', { alias: 'a' }],
                ['DELETE', '/api/metrics/tokens/2', undefined],
            ] as const) {
                for (const actor of ['user', 'editor'] as const)
                    expect(describeAnswer(await ask(path, { method, actor, json }))).toEqual([403, 'FORBIDDEN'])
                expect(describeAnswer(await ask(path, { method, actor: 'expired', json }))).toEqual([401, 'UNAUTHORIZED'])
            }
            expect(await readTokens()).toEqual(before)
        })

        test('토큰으로 부르는 요청은 전과 같다', async () => {
            const read = async (options: ApiRequest) => describeAnswer(await getHub().request('/api/metrics/tokens', options))
            expect(await read({ headers: TOKEN })).toEqual([200, undefined])
            expect(await read({ headers: { 'x-metrics-token': 'metrics-admin' }, origin: 'https://collector.example' })).toEqual([200, undefined])
            expect(await read({})).toEqual([401, 'METRICS_TOKEN_INVALID'])
            expect(await read({ headers: { authorization: 'Bearer metrics-client' } })).toEqual([403, 'METRICS_TOKEN_FORBIDDEN'])
            // Somebody who sends a token is judged by it, whoever they are signed in as.
            expect(await read({ actor: 'admin', headers: { authorization: 'Bearer nope' } })).toEqual([401, 'METRICS_TOKEN_INVALID'])
            expect(await read({ actor: 'admin', headers: { authorization: 'Bearer metrics-client' } })).toEqual([403, 'METRICS_TOKEN_FORBIDDEN'])
            const ingest = await getHub().request('/api/metrics/ingest', { method: 'POST', actor: 'admin', json: { deviceId: 'a', payload: {} } })
            expect(describeAnswer(ingest)).toEqual([401, 'METRICS_TOKEN_INVALID'])
        })
    })

    describe('수집 저장소가 없으면', () => {
        const getHub = useHub({ environment: { MONGODB_URI: '' } })
        const { ask } = createConsole(getHub)

        test('누가 불러도 503 이다', async () => {
            for (const actor of ['admin', 'user', 'expired'] as const)
                expect(describeAnswer(await ask('/api/metrics/tokens', { actor }))).toEqual([503, 'SERVICE_NOT_CONFIGURED'])
            expect(describeAnswer(await getHub().request('/api/metrics/tokens', { headers: TOKEN }))).toEqual([503, 'SERVICE_NOT_CONFIGURED'])
        })
    })
})

describe('요청 기록', () => {
    const getHub = useHub()
    const { list, readFailure } = createConsole(getHub)
    type StoredRequest = Record<string, unknown> & { path: string; method: string; user_agent: string | null }
    const findStored = async (path: string, count = 1) =>
        getHub().waitFor(async () => {
            const rows: StoredRequest[] = await getHub().sql`SELECT * FROM api_request_log WHERE path LIKE ${path} ORDER BY id`
            return rows.length >= count ? rows : undefined
        })
    /** Sends a request that `fetch` refuses to send. */
    const sendRaw = async (text: string) =>
        new Promise<string>((resolve, reject) => {
            const socket = connect(Number(new URL(getHub().baseUrl).port), '127.0.0.1', () => socket.write(text))
            socket.once('data', (data) => {
                resolve(data.toString())
                socket.destroy()
            })
            socket.once('error', reject)
        })

    test('요청마다 한 줄이 남고, 무엇을 누가 어떻게 불렀는지 안다', async () => {
        const headers = { 'x-forwarded-for': '203.0.113.9, 10.0.0.1', 'user-agent': 'recorded' }
        const before = Date.now()
        for (let index = 0; index < 9; index += 1)
            await getHub().request(`/api/calendar/events/detail/recorded-${index}?secret=1`, { actor: 'user', headers })
        await getHub().request('/api/calendar/groups?recorded=1', { actor: 'other', headers })
        const failed = await findStored('/api/calendar/events/detail/recorded-%', 9)
        expect(failed).toHaveLength(9)
        expect(failed[0]).toMatchObject({
            method: 'GET',
            path: '/api/calendar/events/detail/recorded-0',
            status_code: 404,
            user_id: NORMAL,
            ip: '203.0.113.9',
            user_agent: 'recorded',
            error_code: 'CALENDAR_EVENT_NOT_FOUND',
        })
        expect(Math.abs((failed[0]?.created_at as Date).getTime() - before)).toBeLessThan(SETTLE_MS)
        const [succeeded] = await findStored('/api/calendar/groups')
        expect(succeeded).toMatchObject({ status_code: 200, user_id: 'compare-user-other', error_code: null })
    })

    test('로그인하지 않은 요청과 거절한 요청, 로그인 경로도 남는다', async () => {
        await getHub().request('/api/nowhere/visitor')
        expect((await findStored('/api/nowhere/visitor'))[0]).toMatchObject({ status_code: 404, user_id: null, error_code: 'NOT_FOUND' })
        await getHub().request('/api/admin/users', { actor: 'admin', origin: 'https://evil.example' })
        expect((await findStored('/api/admin/users'))[0]).toMatchObject({ status_code: 403, error_code: 'FORBIDDEN' })
        await getHub().request('/api/auth/admin/list-users')
        expect((await findStored('/api/auth/admin/list-users'))[0]).toMatchObject({ status_code: 401, user_id: null, error_code: 'UNAUTHORIZED' })
    })

    test('토큰이 든 경로는 가린다. 기기가 늘 보내는 요청과 API 가 아닌 것은 남기지 않는다', async () => {
        await getHub().request('/api/calendar/very-secret-token.ics')
        for (const path of [
            '/api/health',
            '/api/spotify/playing/very-secret-token',
            '/api/spotify/playing/very-secret-token/data',
            '/caldav/very-secret-token/',
        ])
            await getHub().request(path)
        const event = { service: 'firmware', errorCode: 'BOOT' }
        const device = { headers: { 'x-device-key': 'device-key-named' } }
        expect((await getHub().request('/api/logs', { method: 'POST', ...device, json: event })).status).toBe(200)
        expect((await getHub().request('/api/logs/batch', { method: 'POST', ...device, json: { events: [event] } })).status).toBe(200)
        await getHub().request('/api/metrics/ingest', { method: 'POST', json: {} })
        await getHub().request('/api/calendar/groups', {
            method: 'OPTIONS',
            origin: CONSOLE_ORIGIN,
            headers: { 'access-control-request-method': 'GET' },
        })
        await getHub().request('/api/nowhere/last')
        await findStored('/api/nowhere/last')
        expect(await findStored('/api/calendar/[REDACTED]')).toHaveLength(1)
        const rows: { path: string }[] = await getHub().sql`
            SELECT path FROM api_request_log
            WHERE path LIKE '%secret%' OR path LIKE '%playing%' OR path LIKE '%ingest%' OR path LIKE '/api/logs%' OR path LIKE '/api/health%'
               OR path NOT LIKE '/api/%' OR method = 'OPTIONS'`
        expect(rows).toEqual([])
    })

    test('보낸 쪽이 정하는 값이 길어도 함께 저장되는 요청을 잃지 않는다', async () => {
        const answer = await sendRaw('AVERYVERYLONGMETHOD /api/nowhere/method HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n')
        expect(answer).toStartWith('HTTP/1.1 404')
        await getHub().request(`/api/nowhere/${'a'.repeat(1000)}`, {
            headers: { 'user-agent': 'b'.repeat(70_000), 'x-forwarded-for': 'c'.repeat(300) },
        })
        await getHub().request('/api/nowhere/neighbor')
        await findStored('/api/nowhere/neighbor')
        expect((await findStored('/api/nowhere/method'))[0]).toMatchObject({ method: 'AVERYVERYL' })
        const [long] = await findStored('/api/nowhere/aaa%')
        expect([long?.path.length, long?.user_agent?.length, String(long?.ip).length]).toEqual([500, 512, 45])
    })

    test('한꺼번에 와도 모두 한 번씩 남는다', async () => {
        const total = 450
        const paths = Array.from({ length: total }, (_, index) => `/api/nowhere/burst-${index}`)
        // More connections at once than this are refused before the hub sees them.
        for (let index = 0; index < total; index += CONNECTIONS)
            await Promise.all(paths.slice(index, index + CONNECTIONS).map(async (path) => getHub().request(path)))
        await findStored('/api/nowhere/burst-%', total)
        await Bun.sleep(SETTLE_MS)
        const rows = await findStored('/api/nowhere/burst-%', total)
        expect(rows).toHaveLength(total)
        expect(new Set(rows.map(({ path }) => path)).size).toBe(total)
    })

    test('사용자를 볼 수 있는 사람만 누가 어디서 보냈는지 본다', async () => {
        await getHub().request('/api/nowhere/viewed', { actor: 'user', headers: { 'user-agent': 'viewed-agent' } })
        await getHub().request('/api/calendar/events/detail/viewed', { actor: 'user', headers: { 'user-agent': 'viewed-agent' } })
        await findStored('/api/calendar/events/detail/viewed')
        const read = async (actor: Actor) => (await list('/api/admin/requests?path=/detail/viewed', actor)).data[0]
        const seen = await read('admin')
        expect(seen).toMatchObject({ userId: NORMAL, userEmail: 'user@example.test', userAgent: 'viewed-agent', statusCode: 404 })
        expect(Object.keys(seen ?? {}).toSorted()).toEqual(
            ['id', 'method', 'path', 'statusCode', 'userId', 'userEmail', 'ip', 'userAgent', 'durationMs', 'errorCode', 'createdAt'].toSorted(),
        )
        expect(await read('operator')).toEqual({ ...seen, userId: null, userEmail: null, ip: null, userAgent: null } as Row)
    })

    test('경로, 상태, 실패, 사용자, 기간으로 거르고 최근 것부터 나온다', async () => {
        for (const [id, path, status, userId, createdAt] of [
            [900001, '/api/filter/a_b', 200, ADMIN, '2031-05-05T23:59:59.999Z'],
            [900002, '/api/filter/axb', 404, NORMAL, '2031-05-06T00:00:00.000Z'],
            [900003, '/api/filter/axb', 500, 'removed-user', '2031-05-06T00:00:00.000Z'],
        ] as const)
            await getHub().sql`
                INSERT INTO api_request_log (id, method, path, status_code, user_id, created_at)
                VALUES (${id}, 'GET', ${path}, ${status}, ${userId}, ${new Date(createdAt)})`
        const find = async (query: string) => (await list(`/api/admin/requests?path=/api/filter&${query}`)).data.map(({ id }) => id)
        expect(await find('')).toEqual([900003, 900002, 900001])
        expect(await find('status=404')).toEqual([900002])
        expect(await find('failedOnly=true')).toEqual([900003, 900002])
        expect(await find('failedOnly=true&status=200')).toEqual([])
        const byUser = `/api/admin/requests?path=/api/filter&userId=${ADMIN}`
        expect((await list(byUser, 'admin')).data.map(({ id }) => id)).toEqual([900001])
        expect((await getHub().request(byUser, { actor: 'operator' })).status).toBe(403)
        expect(await find('from=2031-05-05&to=2031-05-05')).toEqual([900001])
        expect(await find('from=2031-05-06')).toEqual([900003, 900002])
        expect(await find('limit=1&page=3')).toEqual([900001])
        expect((await list('/api/admin/requests?path=a_b')).data.map(({ id }) => id)).toEqual([900001])
        expect((await list('/api/admin/requests?path=/api/filter/axb', 'admin')).data[0]).toMatchObject({ userId: 'removed-user', userEmail: null })
        expect((await list('/api/admin/requests')).pagination.limit).toBe(30)
        expect((await list('/api/admin/requests?limit=200')).pagination.limit).toBe(200)
        for (const [query, path, limit] of [
            ['limit=201', 'limit', 200],
            ['status=99', 'status', 100],
            ['status=600', 'status', 599],
        ] as const)
            expect(await readFailure(`/api/admin/requests?${query}`)).toEqual([400, 'VALIDATION_ERROR', [{ path, reason: 'out_of_range', limit }]])
    })

    test('hub 의 옛 화면에도 나온다', async () => {
        await getHub().request('/api/nowhere/on-the-page', { actor: 'user' })
        await findStored('/api/nowhere/on-the-page')
        for (const path of ['/admin', '/admin/api/logs?path=on-the-page', '/admin/api/logs?status=404']) {
            const page = await getHub().request(path, { actor: 'operator' })
            expect([path, page.status, page.text.includes('/api/nowhere/on-the-page')]).toEqual([path, 200, true])
        }
    })

    test('90일이 지난 기록만 정기 정리로 지운다', async () => {
        for (const [id, days] of [
            [910001, 89.9],
            [910002, 90.1],
            [910003, 400],
        ] as const)
            await getHub().sql`
                INSERT INTO api_request_log (id, method, path, status_code, created_at)
                VALUES (${id}, 'GET', '/api/purged', 200, ${new Date(Date.now() - days * DAY_MS)})`
        const purged = await getHub().request('/api/logs/purge', { headers: { authorization: `Bearer ${CRON_SECRET}` } })
        expect([purged.status, purged.json]).toMatchObject([200, { data: { requestLogDeleted: 2, weatherApiLogDeleted: 1 } }])
        const rows: { id: number }[] = await getHub().sql`SELECT id FROM api_request_log WHERE path = '/api/purged'`
        expect(rows).toEqual([{ id: 910001 }])
    })
})

test('서버를 끄면 아직 쓰지 않은 요청 기록을 쓰고 끝낸다', async () => {
    const hub = await startHub()
    const sql = new SQL({ ...hub.sql.options, max: 1 })
    const countStored = async () => (await sql`SELECT id FROM api_request_log WHERE path = '/api/nowhere/before-the-end'`).length
    const startedAt = Date.now()
    try {
        await hub.request('/api/nowhere/before-the-end')
        expect(await countStored()).toBe(0)
    } finally {
        await hub.stop()
    }
    expect(Date.now() - startedAt).toBeLessThan(3 * SETTLE_MS)
    expect(await countStored()).toBe(1)
    await sql.close()
}, 60_000)
