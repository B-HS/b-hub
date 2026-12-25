import { describe, expect, test } from 'bun:test'
import {
    CALDAV,
    EVENTS,
    GROUPS,
    countWaiting,
    createClient,
    createIcs,
    createPhone,
    shorten,
    type Event,
    type InvalidField,
    type Occurrence,
} from './calendar'
import { useHub } from './server'

const MAY = 'startDate=2026-05-01&endDate=2026-05-31'
/** Every Tuesday and Thursday from 5 May to 30 June, except for 7 May. */
const WEEKLY = 'weekly-3@b-calendar'
const NOT_FOUND = { status: 404, code: 'CALENDAR_EVENT_NOT_FOUND' }
const FOREIGN_GROUP = { status: 404, code: 'CALENDAR_GROUP_NOT_FOUND' }
/** Of the repetitions that began before a period and last into it, only so many are listed. */
const EARLIER_OCCURRENCES = 31
const refuse = (...fields: InvalidField[]) => ({ status: 400, code: 'VALIDATION_ERROR', fields })

const getHub = useHub()
const call = createClient(getHub)
const phone = createPhone(getHub)

const list = async (query: string, actor: 'user' | 'admin' | 'other' = 'user') => {
    const { status, data } = await call<Occurrence[]>('GET', `${EVENTS}/range?${query}`, undefined, actor)
    expect(status).toBe(200)
    return data
}
const listDates = async (uid: string, query = MAY, actor: 'user' | 'admin' | 'other' = 'user') =>
    (await list(query, actor)).filter((event) => event.uid === uid).map((event) => event.occurrenceDate)
/** The days of several events together, in order. */
const listTitled = async (title: string, query: string) =>
    (await list(query))
        .filter((event) => event.title === title)
        .map((event) => event.occurrenceDate)
        .toSorted()

type NewEvent = { summary: string; dtstart: string; dtend: string } & Record<string, unknown>

/** Creates an event, with the exceptions that only another request can set. */
const create = async ({ exdate, ...event }: NewEvent, actor: 'user' | 'admin' | 'other' = 'user') => {
    const created = await call<{ uid: string }>('POST', EVENTS, event, actor)
    expect(created.status).toBe(201)
    const { uid } = created.data
    if (exdate) expect((await call('PUT', `${EVENTS}/${uid}`, { exdate }, actor)).status).toBe(200)
    return uid
}
const readExceptions = async (uid: string) => {
    const [row]: { exdate: string[] | string | null; rrule: Record<string, unknown> | string | null }[] = await getHub()
        .sql`SELECT exdate, rrule FROM calendar_event WHERE uid = ${uid}`
    if (!row) return undefined
    const parse = (value: unknown) => (typeof value === 'string' ? (JSON.parse(value) as unknown) : value)
    return { exdate: parse(row.exdate), rrule: parse(row.rrule) }
}
const isDeleted = async (uid: string) => {
    const rows: unknown[] = await getHub().sql`SELECT 1 FROM deleted_calendar_event WHERE uid = ${uid}`
    return rows.length > 0 && (await readExceptions(uid)) === undefined
}
const daily = (summary: string, extra: Record<string, unknown> = {}): NewEvent => ({
    summary,
    dtstart: '2027-03-01T09:00:00Z',
    dtend: '2027-03-01T10:00:00Z',
    rrule: { freq: 'DAILY', count: 6 },
    ...extra,
})
const MARCH = 'startDate=2027-03-01&endDate=2027-03-31'
const march = (...days: number[]) => days.map((day) => `2027-03-${String(day).padStart(2, '0')}`)

describe('기간별 일정 조회', () => {
    test('회차마다 식별자와 원래 날짜가 있고 제외한 회차는 없다', async () => {
        const events = await list(MAY)
        expect(events.filter(({ uid }) => uid === WEEKLY).map((event) => event.startDate)).toEqual([
            '2026-05-05',
            '2026-05-12',
            '2026-05-14',
            '2026-05-19',
            '2026-05-21',
            '2026-05-26',
            '2026-05-28',
        ])
        for (const { id, uid, occurrenceId, occurrenceDate, startDate } of events)
            expect([id, occurrenceId, occurrenceDate]).toEqual([uid, `${uid}:${startDate}`, startDate])
    })

    test('반복이 없는 일정은 예외가 적혀 있어도 그대로다', async () => {
        expect(await listDates('holiday-2')).toEqual(['2026-05-10'])
        // An event that ends when the period begins is still part of it.
        expect(await listDates('holiday-2', 'startDate=2026-05-13&endDate=2026-05-13')).toEqual(['2026-05-10'])
        expect(await listDates('holiday-2', 'startDate=2026-05-14&endDate=2026-05-14')).toEqual([])
    })

    test('제외한 회차를 세 가지 모양으로 읽는다', async () => {
        const exdate = ['20270302T090000', '20270303', '20270304T000000Z']
        const uid = await create(daily('세 모양', { exdate }))
        expect(await listDates(uid, MARCH)).toEqual(march(1, 5, 6))
    })

    test('UTC 로 적은 회차는 사용자의 시간대로 읽는다', async () => {
        // The clocks in New York change on 14 March 2027.
        const event = daily('뉴욕', { dtstart: '2027-03-13T09:00:00Z', dtend: '2027-03-13T10:00:00Z' })
        const uid = await create({ ...event, exdate: ['20270313T140000Z', '20270314T140000Z', '20270315T130000Z'] }, 'admin')
        expect(await listDates(uid, MARCH, 'admin')).toEqual(march(14, 16, 17, 18))
    })

    test('종일 일정은 날짜만 본다', async () => {
        const event = daily('종일', { dtstart: '2027-03-01T00:00:00Z', dtend: '2027-03-02T00:00:00Z', isAllDay: true })
        const uid = await create({ ...event, exdate: ['20270302T000000Z', '20270304'] }, 'admin')
        expect(await listDates(uid, MARCH, 'admin')).toEqual(march(1, 3, 5, 6))
    })

    test('기간 전에 시작해 이어지는 회차를 넣고, 앞에서 끝난 회차는 넣지 않는다', async () => {
        const trip = await create({
            summary: '출장',
            dtstart: '2027-02-23T00:00:00Z',
            dtend: '2027-02-26T00:00:00Z',
            isAllDay: true,
            rrule: { freq: 'WEEKLY' },
        })
        expect(await listDates(trip, 'startDate=2027-03-04&endDate=2027-03-10')).toEqual(march(2, 9))
        expect(await listDates(trip, 'startDate=2027-03-05&endDate=2027-03-08')).toEqual([])
        const [first] = (await list('startDate=2027-03-04&endDate=2027-03-04')).filter(({ uid }) => uid === trip)
        expect(first).toMatchObject({ occurrenceId: `${trip}:2027-03-02`, startDate: '2027-03-02', endDate: '2027-03-05' })
    })

    test('달 조회도 같다', async () => {
        type Detail = { uid: string; dtstart: string; occurrenceId: string; occurrenceDate: string }
        const { data } = await call<Detail[]>('GET', `${EVENTS}?year=2026&month=4`)
        const weekly = data.filter(({ uid }) => uid === WEEKLY)
        expect(weekly.map(({ occurrenceDate }) => occurrenceDate)).toEqual(await listDates(WEEKLY))
        expect(weekly[1]).toMatchObject({ dtstart: '2026-05-12T09:00:00.000Z', occurrenceId: `${WEEKLY}:2026-05-12` })
    })

    test('반복 간격보다 긴 일정도 조회한 날의 회차가 있고 앞의 회차는 가까운 것만 있다', async () => {
        const uid = await create({
            summary: '끝을 잘못 적은 반복',
            dtstart: '1996-01-01T00:00:00Z',
            dtend: '2036-01-01T00:00:00Z',
            description: '가'.repeat(5000),
            rrule: { freq: 'DAILY' },
        })
        const day = await listDates(uid, 'startDate=2026-05-01&endDate=2026-05-01')
        expect(day).toHaveLength(EARLIER_OCCURRENCES + 1)
        expect([day.at(0), day.at(-2), day.at(-1)]).toEqual(['2026-03-31', '2026-04-30', '2026-05-01'])
        const month = await listDates(uid)
        expect(month.slice(0, EARLIER_OCCURRENCES)).toEqual(day.slice(0, -1))
        expect(month.slice(EARLIER_OCCURRENCES)).toEqual(Array.from({ length: 31 }, (_, index) => `2026-05-${String(index + 1).padStart(2, '0')}`))
        expect((await call('DELETE', `${EVENTS}/${uid}`)).status).toBe(204)
    })

    test('매일 반복이 많아도 나중에 만든 일정까지 모두 준다', async () => {
        const HABITS = 28
        const at = (date: string) => ({ dtstart: `${date}T09:00:00Z`, dtend: `${date}T10:00:00Z` })
        const habits: string[] = []
        while (habits.length < HABITS) habits.push(await create({ summary: '매일', ...at('2029-01-01'), rrule: { freq: 'DAILY' } }, 'admin'))
        const appointment = await create({ summary: '약속', ...at('2029-01-01') }, 'admin')
        const holiday = await create({ summary: '휴가', ...at('2029-07-01') }, 'admin')

        const events = await list('startDate=2029-01-01&endDate=2030-01-01', 'admin')
        const count = (uid: string) => events.filter((event) => event.uid === uid).length
        expect([...habits, appointment, holiday].map(count)).toEqual([...habits.map(() => 366), 1, 1])
        for (const uid of habits) expect((await call('DELETE', `${EVENTS}/${uid}`, undefined, 'admin')).status).toBe(204)
    })

    test('기간의 한도는 그대로다', async () => {
        await list('startDate=2026-01-01&endDate=2027-01-01')
        for (const query of ['startDate=2026-01-01&endDate=2027-01-02', 'startDate=2026-05-02&endDate=2026-05-01'])
            expect(await call('GET', `${EVENTS}/range?${query}`)).toMatchObject({ status: 400, code: 'CALENDAR_INVALID_DATE_RANGE' })
    })
})

describe('시작과 끝의 순서', () => {
    const BEFORE_START = refuse({ path: 'endDate', reason: 'before_start' })
    const NIGHT = { summary: '야간 근무', dtstart: '2027-04-01T22:00:00Z', dtend: '2027-04-02T06:00:00Z' }

    test('날짜, 시각, 종일 여부 중 하나만 보내도 합친 결과를 검사한다', async () => {
        const uid = await create(NIGHT)
        const change = (json: unknown) => call<Event>('PATCH', `${EVENTS}/${uid}`, json)
        const before = await getHub().readTables()
        for (const json of [{ endDate: '2027-04-01' }, { startDate: '2027-04-03' }, { startDate: '2027-04-02', endDate: '2027-04-01' }])
            expect(await change(json)).toMatchObject(BEFORE_START)
        expect(await getHub().readTables()).toEqual(before)
        expect(await change({ startDate: '2027-04-02', startTime: '05:00' })).toMatchObject({ status: 200 })
        expect(await change({ startTime: '06:01' })).toMatchObject(BEFORE_START)
        expect(await change({ endTime: '04:59' })).toMatchObject(BEFORE_START)
        expect(await change({ endTime: '05:00' })).toMatchObject({ status: 200, data: { startTime: '05:00', endTime: '05:00' } })
    })

    test('종일 여부만 바꿔도 시각의 순서를 검사한다', async () => {
        const uid = await create({ summary: '시각이 남은 종일', dtstart: '2027-04-05T00:00:00Z', dtend: '2027-04-05T00:00:00Z', isAllDay: true })
        await getHub().sql`UPDATE calendar_event SET dtstart = '2027-04-05 10:00:00' WHERE uid = ${uid}`
        const before = await getHub().readTables()
        expect(await call('PATCH', `${EVENTS}/${uid}`, { isAllDay: false })).toMatchObject(BEFORE_START)
        expect(await call('PUT', `${EVENTS}/${uid}`, { isAllDay: false })).toMatchObject(refuse({ path: 'dtend', reason: 'before_start' }))
        expect(await getHub().readTables()).toEqual(before)
        expect(await call('PATCH', `${EVENTS}/${uid}`, { isAllDay: true })).toMatchObject({ status: 200, data: { isAllDay: true } })
    })

    test('종일 일정은 시작과 같은 날까지 줄일 수 있다', async () => {
        const uid = await create({ summary: '종일', dtstart: '2027-04-05T10:00:00Z', dtend: '2027-04-07T00:00:00Z', isAllDay: true })
        expect(await call('PATCH', `${EVENTS}/${uid}`, { endDate: '2027-04-05' })).toMatchObject({ status: 200, data: { endDate: '2027-04-05' } })
        expect(await call('PATCH', `${EVENTS}/${uid}`, { endDate: '2027-04-04' })).toMatchObject(BEFORE_START)
    })

    test('PUT 은 한쪽 값만 보내도 검사한다', async () => {
        const uid = await create(NIGHT)
        for (const json of [{ dtend: '2027-04-01T21:59:59Z' }, { dtstart: '2027-04-02T06:00:01Z' }])
            expect(await call('PUT', `${EVENTS}/${uid}`, json)).toMatchObject(refuse({ path: 'dtend', reason: 'before_start' }))
        expect((await call('PUT', `${EVENTS}/${uid}`, { dtend: '2027-04-01T22:00:00Z' })).status).toBe(200)
    })

    test('뒤집힌 채로 저장된 일정도 다른 값은 고칠 수 있다', async () => {
        const uid = await create(NIGHT)
        await getHub().sql`UPDATE calendar_event SET dtend = '2027-03-31 06:00:00' WHERE uid = ${uid}`
        expect(await call('PATCH', `${EVENTS}/${uid}`, { title: '새 제목', groupId: 'compare-group-home' })).toMatchObject({
            status: 200,
            data: { title: '새 제목', startDate: '2027-04-01', endDate: '2027-03-31' },
        })
        expect((await call('PUT', `${EVENTS}/${uid}`, { summary: '또 새 제목' })).status).toBe(200)
        expect(await call('PATCH', `${EVENTS}/${uid}`, { startTime: '21:00' })).toMatchObject(BEFORE_START)
        expect((await call('PATCH', `${EVENTS}/${uid}`, { endDate: '2027-04-02' })).status).toBe(200)
    })
})

describe('반복 일정의 일부', () => {
    const removeSome = (uid: string, scope: string, date?: string, actor: 'user' | 'admin' = 'user') =>
        call('DELETE', `${EVENTS}/${uid}?scope=${scope}${date ? `&occurrenceDate=${date}` : ''}`, undefined, actor)
    const changeSome = (uid: string, scope: string, occurrenceDate: string, changes: Record<string, unknown>, actor: 'user' | 'admin' = 'user') =>
        call<Event>('PATCH', `${EVENTS}/${uid}`, { scope, occurrenceDate, ...changes }, actor)

    test('한 회차만 고치면 단독 일정이 되고 나머지는 남는다', async () => {
        const uid = await create(daily('한 회차', { groupId: 'compare-group-work', color: 'bg-red-500' }))
        const { status, data } = await changeSome(uid, 'one', '2027-03-03', { startDate: '2027-03-20', endDate: '2027-03-20', startTime: '08:00' })
        expect(status).toBe(200)
        expect(data).toMatchObject({ title: '한 회차', startDate: '2027-03-20', startTime: '08:00', endTime: '10:00' })
        expect(data).toMatchObject({ groupId: 'compare-group-work', color: 'bg-red-500', sequence: 0 })
        expect(data.uid).not.toBe(uid)
        expect(data).not.toHaveProperty('rrule')
        expect(await listDates(uid, MARCH)).toEqual(march(1, 2, 4, 5, 6))
        expect(await readExceptions(uid)).toEqual({ exdate: ['20270303T090000'], rrule: { freq: 'DAILY', count: 6 } })
        expect(await readExceptions(data.uid)).toEqual({ exdate: null, rrule: null })
    })

    test('종일 일정의 회차는 날짜로 제외한다', async () => {
        const uid = await create(daily('종일 회차', { dtstart: '2027-03-01T00:00:00Z', dtend: '2027-03-02T00:00:00Z', isAllDay: true }))
        expect((await removeSome(uid, 'one', '2027-03-02')).status).toBe(204)
        expect(await readExceptions(uid)).toMatchObject({ exdate: ['20270302'] })
        expect(await listDates(uid, MARCH)).toEqual(march(1, 3, 4, 5, 6))
        expect(await phone.download(uid)).toContain('\r\nEXDATE;VALUE=DATE:20270302\r\n')
    })

    test('나눈 두 반복을 합치면 원래 회차와 같고 남은 횟수가 맞다', async () => {
        const uid = await create(daily('나누기', { exdate: ['20270302T090000', '20270305T000000Z'] }))
        const original = await listTitled('나누기', MARCH)
        const { data } = await changeSome(uid, 'following', '2027-03-04', { description: '바뀐 뒤' })
        expect(data).toMatchObject({ startDate: '2027-03-04', rrule: { freq: 'DAILY', count: 3 }, description: '바뀐 뒤' })
        expect(await listTitled('나누기', MARCH)).toEqual(original)
        expect(await listDates(uid, MARCH)).toEqual(march(1, 3))
        expect(await listDates(data.uid, MARCH)).toEqual(march(4, 6))
        expect(await readExceptions(uid)).toEqual({
            exdate: ['20270302T090000'],
            rrule: { freq: 'DAILY', until: '2027-03-04T08:59:59.000Z' },
        })
        expect(await readExceptions(data.uid)).toMatchObject({ exdate: ['20270305T000000Z'] })
    })

    test('첫 회차부터 바꾸면 비게 된 원본이 지워진다', async () => {
        const uid = await create(daily('처음부터'))
        const version = await phone.readVersion()
        const { data } = await changeSome(uid, 'following', '2027-03-01', { title: '모두 새로' })
        expect(data).toMatchObject({ rrule: { count: 6 } })
        expect(await isDeleted(uid)).toBe(true)
        expect(await call('GET', `${EVENTS}/detail/${uid}`)).toMatchObject(NOT_FOUND)
        expect(await phone.synchronize(version)).toEqual({ changed: [shorten(data.uid)], deleted: [shorten(uid)] })
    })

    test('모두 옮기면 원본의 시작과 제외한 회차, 요일이 함께 옮겨진다', async () => {
        const uid = await create({
            summary: '모두',
            dtstart: '2027-03-02T09:00:00Z',
            dtend: '2027-03-02T10:00:00Z',
            rrule: { freq: 'WEEKLY', byDay: ['TU', 'TH'], until: '2027-03-25T09:00:00.000Z' },
            exdate: ['20270309T090000'],
        })
        expect(await listDates(uid, MARCH)).toEqual(march(2, 4, 11, 16, 18, 23, 25))
        const { data } = await changeSome(uid, 'all', '2027-03-11', {
            startDate: '2027-03-12',
            endDate: '2027-03-12',
            startTime: '14:00',
            endTime: '14:30',
        })
        expect(data).toMatchObject({ uid, startDate: '2027-03-03', startTime: '14:00', endTime: '14:30', rrule: { byDay: ['WE', 'FR'] } })
        expect(await listDates(uid, MARCH)).toEqual(march(3, 5, 12, 17, 19, 24, 26))
        expect(await readExceptions(uid)).toMatchObject({ exdate: ['20270310T140000'], rrule: { until: '2027-03-26T14:00:00.000Z' } })
    })

    test('모두의 제목만 고치면 날짜가 그대로다', async () => {
        const uid = await create(daily('제목', { exdate: ['20270302T000000Z'] }))
        const before = [await listDates(uid, MARCH), await readExceptions(uid)]
        expect(await changeSome(uid, 'all', '2027-03-04', { title: '새 제목' })).toMatchObject({
            status: 200,
            data: { uid, title: '새 제목', startDate: '2027-03-01', sequence: 2 },
        })
        expect([await listDates(uid, MARCH), await readExceptions(uid)]).toEqual(before)
    })

    test('요일의 순서가 정해진 반복은 다른 날로 옮길 수 없다', async () => {
        const uid = await create({
            summary: '첫 월요일',
            dtstart: '2027-03-01T09:00:00Z',
            dtend: '2027-03-01T10:00:00Z',
            rrule: { freq: 'MONTHLY', byDay: ['1MO'] },
        })
        const before = await getHub().readTables()
        const tomorrow = { startDate: '2027-04-06', endDate: '2027-04-06' }
        for (const scope of ['all', 'following'])
            expect(await changeSome(uid, scope, '2027-04-05', tomorrow)).toMatchObject(refuse({ path: 'scope', reason: 'invalid_value' }))
        expect(await getHub().readTables()).toEqual(before)
        expect(await changeSome(uid, 'one', '2027-04-05', tomorrow)).toMatchObject({ status: 200, data: { startDate: '2027-04-06' } })
        expect(await changeSome(uid, 'all', '2027-05-03', { startTime: '08:00' })).toMatchObject({ status: 200, data: { startDate: '2027-03-01' } })
    })

    test('달마다 있는 날이 아니면 매달 반복을 옮길 수 없다', async () => {
        const at = (date: string) => ({ dtstart: `${date}T09:00:00Z`, dtend: `${date}T10:00:00Z`, rrule: { freq: 'MONTHLY' } })
        const monthEnd = await create({ summary: '매달 30일', ...at('2027-01-30') })
        const withException = await create({ summary: '4월은 빼고', ...at('2027-01-30'), exdate: ['20270430T090000'] })
        const firstDay = createIcs('UID:first-day', 'SUMMARY:휴대폰의 매달 1일', 'DTSTART;VALUE=DATE:20270101', 'RRULE:FREQ=MONTHLY')
        expect(await phone.upload('first-day', firstDay)).toBe(201)
        const before = await getHub().readTables()
        for (const [uid, scope, date, startDate] of [
            [monthEnd, 'all', '2027-04-30', '2027-05-01'],
            [withException, 'following', '2027-03-30', '2027-04-01'],
            ['first-day', 'all', '2027-03-01', '2027-02-28'],
        ] as const)
            expect(await changeSome(uid, scope, date, { startDate, endDate: startDate })).toMatchObject(
                refuse({ path: 'scope', reason: 'invalid_value' }),
            )
        expect(await getHub().readTables()).toEqual(before)

        const nextDay = { startDate: '2027-05-01', endDate: '2027-05-01' }
        expect(await changeSome(monthEnd, 'one', '2027-04-30', nextDay)).toMatchObject({ status: 200, data: nextDay })
        const uid = await create({ summary: '매달 5일', ...at('2027-01-05'), exdate: ['20270405T090000'] })
        expect(await changeSome(uid, 'all', '2027-03-05', { startDate: '2027-03-02', endDate: '2027-03-02' })).toMatchObject({
            status: 200,
            data: { startDate: '2027-01-02' },
        })
        expect(await listDates(uid, 'startDate=2027-01-01&endDate=2027-06-30')).toEqual([
            '2027-01-02',
            '2027-02-02',
            '2027-03-02',
            '2027-05-02',
            '2027-06-02',
        ])
    })

    test('한 회차에 다른 반복 규칙을 줄 수 없다', async () => {
        const uid = await create(daily('규칙'))
        expect(await changeSome(uid, 'one', '2027-03-02', { rrule: { freq: 'WEEKLY' } })).toMatchObject(
            refuse({ path: 'rrule', reason: 'invalid_value' }),
        )
        const same = await changeSome(uid, 'one', '2027-03-02', { rrule: { freq: 'DAILY', count: 6 } })
        expect(same.status).toBe(200)
        expect(same.data).not.toHaveProperty('rrule')
    })

    test('한 회차, 그 뒤, 모두를 지운다', async () => {
        const uid = await create(daily('지우기'))
        expect((await removeSome(uid, 'one', '2027-03-02')).status).toBe(204)
        expect(await listDates(uid, MARCH)).toEqual(march(1, 3, 4, 5, 6))
        expect((await removeSome(uid, 'following', '2027-03-05')).status).toBe(204)
        expect(await listDates(uid, MARCH)).toEqual(march(1, 3, 4))
        expect((await removeSome(uid, 'all', '2027-03-03')).status).toBe(204)
        expect(await isDeleted(uid)).toBe(true)
    })

    test('마지막으로 남은 회차를 지우면 일정이 지워진다', async () => {
        const uid = await create(daily('마지막', { rrule: { freq: 'DAILY', count: 2 } }))
        expect((await removeSome(uid, 'one', '2027-03-01')).status).toBe(204)
        expect(await isDeleted(uid)).toBe(false)
        expect((await removeSome(uid, 'one', '2027-03-02')).status).toBe(204)
        expect(await isDeleted(uid)).toBe(true)
    })

    test('회차가 아닌 날과 이미 제외한 회차는 400 이고 아무것도 바뀌지 않는다', async () => {
        const before = await getHub().readTables()
        const wrongDate = refuse({ path: 'occurrenceDate', reason: 'invalid_value' })
        for (const date of ['2026-05-06', '2026-05-07', '2026-05-04', '2026-07-02', '9999-12-31'])
            for (const scope of ['one', 'following', 'all']) {
                expect(await changeSome('weekly-3', scope, date, { title: '바꾸기' })).toMatchObject(wrongDate)
                expect(await removeSome('weekly-3', scope, date)).toMatchObject(wrongDate)
            }
        expect(await removeSome('meeting-1', 'one', '2026-05-05')).toMatchObject(wrongDate)
        expect(await removeSome('weekly-3', 'one')).toMatchObject(refuse({ path: 'occurrenceDate', reason: 'required' }))
        expect(await call('PATCH', `${EVENTS}/weekly-3`, { scope: 'one', title: 'a' })).toMatchObject(
            refuse({ path: 'occurrenceDate', reason: 'required' }),
        )
        expect(await removeSome('weekly-3', 'some', '2026-05-12')).toMatchObject(refuse({ path: 'scope', reason: 'invalid_value' }))
        expect(await changeSome('weekly-3', 'one', '12/05/2026', {})).toMatchObject({ status: 400, code: 'VALIDATION_ERROR' })
        const tooFar = (path: string) => refuse({ path, reason: 'out_of_range' })
        expect(await changeSome('weekly-3', 'one', '+262142-12-31', {})).toMatchObject(tooFar('occurrenceDate'))
        for (const scope of ['one', 'following', 'all'])
            expect(await changeSome('weekly-3', scope, '2026-05-12', { startDate: '+10000-01-01' })).toMatchObject(tooFar('startDate'))
        expect(await removeSome('weekly-3', 'one', encodeURIComponent('+262142-12-31'))).toMatchObject(tooFar('occurrenceDate'))
        const upsideDown = { startDate: '2026-05-13', endDate: '2026-05-12' }
        expect(await changeSome('weekly-3', 'one', '2026-05-12', upsideDown)).toMatchObject(refuse({ path: 'endDate', reason: 'before_start' }))
        expect(await getHub().readTables()).toEqual(before)
    })

    test('없는 일정의 수정은 404, 삭제는 204 다', async () => {
        const before = await getHub().readTables()
        for (const uid of ['none', 'admin-5']) {
            expect(await changeSome(uid, 'one', '2026-05-04', { title: '바꾸기' })).toMatchObject(NOT_FOUND)
            for (const scope of ['one', 'following', 'all']) expect((await removeSome(uid, scope, '2026-05-04')).status).toBe(204)
        }
        expect(await changeSome('weekly-3', 'one', '2026-05-12', { groupId: 'compare-group-admin' })).toMatchObject(FOREIGN_GROUP)
        expect(await getHub().readTables()).toEqual(before)
    })

    test('UTC 로 적어 제외한 회차는 사용자의 시간대로 알아본다', async () => {
        const uid = await create({ ...daily('뉴욕의 일부'), dtstart: '2027-03-13T09:00:00Z', dtend: '2027-03-13T10:00:00Z' }, 'admin')
        // The clocks in New York change on 14 March 2027.
        expect((await call('PUT', `${EVENTS}/${uid}`, { exdate: ['20270315T130000Z'] }, 'admin')).status).toBe(200)
        const wrongDate = refuse({ path: 'occurrenceDate', reason: 'invalid_value' })
        for (const scope of ['one', 'following', 'all']) {
            expect(await changeSome(uid, scope, '2027-03-15', { title: '바꾸기' }, 'admin')).toMatchObject(wrongDate)
            expect(await removeSome(uid, scope, '2027-03-15', 'admin')).toMatchObject(wrongDate)
        }
        expect(await listDates(uid, MARCH, 'admin')).toEqual(march(13, 14, 16, 17, 18))
        const nextDay = { startDate: '2027-03-17', endDate: '2027-03-17' }
        expect(await changeSome(uid, 'all', '2027-03-16', nextDay, 'admin')).toMatchObject({ status: 200, data: { startDate: '2027-03-14' } })
        expect(await listDates(uid, MARCH, 'admin')).toEqual(march(14, 15, 17, 18, 19))
        expect(await readExceptions(uid)).toMatchObject({ exdate: ['20270316T090000'] })
    })

    test('9999년까지 이어지는 반복을 옮겨도 달력을 읽고 지울 수 있다', async () => {
        const WEEK = 'startDate=2027-01-04&endDate=2027-01-31'
        const LAST = '9999-12-31T23:59:59.000Z'
        const january = (...days: number[]) => days.map((day) => `2027-01-${String(day).padStart(2, '0')}`)
        for (const scope of ['all', 'following'])
            for (const until of ['99991231', '99991231T235959Z']) {
                const uid = `${scope}-${until.toLowerCase()}`
                const ics = createIcs(`UID:${uid}`, 'SUMMARY:먼 끝', 'DTSTART;VALUE=DATE:20270105', `RRULE:FREQ=WEEKLY;UNTIL=${until}`)
                expect(await phone.upload(uid, ics)).toBe(201)
                expect(await listDates(uid, WEEK)).toEqual(january(5, 12, 19, 26))
                const { status, data } = await changeSome(uid, scope, '2027-01-12', { startDate: '2027-01-13', endDate: '2027-01-14' })
                expect({ status, rrule: data.rrule }).toEqual({ status: 200, rrule: { freq: 'WEEKLY', until: LAST } })
                expect(await listDates(data.uid, WEEK)).toEqual(scope === 'all' ? january(6, 13, 20, 27) : january(13, 20, 27))
                expect(await phone.download(data.uid)).toContain('\r\nRRULE:FREQ=WEEKLY;UNTIL=99991231\r\n')
                expect((await getHub().request('/api/calendar/ics-token-user')).status).toBe(200)
                for (const event of new Set([uid, data.uid])) expect((await call('DELETE', `${EVENTS}/${event}`)).status).toBe(204)
            }
        // Without a weekday the days of the months are compared, which needs an end that rules can have.
        const monthly = await create({
            summary: '매달',
            dtstart: '2027-01-05T09:00:00Z',
            dtend: '2027-01-05T10:00:00Z',
            rrule: { freq: 'MONTHLY', until: '9999-12-31T12:00:00-12:00' },
        })
        expect(await changeSome(monthly, 'all', '2027-02-05', { startDate: '2027-02-06', endDate: '2027-02-06' })).toMatchObject({
            status: 200,
            data: { startDate: '2027-01-06', rrule: { until: LAST } },
        })
        expect(await phone.download(monthly)).toContain('\r\nRRULE:FREQ=MONTHLY;UNTIL=99991231T145959Z\r\n')
        expect((await call('DELETE', `${EVENTS}/${monthly}`)).status).toBe(204)
    })

    test('저장할 수 없는 날로는 옮기지 않는다', async () => {
        const uid = await create({ ...daily('먼 옛날'), dtstart: '2020-01-01T09:00:00Z', dtend: '2020-01-01T10:00:00Z', rrule: { freq: 'DAILY' } })
        const lastDay = await create({
            summary: '마지막 날',
            dtstart: '2027-12-31T00:00:00Z',
            dtend: '2028-01-01T00:00:00Z',
            isAllDay: true,
            rrule: { freq: 'YEARLY' },
        })
        const before = await getHub().readTables()
        const firstDay = { startDate: '0001-01-01', endDate: '0001-01-01' }
        expect(await changeSome(uid, 'all', '2027-03-05', firstDay)).toMatchObject(refuse({ path: 'scope', reason: 'invalid_value' }))
        for (const scope of ['one', 'following'])
            expect(await changeSome(lastDay, scope, '9999-12-31', { title: '새 제목' })).toMatchObject(
                refuse({ path: 'endDate', reason: 'out_of_range' }),
            )
        expect(await getHub().readTables()).toEqual(before)
        expect(await changeSome(uid, 'one', '2027-03-05', firstDay)).toMatchObject({ status: 200, data: firstDay })
        expect(await changeSome(lastDay, 'all', '9999-12-31', { title: '새 제목' })).toMatchObject({ status: 200, data: { startDate: '2027-12-31' } })

        // A rule that ends before it begins would end before the first year.
        const ended = await create({ ...daily('이미 끝난 반복'), rrule: { freq: 'DAILY', until: '2025-01-01T00:00:00Z' } })
        expect(await changeSome(ended, 'all', '2027-03-01', firstDay)).toMatchObject({ status: 200, data: firstDay })
        expect(await call('GET', `${EVENTS}/detail/${ended}`)).toMatchObject({ status: 200, data: firstDay })
        for (const event of [uid, lastDay, ended]) expect((await call('DELETE', `${EVENTS}/${event}`)).status).toBe(204)
    })

    test('어떻게 지워도 휴대폰에 삭제가 전해진다', async () => {
        const remove = {
            whole: (uid: string) => call('DELETE', `${EVENTS}/${uid}`),
            one: (uid: string) => removeSome(uid, 'one', '2027-03-01'),
            following: (uid: string) => removeSome(uid, 'following', '2027-03-01'),
            all: (uid: string) => removeSome(uid, 'all', '2027-03-01'),
        }
        for (const [name, removeEvent] of Object.entries(remove)) {
            const uid = await create(daily(`삭제 ${name}`, { rrule: { freq: 'DAILY', count: name === 'one' ? 1 : 3 } }))
            const version = await phone.readVersion()
            expect((await removeEvent(uid)).status).toBe(204)
            expect(await phone.readVersion()).not.toBe(version)
            expect(await phone.synchronize(version)).toEqual({ changed: [], deleted: [shorten(uid)] })
        }
        const uid = await create(daily('회차만 삭제'))
        const version = await phone.readVersion()
        expect((await removeSome(uid, 'one', '2027-03-02')).status).toBe(204)
        expect(await phone.readVersion()).not.toBe(version)
        expect(await phone.synchronize(version)).toEqual({ changed: [shorten(uid)], deleted: [] })
    })

    test('반복이 없는 일정에 범위를 보내도 그 일정을 고치고 지운다', async () => {
        const uid = await create({ summary: '한 번', dtstart: '2027-03-01T09:00:00Z', dtend: '2027-03-01T10:00:00Z' })
        for (const [scope, date, startDate] of [
            ['one', '2027-03-01', '2027-03-02'],
            ['following', '2027-03-02', '2027-03-03'],
            ['all', '2027-03-03', '2027-03-04'],
        ] as const)
            expect(await changeSome(uid, scope, date, { startDate, endDate: startDate })).toMatchObject({ status: 200, data: { uid, startDate } })
        expect((await removeSome(uid, 'one', '2027-03-04')).status).toBe(204)
        expect(await isDeleted(uid)).toBe(true)
    })

    test('범위가 없으면 전처럼 원본을 고치고 지운다', async () => {
        const uid = await create(daily('범위 없음', { exdate: ['20270302T090000'] }))
        expect(
            await call('PATCH', `${EVENTS}/${uid}`, { startDate: '2027-03-03', endDate: '2027-03-03', occurrenceDate: '2027-03-05' }),
        ).toMatchObject({
            status: 200,
            data: { uid, startDate: '2027-03-03', rrule: { count: 6 } },
        })
        expect(await readExceptions(uid)).toMatchObject({ exdate: ['20270302T090000'] })
        expect((await call('DELETE', `${EVENTS}/${uid}`)).status).toBe(204)
        expect(await isDeleted(uid)).toBe(true)
        expect((await call('DELETE', `${EVENTS}/${uid}`)).status).toBe(204)
    })

    test('휴대폰에 새 일정과 바뀐 일정이 전해지고, 휴대폰이 그대로 돌려보내도 회차가 같다', async () => {
        const uid = await create({ ...daily('휴대폰'), rrule: { freq: 'DAILY' }, exdate: ['20270302T090000'] })
        const query = 'startDate=2027-03-01&endDate=2027-03-12'
        const version = await phone.readVersion()
        const { data: single } = await changeSome(uid, 'one', '2027-03-03', { startTime: '07:00' })
        const { data: following } = await changeSome(uid, 'following', '2027-03-06', { startTime: '08:00' })
        expect(await phone.readVersion()).not.toBe(version)
        expect(await phone.synchronize(version)).toEqual({ changed: [uid, single.uid, following.uid].map(shorten).toSorted(), deleted: [] })

        const ics = await phone.download(uid)
        expect(ics).toContain('\r\nRRULE:FREQ=DAILY;UNTIL=20270305T235959Z\r\n')
        expect(ics).toContain('\r\nEXDATE;TZID=Asia/Seoul:20270303T090000\r\n')
        const feed = (await getHub().request('/api/calendar/ics-token-user')).text
        for (const event of [uid, single.uid, following.uid]) expect(feed).toContain(`\r\nUID:${event}\r\n`)

        const before = await list(query)
        for (const event of [uid, single.uid, following.uid]) expect(await phone.upload(event, await phone.download(event))).toBe(204)
        const withoutVersion = (events: Occurrence[]) => events.map(({ sequence: _, updatedAt: __, ...event }) => event)
        expect(withoutVersion(await list(query))).toEqual(withoutVersion(before))
        expect(await listTitled('휴대폰', query)).toEqual(march(1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12))
    })

    test('먼저 온 요청이 끝나기를 기다렸다가 그 결과를 읽고 바꾼다', async () => {
        const uid = await create(daily('차례로'))
        const { sql, waitFor } = getHub()
        // Neither request can store anything before both have read what they are going to change.
        const { answers } = await sql.begin(async (other) => {
            await other`SELECT id FROM calendar_event WHERE uid = ${uid} FOR UPDATE`
            const answers = Promise.all([removeSome(uid, 'one', '2027-03-02'), changeSome(uid, 'one', '2027-03-04', { title: '차례로 둘째' })])
            await waitFor(async () => (await countWaiting(getHub())) === 2 || undefined)
            return { answers }
        })
        expect((await answers).map(({ status }) => status)).toEqual([204, 200])
        expect(await listDates(uid, MARCH)).toEqual(march(1, 3, 5, 6))
    })

    test('같은 일정의 회차를 동시에 바꿔도 모두 남는다', async () => {
        const uid = await create(daily('동시에', { rrule: { freq: 'DAILY', count: 20 } }))
        const days = Array.from({ length: 12 }, (_, index) => index + 2)
        const answers = await Promise.all(
            march(...days).map(async (date, index) =>
                index % 2 === 0 ? removeSome(uid, 'one', date) : changeSome(uid, 'one', date, { title: '동시에 바꾼 것' }),
            ),
        )
        expect(answers.map(({ status }) => status)).toEqual(days.map((_, index) => (index % 2 === 0 ? 204 : 200)))
        expect(await listDates(uid, MARCH)).toEqual(march(1, 14, 15, 16, 17, 18, 19, 20))
        expect(await listTitled('동시에 바꾼 것', MARCH)).toEqual(march(3, 5, 7, 9, 11, 13))
    })
})

describe('일정 하나', () => {
    test('남의 그룹에 넣을 수 없다', async () => {
        const before = await getHub().readTables()
        const event = { summary: '남의 그룹', dtstart: '2027-03-01T09:00:00Z', dtend: '2027-03-01T10:00:00Z' }
        const form = { title: '남의 그룹', startDate: '2027-03-01', endDate: '2027-03-01' }
        for (const groupId of ['compare-group-admin', 'nothing'])
            for (const [method, path, json] of [
                ['POST', EVENTS, event],
                ['POST', `${EVENTS}/create`, form],
                ['PATCH', `${EVENTS}/meeting-1`, {}],
                ['PUT', `${EVENTS}/meeting-1`, {}],
            ] as const)
                expect(await call(method, path, { ...json, groupId })).toMatchObject(FOREIGN_GROUP)
        expect(await getHub().readTables()).toEqual(before)
    })

    test('상세와 저장한 결과에 만든 시각과 수정 시각이 있다', async () => {
        const read = async () => (await call<Event>('GET', `${EVENTS}/detail/birthday-4`)).data
        const before = await read()
        const startedAt = Date.now()
        const { data } = await call<Event>('PATCH', `${EVENTS}/birthday-4`, { title: '새 제목' })
        expect(data.createdAt).toBe(before.createdAt)
        expect(Date.parse(data.updatedAt)).toBeGreaterThanOrEqual(startedAt)
        expect(Date.parse(before.updatedAt)).toBeLessThan(startedAt)
        expect(await read()).toEqual(data)
    })
})

describe('휴대폰에서 고친 일정', () => {
    test('색과 그룹이 남는다', async () => {
        const ics = createIcs('UID:meeting-1@b-calendar', 'SUMMARY:폰에서 고친 회의', 'DTSTART:20260504T010000Z', 'DTEND:20260504T023000Z')
        for (const path of [`${CALDAV}/meeting-1.ics`, '/caldav/caldav-token-user/meeting-1.ics']) {
            expect((await getHub().request(path, { method: 'PUT', body: ics })).status).toBe(204)
            expect((await call<Event>('GET', `${EVENTS}/detail/meeting-1`)).data).toMatchObject({
                title: '폰에서 고친 회의',
                color: '#123456',
                groupId: 'compare-group-work',
            })
        }
    })

    test('새 일정에는 색과 그룹이 없다', async () => {
        expect(await phone.upload('phone-9', createIcs('UID:phone-9', 'SUMMARY:폰에서 만든 일정', 'DTSTART:20270601T010000Z'))).toBe(201)
        const { data } = await call<Event>('GET', `${EVENTS}/detail/phone-9`)
        expect(data).toMatchObject({ title: '폰에서 만든 일정', groupId: null })
        expect(data).not.toHaveProperty('color')
    })
})

describe('일정 검색', () => {
    type Match = Event & { nextOccurrence: string | null }
    const search = async (query: string) => {
        const answer = await call<Match[]>('GET', `${EVENTS}/search?${query}`, undefined, 'other')
        expect(answer).toMatchObject({ status: 200 })
        return answer
    }
    const findTitles = async (query: string) => (await search(query)).data.map(({ title }) => title)
    const at = (date: string) => ({ dtstart: `${date}T09:00:00Z`, dtend: `${date}T10:00:00Z` })

    test('찾은 일정마다 다음 회차와 만든 시각이 있고 반복은 한 줄이다', async () => {
        const { data: group } = await call<{ id: string }>('POST', GROUPS, { name: '검색', color: 'bg-red-500' }, 'other')
        await create({ summary: '가 100% 회의', ...at('2020-01-06'), rrule: { freq: 'WEEKLY' }, location: '서울역', groupId: group.id }, 'other')
        await create({ summary: '나 끝난 반복', ...at('2020-02-03'), rrule: { freq: 'WEEKLY', count: 2 }, description: '100점' }, 'other')
        await create(
            { summary: '다 모두 제외', ...at('2020-03-02'), rrule: { freq: 'DAILY', count: 2 }, exdate: ['20200302T090000', '20200303'] },
            'other',
        )
        await create({ summary: '라 지난 일정', ...at('2020-04-06') }, 'other')
        await create({ summary: '마 먼 일정', ...at('2090-05-01'), groupId: group.id }, 'other')

        const { data, pagination } = await search('sort=start&order=asc')
        expect(pagination).toEqual({ page: 1, limit: 20, total: 5, totalPages: 1 })
        expect(data.map(({ title }) => title.slice(0, 1))).toEqual(['가', '나', '다', '라', '마'])
        expect(data.map(({ nextOccurrence }) => nextOccurrence !== null)).toEqual([true, false, false, false, true])
        expect(new Date(`${data[0]?.nextOccurrence}T00:00:00Z`).getUTCDay()).toBe(1)
        expect(data[4]).toMatchObject({ startDate: '2090-05-01', startTime: '09:00', nextOccurrence: '2090-05-01', groupId: group.id })
        for (const { createdAt, updatedAt } of data) expect([createdAt, updatedAt].map((time) => Date.parse(time) > 0)).toEqual([true, true])
        expect(data[0]).not.toHaveProperty('occurrenceId')
        expect((await search('')).data.map(({ title }) => title.slice(0, 1))).toEqual(['마', '라', '다', '나', '가'])
    })

    test('제목, 설명, 장소에서 적은 그대로 찾는다', async () => {
        expect(await findTitles(`q=${encodeURIComponent('100%')}`)).toEqual(['가 100% 회의'])
        expect(await findTitles(`q=${encodeURIComponent('100')}&order=asc`)).toEqual(['가 100% 회의', '나 끝난 반복'])
        expect(await findTitles(`q=${encodeURIComponent('서울역')}`)).toEqual(['가 100% 회의'])
        expect(await findTitles('q=_')).toEqual([])
    })

    test('기간은 회차로 본다', async () => {
        const titles = async (query: string) => (await findTitles(`order=asc&${query}`)).map((title) => title.slice(0, 1))
        expect(await titles('from=2020-02-10&to=2020-02-10')).toEqual(['가', '나'])
        expect(await titles('from=2020-02-11&to=2020-02-16')).toEqual([])
        expect(await titles('from=2020-02-11&to=2020-02-17')).toEqual(['가'])
        expect(await titles('from=2020-03-01&to=2020-03-03')).toEqual(['가'])
        expect(await titles('to=2020-04-05')).toEqual(['가', '나'])
        expect(await titles('from=2020-04-06T10:00&to=2020-04-06T10:00')).toEqual(['라'])
        expect(await titles('from=2020-04-06T10:01')).toEqual(['가', '마'])
        expect(await titles('from=2089-01-01&to=2099-12-31')).toEqual(['가', '마'])
        expect(await call('GET', `${EVENTS}/search?from=2026-05-02&to=2026-05-01`)).toMatchObject({
            status: 400,
            code: 'CALENDAR_INVALID_DATE_RANGE',
        })
    })

    test('쪽을 나눠도 전체 수가 맞다', async () => {
        for (const period of ['', '&from=2000-01-01&to=2099-12-31']) {
            const total = period ? 4 : 5
            const pages = await Promise.all([1, 2, 3, 4].map((page) => search(`limit=2&order=asc&page=${page}${period}`)))
            expect(pages.map(({ data }) => data.length)).toEqual([2, 2, total - 4, 0])
            for (const { pagination } of pages) expect(pagination).toMatchObject({ limit: 2, total, totalPages: Math.ceil(total / 2) })
            expect(new Set(pages.flatMap(({ data }) => data.map(({ uid }) => uid))).size).toBe(total)
        }
        expect((await search('limit=2&page=4294967295&from=2000-01-01')).data).toEqual([])
    })

    test('그룹, 반복 여부, 정렬', async () => {
        const { data: groups } = await call<{ id: string }[]>('GET', GROUPS, undefined, 'other')
        expect(await findTitles(`groupId=${groups[0]?.id}&order=asc`)).toEqual(['가 100% 회의', '마 먼 일정'])
        expect(await findTitles('groupId=none&isRecurring=false')).toEqual(['라 지난 일정'])
        expect(await findTitles('groupId=none&isRecurring=true&order=asc')).toEqual(['나 끝난 반복', '다 모두 제외'])
        const uid = (await search('q=%EB%9D%BC')).data[0]?.uid
        await call('PATCH', `${EVENTS}/${uid}`, { description: '방금 고침' }, 'other')
        expect((await findTitles('sort=updated'))[0]).toBe('라 지난 일정')
        expect((await findTitles('sort=created&order=asc'))[0]).toBe('가 100% 회의')
    })

    test('다음 회차는 사용자의 시계로 정한다', async () => {
        const clock = (minutes: number) => new Date(Date.now() + 9 * 60 * 60 * 1000 + minutes * 60 * 1000).toISOString()
        const [past, soon, today] = [clock(-1), clock(5), clock(0).slice(0, 10)]
        await create({ summary: '시계 지난', dtstart: past, dtend: soon }, 'other')
        await create({ summary: '시계 곧', dtstart: soon, dtend: soon }, 'other')
        await create({ summary: '시계 종일', dtstart: `${today}T00:00:00Z`, dtend: `${today}T00:00:00Z`, isAllDay: true }, 'other')
        const { data } = await search(`q=${encodeURIComponent('시계')}&sort=created&order=asc`)
        const next = Object.fromEntries(data.map(({ title, nextOccurrence }) => [title, nextOccurrence]))
        // The day may end while this runs.
        if (clock(0).startsWith(today)) expect(next['시계 종일']).toBe(today)
        expect(next).toMatchObject({ '시계 지난': null, '시계 곧': soon.slice(0, 10) })
    })

    test('남의 그룹은 404, 한도를 넘은 값은 400 이다', async () => {
        for (const id of ['compare-group-admin', 'nothing', ''])
            expect(await call('GET', `${EVENTS}/search?groupId=${id}`)).toMatchObject({ status: 404, code: 'CALENDAR_GROUP_NOT_FOUND' })
        const tooLong = refuse({ path: 'q', reason: 'too_long', limit: 100 })
        expect(await call('GET', `${EVENTS}/search?q=${'가'.repeat(101)}`)).toMatchObject(tooLong)
        expect((await search(`q=${'가'.repeat(100)}`)).data).toEqual([])
        expect(await call('GET', `${EVENTS}/search?limit=501`)).toMatchObject(refuse({ path: 'limit', reason: 'out_of_range', limit: 500 }))
        expect((await search('limit=500')).pagination).toMatchObject({ limit: 500 })
        for (const [name, value] of [
            ['from', '+262142-12-31'],
            ['to', '+10000-01-01'],
            ['to', '-0001-01-01'],
        ] as const)
            expect(await call('GET', `${EVENTS}/search?${name}=${encodeURIComponent(value)}`)).toMatchObject(
                refuse({ path: name, reason: 'out_of_range' }),
            )
        for (const query of ['sort=title', 'order=up', 'isRecurring=1', 'from=yesterday', 'to=2026-02-30'])
            expect(await call('GET', `${EVENTS}/search?${query}`)).toMatchObject({ status: 400, code: 'VALIDATION_ERROR' })
    })
})
