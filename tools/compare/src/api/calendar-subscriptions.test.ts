import { describe, expect, test } from 'bun:test'
import { EVENTS, SUBSCRIPTION, countWaiting, createClient, createPhone } from './calendar'
import { CONSOLE_ORIGIN } from './request'
import { useHub } from './server'

type Subscription = {
    token: string
    icsToken: string
    name: string | null
    caldavUrl: string
    icsUrl: string
    isActive: boolean
    lastAccessedAt: string | null
    createdAt: string
}

const BASE_URL = 'https://api.gumyo.net'
const NOT_FOUND = { status: 404, code: 'CALENDAR_SUBSCRIPTION_NOT_FOUND' }
const MANAGEMENT = '/api/calendar/admin'

describe.each([
    ['CALDAV_PUBLIC_URL 없이', {}, BASE_URL],
    ['CALDAV_PUBLIC_URL 이 있으면', { CALDAV_PUBLIC_URL: 'https://caldav.example.test/' }, 'https://caldav.example.test'],
] as const)('캘린더 구독, %s', (_, environment, caldavOrigin) => {
    const getHub = useHub({ environment })
    const call = createClient(getHub)
    const phone = createPhone(getHub)

    test('모든 응답이 같은 모양이다', async () => {
        const expectComplete = ({ status, data }: { status: number; data: Subscription }) => {
            expect(status).toBe(200)
            expect(data).toEqual({
                token: expect.stringMatching(/./),
                icsToken: expect.stringMatching(/./),
                name: data.name,
                caldavUrl: `${caldavOrigin}/caldav/${data.token}/`,
                icsUrl: `${BASE_URL}/api/calendar/${data.icsToken}`,
                isActive: true,
                lastAccessedAt: data.lastAccessedAt,
                createdAt: '2026-05-01T00:00:00.000Z',
            })
            return data
        }
        const first = expectComplete(await call<Subscription>('GET', SUBSCRIPTION, undefined, 'admin'))
        expect(first).toMatchObject({ token: 'caldav-token-admin', name: null, lastAccessedAt: '2036-01-01T00:00:00.000Z' })
        expect(expectComplete(await call<Subscription>('POST', SUBSCRIPTION, { name: '무시' }, 'admin'))).toEqual(first)
        expect(expectComplete(await call<Subscription>('PATCH', SUBSCRIPTION, { name: '새 이름' }, 'admin'))).toEqual({ ...first, name: '새 이름' })
        const second = expectComplete(await call<Subscription>('POST', `${SUBSCRIPTION}/regenerate`, undefined, 'admin'))
        expect([second.token === first.token, second.icsToken]).toEqual([false, first.icsToken])
        const third = expectComplete(await call<Subscription>('POST', `${SUBSCRIPTION}/regenerate-ics`, undefined, 'admin'))
        expect([third.token, third.icsToken === second.icsToken]).toEqual([second.token, false])
    })

    test('이름을 바꾸면 휴대폰과 ICS 에 새 이름이 간다', async () => {
        const startedAt = Date.now()
        expect((await call('PATCH', SUBSCRIPTION, { name: '일 & <집>', isActive: false })).data).toMatchObject({ name: '일 & <집>', isActive: true })
        // Versions are the time of the last change.
        expect(Number.parseInt(await phone.readVersion(), 36)).toBeGreaterThanOrEqual(startedAt)
        expect(await phone.describe()).toContain('<D:displayname>일 &amp; &lt;집&gt;</D:displayname>')
        expect((await getHub().request('/api/calendar/ics-token-user')).text).toContain('\r\nX-WR-CALNAME:일 & <집>\r\n')
    })

    test('일정이 바뀌는 동안 이름을 바꿔도 휴대폰이 그 일정을 놓치지 않는다', async () => {
        const { sql, waitFor } = getHub()
        const readNumber = (version: string) => Number.parseInt(version, 36)
        const before = await phone.readVersion()
        // The event has its new time but cannot be stored yet when the name changes.
        const { answers, seen } = await sql.begin(async (other) => {
            await other`SELECT id FROM calendar_event WHERE uid = 'holiday-2' FOR UPDATE`
            const event = call('PATCH', `${EVENTS}/holiday-2`, { title: '바뀐 휴가' })
            await waitFor(async () => (await countWaiting(getHub())) === 1 || undefined)
            const name = call('PATCH', SUBSCRIPTION, { name: '그 사이의 이름' })
            await waitFor(async () => (await countWaiting(getHub())) === 2 || (await phone.readVersion()) !== before || undefined)
            return { answers: Promise.all([event, name]), seen: await phone.readVersion() }
        })
        expect((await answers).map(({ status }) => status)).toEqual([200, 200])
        expect(readNumber(await phone.readVersion())).toBeGreaterThan(readNumber(seen))
        expect(await phone.synchronize(seen)).toEqual({ changed: ['holiday-2'], deleted: [] })
    })

    test('이름의 길이를 검사한다', async () => {
        const before = await getHub().readTables()
        const refuse = (reason: string, limit?: number) => ({ status: 400, fields: [{ path: 'name', reason, ...(limit ? { limit } : {}) }] })
        expect(await call('PATCH', SUBSCRIPTION, { name: '' })).toMatchObject(refuse('too_short', 1))
        expect(await call('PATCH', SUBSCRIPTION, { name: '가'.repeat(256) })).toMatchObject(refuse('too_long', 255))
        expect(await call('PATCH', SUBSCRIPTION, {})).toMatchObject(refuse('required'))
        expect(await call('PATCH', SUBSCRIPTION, { name: null })).toMatchObject(refuse('invalid_type'))
        expect(await call('POST', SUBSCRIPTION, { name: '가'.repeat(256) }, 'other')).toMatchObject(refuse('too_long', 255))
        expect(await getHub().readTables()).toEqual(before)
        expect((await call('PATCH', SUBSCRIPTION, { name: '가'.repeat(255) })).status).toBe(200)
    })

    test('구독이 없으면 404 이고 남의 구독은 그대로다', async () => {
        const before = await getHub().readTables()
        expect(await call('GET', SUBSCRIPTION, undefined, 'other')).toMatchObject(NOT_FOUND)
        expect(await call('PATCH', SUBSCRIPTION, { name: '이름' }, 'other')).toMatchObject(NOT_FOUND)
        for (const name of ['regenerate', 'regenerate-ics'])
            expect(await call('POST', `${SUBSCRIPTION}/${name}`, undefined, 'other')).toMatchObject(NOT_FOUND)
        expect(await getHub().readTables()).toEqual(before)
    })

    test('관리자가 끈 구독은 다시 발급하거나 이름을 바꿔도 켜지지 않는다', async () => {
        const open = async ({ token, icsToken }: Subscription) =>
            Promise.all([`/caldav/${token}/`, `/api/calendar/${icsToken}`].map(async (path) => (await getHub().request(path)).status))
        const off = { isActive: false }
        expect((await call('PATCH', `${MANAGEMENT}/subscriptions/compare-subscription-user`, off, 'admin')).status).toBe(200)
        expect((await call<Subscription>('GET', SUBSCRIPTION)).data).toMatchObject(off)
        for (const [method, path, json] of [
            ['POST', SUBSCRIPTION, {}],
            ['PATCH', SUBSCRIPTION, { name: '이름', isActive: true }],
            ['POST', `${SUBSCRIPTION}/regenerate`, undefined],
            ['POST', `${SUBSCRIPTION}/regenerate-ics`, undefined],
        ] as const) {
            const { status, data } = await call<Subscription>(method, path, json)
            expect([status, data.isActive, await open(data)]).toEqual([200, false, [404, 404]])
        }
    })
})

describe('캘린더 관리', () => {
    const getHub = useHub()
    const call = createClient(getHub, 'admin')
    type Row = Record<string, unknown> & { uid: string; id: string }
    const list = async (path: string) => {
        const answer = await call<Row[]>('GET', `${MANAGEMENT}/${path}`)
        expect(answer.status).toBe(200)
        return answer
    }
    const findIds = async (path: string) => (await list(path)).data.map(({ id, uid }) => id ?? uid)

    test('일정의 시각은 저장된 값 그대로이고 종일이면 시각이 없다', async () => {
        const { data, pagination } = await list('events?order=asc')
        expect(pagination).toEqual({ page: 1, limit: 20, total: 5, totalPages: 1 })
        expect(data.map(({ uid }) => uid)).toEqual(['birthday-4', 'meeting-1@b-calendar', 'admin-5', 'weekly-3@b-calendar', 'holiday-2'])
        expect(data[2]).toEqual({
            uid: 'admin-5',
            userId: 'compare-user-admin',
            userEmail: 'admin@example.test',
            timezone: 'America/New_York',
            title: '관리자 일정',
            startDate: '2026-05-04',
            endDate: '2026-05-04',
            startTime: '10:00',
            endTime: '11:00',
            isAllDay: false,
            status: 'confirmed',
            isRecurring: false,
            groupId: 'compare-group-admin',
            groupName: '관리',
            groupColor: 'green',
            createdAt: '2026-05-05T00:00:00.000Z',
            updatedAt: '2026-05-05T00:00:00.000Z',
        } as unknown as Row)
        expect(data[0]).toMatchObject({ timezone: 'Asia/Seoul', startDate: '2020-05-20', endDate: '2020-05-21', isAllDay: true, isRecurring: true })
        expect(data[0]).toMatchObject({ status: null, groupId: null, groupName: null, groupColor: null })
        for (const field of ['startTime', 'endTime', 'description', 'location']) expect(data[0]).not.toHaveProperty(field)
        for (const field of ['description', 'location']) expect(data[1]).not.toHaveProperty(field)
    })

    test('일정을 제목, 사용자, 그룹, 상태, 기간으로 거른다', async () => {
        const uids = async (query: string) => (await findIds(`events?order=asc&${query}`)).map((uid) => uid.split('@')[0])
        expect(await uids(`q=${encodeURIComponent('일정')}`)).toEqual(['admin-5'])
        expect(await uids(`q=${encodeURIComponent('강남')}`)).toEqual([])
        expect(await uids('userId=compare-user-admin')).toEqual(['admin-5'])
        expect(await uids('groupId=compare-group-home')).toEqual(['weekly-3'])
        expect(await uids('status=TENTATIVE')).toEqual(['meeting-1'])
        expect(await uids('from=2026-05-04&to=2026-05-04')).toEqual(['meeting-1', 'admin-5'])
        expect(await uids('to=2026-05-04T10:00')).toEqual(['birthday-4', 'meeting-1', 'admin-5'])
        expect(await uids('userId=nobody')).toEqual([])
        for (const query of ['status=done', 'limit=101', 'to=never'])
            expect(await call('GET', `${MANAGEMENT}/events?${query}`)).toMatchObject({ status: 400, code: 'VALIDATION_ERROR' })
    })

    test('그룹에 일정 수가 있다', async () => {
        const { data } = await list('groups')
        expect(data.map(({ id, eventCount }) => [id, eventCount])).toEqual([
            ['compare-group-admin', 1],
            ['compare-group-home', 1],
            ['compare-group-work', 1],
        ])
        expect(data[1]).toEqual({
            id: 'compare-group-home',
            userId: 'compare-user-normal',
            userEmail: 'user@example.test',
            name: '집',
            color: 'blue',
            sortOrder: 0,
            isVisible: false,
            eventCount: 1,
            createdAt: '2026-05-02T00:00:00.000Z',
            updatedAt: '2026-05-02T00:00:00.000Z',
        } as unknown as Row)
        expect(await findIds(`groups?q=${encodeURIComponent('관')}`)).toEqual(['compare-group-admin'])
        expect(await findIds('groups?userId=compare-user-normal&limit=1&page=2')).toEqual(['compare-group-work'])
    })

    test('구독의 주소와 토큰은 싣지 않는다', async () => {
        const answer = await getHub().request(`${MANAGEMENT}/subscriptions?order=asc`, { actor: 'admin', origin: CONSOLE_ORIGIN })
        expect(answer.text).not.toMatch(/token|ctag/i)
        const { data } = answer.json as { data: Row[] }
        expect(data[0]).toEqual({
            id: 'compare-subscription-admin',
            userId: 'compare-user-admin',
            userEmail: 'admin@example.test',
            name: null,
            isActive: true,
            lastAccessedAt: '2036-01-01T00:00:00.000Z',
            createdAt: '2026-05-01T00:00:00.000Z',
            updatedAt: '2026-05-01T00:00:00.000Z',
        } as unknown as Row)
        expect(await findIds('subscriptions?isActive=false')).toEqual(['compare-subscription-banned'])
        expect(await findIds('subscriptions?isActive=true&order=asc')).toEqual(['compare-subscription-admin', 'compare-subscription-user'])
        expect(await findIds('subscriptions?q=user@example')).toEqual(['compare-subscription-user'])
        expect(await findIds('subscriptions?q=sched')).toEqual(['compare-subscription-user'])
    })

    test('지운 일정의 기록', async () => {
        expect((await call('DELETE', `${EVENTS}/admin-5`)).status).toBe(204)
        const { data, pagination } = await list('deleted-events')
        expect(pagination).toMatchObject({ limit: 30, total: 2 })
        expect(data[0]).toMatchObject({ uid: 'admin-5', userId: 'compare-user-admin', userEmail: 'admin@example.test' })
        expect(data[1]).toEqual({
            uid: 'deleted-uid@example.test',
            userId: 'compare-user-banned',
            userEmail: 'banned@example.test',
            deletedAt: '2026-05-02T00:00:00.000Z',
        } as unknown as Row)
        expect(await findIds('deleted-events?from=2026-05-02&to=2026-05-02&limit=200')).toEqual(['deleted-uid@example.test'])
        expect(await findIds('deleted-events?to=2026-05-01')).toEqual([])
        expect(await findIds('deleted-events?q=admin')).toEqual(['admin-5'])
        for (const path of ['events', 'deleted-events'])
            expect(await call('GET', `${MANAGEMENT}/${path}?from=%2B262142-12-31`)).toMatchObject({
                status: 400,
                fields: [{ path: 'from', reason: 'invalid_format' }],
            })
        expect(await findIds('deleted-events?userId=compare-user-banned')).toEqual(['deleted-uid@example.test'])
    })

    describe('구독 끄고 켜기', () => {
        const turn = (id: string, isActive: unknown) => call('PATCH', `${MANAGEMENT}/subscriptions/${id}`, { isActive })
        const readTokens = async () => {
            const [row]: { token: string; ics_token: string; is_active: number }[] = await getHub()
                .sql`SELECT token, ics_token, is_active FROM calendar_subscription WHERE id = 'compare-subscription-user'`
            if (!row) throw new Error('구독이 없습니다')
            return row
        }
        const open = async ({ token, ics_token }: { token: string; ics_token: string }) =>
            Promise.all([`/caldav/${token}/`, `/api/calendar/${ics_token}`].map(async (path) => (await getHub().request(path)).status))

        test('정지한 사용자의 주소는 정지가 끝날 때까지 열리지 않는다', async () => {
            const { sql } = getHub()
            const tokens = await readTokens()
            await sql`UPDATE user SET banned = TRUE WHERE id = 'compare-user-normal'`
            expect(await open(tokens)).toEqual([404, 404])
            await sql`UPDATE user SET ban_expires = '2036-01-01' WHERE id = 'compare-user-normal'`
            expect(await open(tokens)).toEqual([404, 404])
            await sql`UPDATE user SET ban_expires = '2026-01-01' WHERE id = 'compare-user-normal'`
            expect(await open(tokens)).toEqual([200, 200])
            await sql`UPDATE user SET banned = FALSE, ban_expires = NULL WHERE id = 'compare-user-normal'`
        })

        test('껐다 켜면 예전 주소가 열리지 않는다', async () => {
            const before = await readTokens()
            expect(await open(before)).toEqual([200, 200])
            const off = await turn('compare-subscription-user', false)
            expect(off).toEqual({ status: 200, data: { id: 'compare-subscription-user', isActive: false } })
            expect(await open(before)).toEqual([404, 404])
            const on = await turn('compare-subscription-user', true)
            expect(on).toEqual({ status: 200, data: { id: 'compare-subscription-user', isActive: true } })
            expect(await open(before)).toEqual([404, 404])
            expect(await open(await readTokens())).toEqual([200, 200])
        })

        test('이미 켜진 구독의 주소는 바뀌지 않는다', async () => {
            const before = await readTokens()
            expect((await turn('compare-subscription-user', true)).status).toBe(200)
            expect(await readTokens()).toEqual(before)
            await turn('compare-subscription-user', false)
            const answers = await Promise.all(Array.from({ length: 5 }, () => turn('compare-subscription-user', true)))
            expect(answers.map(({ status }) => status)).toEqual([200, 200, 200, 200, 200])
            expect(await open(await readTokens())).toEqual([200, 200])
        })

        test('없는 구독과 잘못된 값', async () => {
            const before = await getHub().readTables()
            for (const isActive of [true, false]) expect(await turn('nothing', isActive)).toMatchObject(NOT_FOUND)
            expect(await turn('compare-subscription-user', 'yes')).toMatchObject({
                status: 400,
                fields: [{ path: 'isActive', reason: 'invalid_type' }],
            })
            expect(await turn('compare-subscription-user', undefined)).toMatchObject({
                status: 400,
                fields: [{ path: 'isActive', reason: 'required' }],
            })
            expect(await getHub().readTables()).toEqual(before)
        })
    })

    test('실패 기록에 관리 경로가 그대로 남는다', async () => {
        const path = `${MANAGEMENT}/events`
        expect((await getHub().request(`${path}?q=secret`, { actor: 'user', origin: CONSOLE_ORIGIN })).status).toBe(403)
        const found = await getHub().waitFor(async () => {
            const [row]: { service: string }[] = await getHub()
                .sql`SELECT service FROM log_events WHERE JSON_UNQUOTE(JSON_EXTRACT(details, '$.path')) = ${path}`
            return row
        })
        expect(found.service).toBe('b-hub-calendar')
    })
})
