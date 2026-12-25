import { describe, expect, test } from 'bun:test'
import { WEATHER_UPSTREAM } from '../cases/weather'
import type { Actor } from '../session'
import { startHub, useHub, type Hub } from './server'

const KEYS = '/api/weather/keys'
const ADMIN_KEYS = '/api/weather/admin/keys'
const LOGS = '/api/weather/admin/logs'
const CACHE = '/api/weather/admin/cache'
const DAY_MS = 24 * 60 * 60 * 1000
const MAX_KEYS = 20

type Answer = {
    data: Record<string, unknown>
    error: { code: string; fields?: unknown[] }
    pagination: { page: number; limit: number; total: number; totalPages: number }
}
type Created = { key: string; id: number; name: string | null; dailyLimit: number; expiresAt: string | null; createdAt: string }
type Logged = {
    id: number
    keyId: number | null
    keyName: string | null
    userId: string | null
    userEmail: string | null
    endpoint: string
    nx: number | null
    ny: number | null
    statusCode: number
    durationMs: number | null
    errorCode: string | null
    ip: string | null
}
type Cached = { kind: string; nx: number; ny: number; baseDate: string; baseTime: string; expiresAt: string; isNoData: boolean }

const createCalls = (getHub: () => Hub) => {
    const call = async (method: string, path: string, actor?: Actor, json?: unknown) => {
        const response = await getHub().request(path, { method, ...(actor ? { actor } : {}), json })
        return { status: response.status, headers: response.headers, text: response.text, ...(response.json as Answer) }
    }
    const create = async (actor: Actor, json: unknown = {}) => {
        const { status, data, error } = await call('POST', KEYS, actor, json)
        return { status, error, key: data as unknown as Created }
    }
    const list = async <T>(path: string, actor: Actor = 'admin') => {
        const { status, data, pagination } = await call('GET', path, actor)
        expect([path, status]).toEqual([path, 200])
        return { items: data as unknown as T[], pagination }
    }
    const ask = async (path: string, key = 'weather-key-active') => {
        const { status, json } = await getHub().request(`/api/weather${path}`, { headers: { 'x-weather-key': key } })
        return { status, code: (json as Answer).error?.code }
    }
    return { call, create, list, ask }
}

describe('키 발급', () => {
    const getHub = useHub({ upstream: WEATHER_UPSTREAM })
    const { call, create, list, ask } = createCalls(getHub)

    test('만료를 정하지 않으면 전처럼 끝나지 않는 키를 준다', async () => {
        for (const [json, name] of [
            [{}, null],
            [{ name: '새 키' }, '새 키'],
            [{ name: null, expiresInDays: null }, null],
        ] as const) {
            const { status, key } = await create('other', json)
            expect(status).toBe(200)
            expect(key).toEqual({
                key: expect.stringMatching(/^[0-9a-f]{64}$/),
                id: expect.any(Number),
                name,
                dailyLimit: 100,
                expiresAt: null,
                createdAt: expect.any(String),
            })
            expect((await ask('/locations/convert?gridX=60&gridY=127', key.key)).status).toBe(200)
        }
    })

    test('정한 날에 끝나고 목록의 값과 같다', async () => {
        for (const expiresInDays of [1, 365]) {
            const { key, ...rest } = (await create('other', { name: '한정', expiresInDays })).key
            expect(Date.parse(rest.expiresAt ?? '') - Date.parse(rest.createdAt)).toBe(expiresInDays * DAY_MS)
            const { items } = await list<Record<string, unknown>>(KEYS, 'other')
            expect(items.find(({ id }) => id === rest.id)).toEqual({ ...rest, todayUsage: 0, lastUsedAt: null })
            expect((await ask('/locations/convert?gridX=60&gridY=127', key)).status).toBe(200)
        }
    })

    test('만료일이 지난 키는 거절한다', async () => {
        const { key } = (await create('other', { expiresInDays: 1 })).key
        await getHub().sql`UPDATE weather_api_key SET expires_at = expires_at - INTERVAL 25 HOUR ORDER BY id DESC LIMIT 1`
        expect(await ask('/locations/convert?gridX=60&gridY=127', key)).toEqual({ status: 401, code: 'WEATHER_KEY_INVALID' })
    })

    test.each([
        [{ expiresInDays: 0 }, { path: 'expiresInDays', reason: 'out_of_range', limit: 1 }],
        [{ expiresInDays: -1 }, { path: 'expiresInDays', reason: 'out_of_range', limit: 1 }],
        [{ expiresInDays: 366 }, { path: 'expiresInDays', reason: 'out_of_range', limit: 365 }],
        [{ expiresInDays: 1.5 }, { path: 'expiresInDays', reason: 'invalid_type' }],
        [{ expiresInDays: '30' }, { path: 'expiresInDays', reason: 'invalid_type' }],
        [{ name: '가'.repeat(101) }, { path: 'name', reason: 'too_long', limit: 100 }],
    ])('잘못된 값은 거절한다: %j', async (json, field) => {
        const before = await getHub().readTables()
        const { status, error } = await create('other', json)
        expect([status, error.fields]).toEqual([400, [field]])
        expect(await getHub().readTables()).toEqual(before)
    })

    test('원문은 발급할 때만 주고 캐시에 남기지 않는다', async () => {
        const created = await call('POST', KEYS, 'other', {})
        expect(created.headers.get('cache-control')).toBe('private, no-store')
        for (const [path, actor] of [
            [KEYS, 'other'],
            [ADMIN_KEYS, 'admin'],
        ] as const) {
            const { text } = await call('GET', path, actor)
            for (const secret of [created.data.key, new Bun.CryptoHasher('sha256').update(String(created.data.key)).digest('hex'), 'token'])
                expect(text).not.toContain(String(secret))
        }
    })

    test('동시에 요청해도 한 사람이 정해진 개수까지만 만든다', async () => {
        const answers = await Promise.all(Array.from({ length: MAX_KEYS + 5 }, () => create('editor')))
        const refused = answers.filter(({ status }) => status !== 200)
        expect(refused.map(({ status, error }) => [status, error.code])).toEqual(Array(5).fill([400, 'CREDENTIAL_LIMIT_EXCEEDED']))
        const { items } = await list<{ id: number }>(KEYS, 'editor')
        expect(items).toHaveLength(MAX_KEYS)

        expect((await create('operator')).status).toBe(200)
        expect((await call('DELETE', `${KEYS}/${items[0]?.id}`, 'editor')).status).toBe(200)
        expect([(await create('editor')).status, (await create('editor')).status]).toEqual([200, 400])
    })
})

describe('키 폐기와 한도', () => {
    const getHub = useHub()
    const { call } = createCalls(getHub)
    const describeAnswer = ({ status, data, error }: Awaited<ReturnType<typeof call>>): unknown[] => [status, error?.code ?? data]

    test('본인 것만 한 번 폐기한다', async () => {
        const before = await getHub().readTables()
        for (const id of [1, 999]) expect(describeAnswer(await call('DELETE', `${KEYS}/${id}`, 'user'))).toEqual([404, 'NOT_FOUND'])
        expect(await getHub().readTables()).toEqual(before)
        expect(describeAnswer(await call('DELETE', `${KEYS}/3`, 'user'))).toEqual([200, { deleted: true }])
        expect(describeAnswer(await call('DELETE', `${KEYS}/3`, 'user'))).toEqual([404, 'NOT_FOUND'])
    })

    test('없는 키의 한도는 바꾸지 못하고, 같은 값으로는 다시 바꿀 수 있다', async () => {
        const setLimit = async (id: number, dailyLimit: number) =>
            describeAnswer(await call('PATCH', `${KEYS}/${id}/limit`, 'operator', { dailyLimit }))
        expect(await setLimit(999, 10)).toEqual([404, 'NOT_FOUND'])
        for (const limit of [100_000, 100_000, 1]) expect(await setLimit(1, limit)).toEqual([200, { updated: true }])
        for (const limit of [0, 100_001]) expect(await setLimit(1, limit)).toEqual([400, 'VALIDATION_ERROR'])
    })
})

describe('모든 사용자의 키', () => {
    const getHub = useHub()
    const { call, list, ask } = createCalls(getHub)
    const ids = async (query = '') => (await list<{ id: number }>(`${ADMIN_KEYS}${query}`)).items.map(({ id }) => id)

    test('본인용에 주인을 더한 모양이다', async () => {
        const sortById = (keys: Record<string, unknown>[]) => keys.toSorted((left, right) => Number(left.id) - Number(right.id))
        for (const [actor, userId, userEmail] of [
            ['user', 'compare-user-normal', 'user@example.test'],
            ['admin', 'compare-user-admin', 'admin@example.test'],
        ] as const) {
            const { items: mine } = await list<Record<string, unknown>>(KEYS, actor)
            const { items } = await list<Record<string, unknown>>(`${ADMIN_KEYS}?userId=${userId}`, 'operator')
            expect(sortById(items)).toEqual(sortById(mine).map((key) => ({ ...key, userId, userEmail })))
        }
        expect(sortById((await list<Record<string, unknown>>(ADMIN_KEYS)).items)).toMatchObject([
            { id: 1, name: '거실 날씨', dailyLimit: 1000, todayUsage: 0, expiresAt: null, lastUsedAt: '2026-01-07T00:00:00.000Z' },
            { id: 2, name: null, dailyLimit: 1, todayUsage: 1, expiresAt: '2036-01-01T00:00:00.000Z', lastUsedAt: null },
            { id: 3, name: '만료', dailyLimit: 100, todayUsage: 0, expiresAt: '2026-01-07T00:00:00.000Z', lastUsedAt: null },
        ])
    })

    test('찾고 정렬한다', async () => {
        await getHub().sql`UPDATE weather_api_key SET last_used_at = '2026-01-08' WHERE id = 3`
        for (const [query, expected] of [
            ['', [3, 2, 1]],
            ['?order=asc', [1, 2, 3]],
            ['?sort=usage', [2, 3, 1]],
            ['?sort=usage&order=asc', [1, 3, 2]],
            ['?sort=lastUsedAt', [3, 1, 2]],
            ['?sort=lastUsedAt&order=asc', [2, 1, 3]],
            ['?q=user@', [3, 2]],
            [`?q=${encodeURIComponent('거실')}`, [1]],
            ['?q=_', []],
            ['?userId=compare-user-normal&limit=1&page=2', [2]],
        ] as const)
            expect([query, await ids(query)]).toEqual([query, [...expected]])
        const { pagination } = await list(`${ADMIN_KEYS}?limit=2&page=2`)
        expect(pagination).toEqual({ page: 2, limit: 2, total: 3, totalPages: 2 })
        for (const query of ['sort=token', 'sort=id;DROP TABLE user', 'order=up', 'limit=101'])
            expect((await call('GET', `${ADMIN_KEYS}?${query}`, 'admin')).status).toBe(400)
    })

    test('폐기한 키로는 부를 수 없다', async () => {
        expect((await ask('/locations/convert?gridX=60&gridY=127')).status).toBe(200)
        expect(await call('DELETE', `${ADMIN_KEYS}/1`, 'operator')).toMatchObject({ status: 200, data: { id: 1 } })
        expect(await call('DELETE', `${ADMIN_KEYS}/1`, 'operator')).toMatchObject({ status: 404, error: { code: 'NOT_FOUND' } })
        expect(await ask('/locations/convert?gridX=60&gridY=127')).toEqual({ status: 401, code: 'WEATHER_KEY_INVALID' })
    })
})

describe('호출 기록', () => {
    const getHub = useHub({ upstream: WEATHER_UPSTREAM })
    const { call, list, ask } = createCalls(getHub)
    const find = async (query = '', actor: Actor = 'admin') => (await list<Logged>(`${LOGS}${query}`, actor)).items
    /** Asks for a forecast and waits for its record, which is written after the answer. */
    const record = async (path: string) => {
        const [last]: { id: number | null }[] = await getHub().sql`SELECT MAX(id) AS id FROM weather_api_log`
        const { status } = await ask(path)
        const logged = await getHub().waitFor(async () => (await find('?limit=200')).find(({ id }) => id > (last?.id ?? 0)))
        expect(logged.statusCode).toBe(status)
        return logged
    }

    test('좌표로 부르든 지명으로 부르든 격자가 남는다', async () => {
        expect(await record('/current?nx=61&ny=128')).toMatchObject({ endpoint: '/api/weather/current', nx: 61, ny: 128, statusCode: 200 })
        for (const path of ['/current', '/ultra-short', '/short-term'])
            expect(await record(`${path}?location=${encodeURIComponent('종로구')}`)).toMatchObject({ nx: 60, ny: 127, statusCode: 200 })
    })

    test('예보를 받지 못해도 격자가 남는다', async () => {
        expect(await record('/current?nx=98&ny=1')).toMatchObject({ nx: 98, ny: 1, statusCode: 404, errorCode: 'WEATHER_DATA_NOT_FOUND' })
        expect(await record('/short-term?nx=97&ny=2')).toMatchObject({ nx: 97, ny: 2, statusCode: 502, errorCode: 'WEATHER_KMA_API_ERROR' })
    })

    test('격자를 정하지 못했거나 쓰지 않는 요청에는 없다', async () => {
        for (const path of [
            '/current',
            '/current?nx=0&ny=1',
            '/current?location=nowhere',
            '/version?ftype=SHRT',
            '/locations/convert?gridX=60&gridY=127',
        ])
            expect(await record(path)).toMatchObject({ nx: null, ny: null })
    })

    test('소유자와 주소는 사용자를 볼 수 있는 사람에게만 보인다', async () => {
        const { id } = await record('/current?nx=61&ny=128')
        const read = async (actor: Actor) => (await find('?limit=200', actor)).find((logged) => logged.id === id)
        const seen = await read('admin')
        expect(seen).toMatchObject({
            keyId: 1,
            keyName: '거실 날씨',
            userId: 'compare-user-admin',
            userEmail: 'admin@example.test',
            durationMs: expect.any(Number),
        })
        expect(seen?.ip).toStartWith('198.18.')
        expect(await read('operator')).toEqual({ ...seen, userEmail: null, ip: null } as Logged)
        const { text } = await call('GET', `${LOGS}?limit=200`, 'operator')
        for (const secret of ['@example.test', '198.18.', 'userAgent']) expect(text).not.toContain(secret)
    })

    test('조건으로 거른다', async () => {
        await getHub().sql`DELETE FROM weather_api_log`
        await getHub().sql.unsafe(`
            INSERT INTO weather_api_log (id, key_id, user_id, endpoint, status_code, created_at) VALUES
                (1, 1, 'compare-user-admin', '/api/weather/current', 200, '2026-01-05 00:00:00'),
                (2, 1, 'compare-user-admin', '/api/weather/version', 399, '2026-01-05 23:59:59'),
                (3, 2, 'compare-user-normal', '/api/weather/current', 400, '2026-01-06 00:00:00'),
                (4, NULL, NULL, '/api/weather/current', 502, '2026-01-06 00:00:00')`)
        for (const [query, expected] of [
            ['', [4, 3, 2, 1]],
            ['?q=version', [2]],
            ['?q=%25', []],
            ['?status=400', [3]],
            ['?failedOnly=true', [4, 3]],
            ['?failedOnly=false', [4, 3, 2, 1]],
            ['?failedOnly=true&status=200', []],
            ['?keyId=1', [2, 1]],
            ['?userId=compare-user-normal', [3]],
            ['?to=2026-01-05', [2, 1]],
            ['?to=2026-01-05T00:00:00Z', [1]],
            ['?from=2026-01-06', [4, 3]],
            ['?from=2026-01-05T00:00:01Z&to=2026-01-05', [2]],
            ['?limit=3&page=2', [1]],
        ] as const)
            expect([query, (await find(query)).map(({ id }) => id)]).toEqual([query, [...expected]])
        expect((await find('?status=502'))[0]).toMatchObject({ keyId: null, keyName: null, userId: null, userEmail: null })
        expect((await list(LOGS)).pagination).toEqual({ page: 1, limit: 30, total: 4, totalPages: 1 })
        expect((await list(`${LOGS}?limit=200`)).pagination.limit).toBe(200)
        for (const query of ['limit=201', 'from=yesterday', 'to=2026-02-30', 'failedOnly=1', 'status=ok', 'keyId=a'])
            expect([query, (await call('GET', `${LOGS}?${query}`, 'admin')).status]).toEqual([query, 400])
    })

    test('기록이 많아도 보여 줄 것만 읽는다', async () => {
        const { sql } = getHub()
        const countRead = async () => {
            const [statements] = await sql`
                SELECT SUM(SUM_ROWS_EXAMINED) AS count
                FROM performance_schema.prepared_statements_instances
                JOIN performance_schema.threads ON THREAD_ID = OWNER_THREAD_ID AND PROCESSLIST_DB = DATABASE()
                WHERE SQL_TEXT LIKE '%weather_api_log.nx%'`
            return Number(statements.count)
        }
        await sql.unsafe('INSERT INTO weather_api_log (key_id, user_id, endpoint, status_code) SELECT 1, id, email, 200 FROM user')
        for (let times = 0; times < 10; times += 1)
            await sql.unsafe(
                'INSERT INTO weather_api_log (key_id, user_id, endpoint, status_code) SELECT key_id, user_id, endpoint, 200 FROM weather_api_log',
            )
        await sql.unsafe('ANALYZE TABLE weather_api_log')
        const { pagination } = await list(LOGS)
        expect(pagination.total).toBeGreaterThan(5000)
        const before = await countRead()
        expect(await find()).toHaveLength(pagination.limit)
        const read = (await countRead()) - before
        expect(read).toBeGreaterThan(0)
        expect(read).toBeLessThan(1000)
    })

    test('DB 에 없는 연도와 윤초는 거절한다', async () => {
        const attempt = async (name: string, time: string) => {
            const { status, error } = await call('GET', `${LOGS}?${name}=${encodeURIComponent(time)}`, 'admin')
            return [name, time, status, error?.fields]
        }
        for (const name of ['from', 'to']) {
            for (const time of ['0000-01-01', '9999-12-31', '9999-12-31T23:59:59Z'])
                expect(await attempt(name, time)).toEqual([name, time, 200, undefined])
            for (const time of [
                '9999-12-31T23:59:59-14:00',
                '0000-01-01T00:00:00+14:00',
                '-0001-12-31',
                '+10000-01-01',
                '+65535-01-01',
                '+65536-01-01',
                '+262142-12-31',
                '2026-12-31T23:59:60Z',
                '2026-06-30T23:59:60',
                '2026-06-30 23:59:60',
                '2026-06-30T23:59:60.999Z',
            ])
                expect(await attempt(name, time)).toEqual([name, time, 400, [{ path: name, reason: 'invalid_format' }]])
        }
    })
})

describe('예보 캐시', () => {
    const getHub = useHub({ upstream: WEATHER_UPSTREAM })
    const { call, ask } = createCalls(getHub)
    const read = async () => {
        const { status, data } = await call('GET', CACHE, 'operator')
        expect(status).toBe(200)
        return data as unknown as { capacity: number; entries: Cached[] }
    }
    const places = async () => (await read()).entries.map(({ kind, nx, ny }) => [kind, nx, ny])
    const clear = async (query = '') => (await call('DELETE', `${CACHE}${query}`, 'operator')).data
    /** How often forecasts were fetched since the last time. */
    const countFetches = () => getHub().takeUpstreamRequests().length
    const fill = async () => {
        for (const path of ['/short-term?nx=60&ny=127', '/current?nx=61&ny=127', '/current?nx=60&ny=127', '/current?nx=98&ny=1']) await ask(path)
    }

    test('서버를 켜면 비어 있다', async () => {
        expect(await read()).toEqual({ capacity: 2000, entries: [] })
        expect(await clear()).toEqual({ removed: 0 })
    })

    test('메모리에 있는 예보를 보여 준다', async () => {
        await fill()
        await ask('/version?ftype=SHRT')
        await ask('/current?nx=97&ny=1')
        const { entries } = await read()
        expect(await places()).toEqual([
            ['current', 60, 127],
            ['current', 61, 127],
            ['current', 98, 1],
            ['short-term', 60, 127],
        ])
        for (const { baseDate, baseTime, expiresAt } of entries) {
            expect(baseDate).toMatch(/^\d{8}$/)
            expect(baseTime).toMatch(/^\d{4}$/)
            expect(Date.parse(expiresAt)).toBeGreaterThan(Date.now())
        }
        expect(entries.map(({ isNoData }) => isNoData)).toEqual([false, false, true, false])
        expect(Date.parse(entries[2]?.expiresAt ?? '')).toBeLessThanOrEqual(Date.now() + 30_000)
    })

    test('비운 격자만 다시 받아 온다', async () => {
        await clear()
        await fill()
        countFetches()
        await fill()
        expect(countFetches()).toBe(0)

        expect(await clear('?nx=60&ny=127&kind=current')).toEqual({ removed: 1 })
        expect(await places()).not.toContainEqual(['current', 60, 127])
        await fill()
        expect(countFetches()).toBe(1)

        expect(await clear('?nx=60')).toEqual({ removed: 2 })
        await fill()
        expect(countFetches()).toBe(2)

        expect(await clear('?kind=current')).toEqual({ removed: 3 })
        expect(await places()).toEqual([['short-term', 60, 127]])
        expect(await clear('?nx=1')).toEqual({ removed: 0 })
        expect(await clear()).toEqual({ removed: 1 })
        expect(await places()).toEqual([])
    })

    test('모르는 종류는 거절하고 아무것도 비우지 않는다', async () => {
        await fill()
        for (const query of ['?kind=version', '?kind=', '?nx=a']) expect((await call('DELETE', `${CACHE}${query}`, 'admin')).status).toBe(400)
        expect(await places()).toHaveLength(4)
    })
})

test('서버를 다시 켜면 캐시가 비어 있다', async () => {
    const useOnce = async () => {
        const hub = await startHub({ upstream: WEATHER_UPSTREAM })
        try {
            const count = async () => {
                const { json } = await hub.request(CACHE, { actor: 'admin' })
                return (json as { data: { entries: unknown[] } }).data.entries.length
            }
            const before = await count()
            await hub.request('/api/weather/current?nx=60&ny=127', { headers: { 'x-weather-key': 'weather-key-active' } })
            return [before, await count()]
        } finally {
            await hub.stop()
        }
    }
    expect([await useOnce(), await useOnce()]).toEqual([
        [0, 1],
        [0, 1],
    ])
}, 60_000)
