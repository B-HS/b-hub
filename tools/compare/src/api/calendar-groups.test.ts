import { describe, expect, test } from 'bun:test'
import { EVENTS, GROUPS, createClient, createPhone, type Event } from './calendar'
import { useHub } from './server'

type Group = { id: string; name: string; color: string; sortOrder: number; isVisible: boolean; eventCount: number }

const NOT_FOUND = { status: 404, code: 'CALENDAR_GROUP_NOT_FOUND' }
const HAS_EVENTS = { status: 409, code: 'CALENDAR_GROUP_HAS_EVENTS' }
const COLORS = ['red', 'orange', 'amber', 'green', 'emerald', 'blue', 'indigo', 'purple', 'pink'].map((name) => `bg-${name}-500`)
const refuse = (path: string, reason: string) => ({ status: 400, code: 'VALIDATION_ERROR', fields: [{ path, reason }] })

describe('그룹의 일정 수와 순서', () => {
    const getHub = useHub()
    const call = createClient(getHub)
    const list = async () => (await call<Group[]>('GET', GROUPS)).data
    const createGroup = async (name: string, color = 'bg-red-500') => call<Group>('POST', GROUPS, { name, color })
    const reorder = (groupIds: unknown) => call('PUT', `${GROUPS}/order`, { groupIds })

    test('목록에 일정 수가 있다', async () => {
        expect((await list()).map(({ id, eventCount }) => [id, eventCount])).toEqual([
            ['compare-group-home', 1],
            ['compare-group-work', 1],
        ])
        await call('POST', `${EVENTS}/create`, { title: '일정', startDate: '2026-07-01', endDate: '2026-07-01', groupId: 'compare-group-work' })
        expect((await list()).map(({ eventCount }) => eventCount)).toEqual([1, 2])
    })

    test('새 그룹은 맨 뒤에 있고 그 순서를 알려 준다', async () => {
        expect(await createGroup('셋째')).toMatchObject({ status: 201, data: { name: '셋째', sortOrder: 2, isVisible: true } })
        expect(await call('POST', GROUPS, { name: '처음', color: 'bg-red-500' }, 'other')).toMatchObject({ data: { sortOrder: 0 } })
        expect((await list()).at(-1)).toMatchObject({ name: '셋째', sortOrder: 2, eventCount: 0 })
    })

    test('동시에 만들어도 순서가 겹치지 않는다', async () => {
        const created = await Promise.all(Array.from({ length: 6 }, (_, index) => createGroup(`동시 ${index}`)))
        expect(created.map(({ status }) => status)).toEqual(Array.from({ length: 6 }, () => 201))
        expect(created.map(({ data }) => data.sortOrder).toSorted()).toEqual([3, 4, 5, 6, 7, 8])
    })

    test('저장한 순서대로 온다', async () => {
        const ids = (await list()).map(({ id }) => id).toReversed()
        expect(await reorder(ids)).toEqual({ status: 200, data: { updated: true } })
        const groups = await list()
        expect(groups.map(({ id }) => id)).toEqual(ids)
        expect(groups.map(({ sortOrder }) => sortOrder)).toEqual(ids.map((_, index) => index))
        const before = await getHub().readTables()
        expect((await reorder(ids)).status).toBe(200)
        expect(await getHub().readTables()).toEqual(before)
    })

    test('빠지거나 겹치면 400, 남의 것이나 지운 것이 섞이면 404 다', async () => {
        const ids = (await list()).map(({ id }) => id)
        const { data: removed } = await createGroup('지울 것')
        const withRemoved = [...ids, removed.id]
        expect((await call('DELETE', `${GROUPS}/${removed.id}`)).status).toBe(204)
        const before = await getHub().readTables()
        for (const wrong of [ids.slice(1), [...ids, ids[0]], [...ids.slice(1), ids[1]], []])
            expect(await reorder(wrong)).toMatchObject(refuse('groupIds', 'invalid_value'))
        for (const foreign of [withRemoved, [...ids, 'compare-group-admin'], ids.with(0, 'compare-group-admin')])
            expect(await reorder(foreign)).toMatchObject(NOT_FOUND)
        expect(await reorder(undefined)).toMatchObject(refuse('groupIds', 'required'))
        expect(await reorder('compare-group-work')).toMatchObject(refuse('groupIds', 'invalid_type'))
        expect(await getHub().readTables()).toEqual(before)
    })

    test('하나만 옮기는 수정도 그대로 된다', async () => {
        expect(await call('PATCH', `${GROUPS}/compare-group-work`, { sortOrder: 2147483647 })).toMatchObject({
            status: 200,
            data: { sortOrder: 2147483647, eventCount: 2 },
        })
        expect((await list()).at(-1)).toMatchObject({ id: 'compare-group-work' })
        expect(await createGroup('끝')).toMatchObject({ status: 201, data: { sortOrder: 2147483647 } })
    })

    test('색은 정해진 아홉 가지와 여섯 자리 색만 받는다', async () => {
        for (const color of [...COLORS, '#3b82f6', '#ABCDEF']) expect(await createGroup('색', color)).toMatchObject({ status: 201, data: { color } })
        for (const color of ['red', 'bg-slate-400', '#fff', '#3b82f6ff', '#gggggg', 'BG-RED-500', '', 'url(x)'])
            expect(await createGroup('색', color)).toMatchObject(refuse('color', 'invalid_value'))
    })

    test('저장된 색은 규칙에 맞지 않아도 그대로 다시 보낼 수 있다', async () => {
        const change = (json: unknown) => call<Group>('PATCH', `${GROUPS}/compare-group-home`, json)
        expect(await change({ name: '우리 집', color: 'blue' })).toMatchObject({ status: 200, data: { name: '우리 집', color: 'blue' } })
        expect(await change({ name: '다른 집', color: 'green' })).toMatchObject(refuse('color', 'invalid_value'))
        expect((await list()).find(({ id }) => id === 'compare-group-home')).toMatchObject({ name: '우리 집', color: 'blue' })
        expect(await change({ color: 'bg-blue-500' })).toMatchObject({ status: 200, data: { color: 'bg-blue-500' } })
        expect(await change({ color: 'blue' })).toMatchObject(refuse('color', 'invalid_value'))
        expect(await call('PATCH', `${GROUPS}/compare-group-admin`, { color: 'green' })).toMatchObject(NOT_FOUND)
    })
})

describe('일정이 든 그룹 삭제', () => {
    const getHub = useHub()
    const call = createClient(getHub)
    const phone = createPhone(getHub)
    const remove = (id: string, moveTo?: string) => call('DELETE', `${GROUPS}/${id}${moveTo === undefined ? '' : `?moveTo=${moveTo}`}`)
    const readEvent = async (uid: string) => (await call<Event>('GET', `${EVENTS}/detail/${uid}`)).data
    const readVersion = async () => {
        const [row]: { ctag: string }[] = await getHub().sql`SELECT ctag FROM calendar_subscription WHERE user_id = 'compare-user-normal'`
        return row?.ctag
    }

    test('옮길 곳이 없으면 전처럼 409 이고, 옮길 수 없는 곳이면 거절한다', async () => {
        const before = await getHub().readTables()
        expect(await remove('compare-group-work')).toMatchObject(HAS_EVENTS)
        for (const target of ['compare-group-admin', 'nothing', '']) expect(await remove('compare-group-work', target)).toMatchObject(NOT_FOUND)
        for (const target of ['compare-group-work', 'COMPARE-GROUP-WORK'])
            expect(await remove('compare-group-work', target)).toMatchObject(refuse('moveTo', 'invalid_value'))
        for (const target of [undefined, 'none', 'compare-group-work']) expect(await remove('compare-group-admin', target)).toMatchObject(NOT_FOUND)
        expect(await getHub().readTables()).toEqual(before)
    })

    test('다른 그룹으로 옮기고 휴대폰에 알린다', async () => {
        // The sample data has a version that is older than most of its events.
        await call('PATCH', `${EVENTS}/holiday-2`, { title: '휴가' })
        const version = await phone.readVersion()
        const before = await readEvent('weekly-3')
        expect((await remove('compare-group-home', 'compare-group-work')).status).toBe(204)
        const after = await readEvent('weekly-3')
        expect(after).toEqual({ ...before, groupId: 'compare-group-work', updatedAt: after.updatedAt })
        expect(after.updatedAt > before.updatedAt).toBe(true)
        expect((await call<Group[]>('GET', GROUPS)).data).toMatchObject([{ id: 'compare-group-work', eventCount: 2 }])
        expect(await phone.readVersion()).not.toBe(version)
        expect(await phone.synchronize(version)).toEqual({ changed: ['weekly-3'], deleted: [] })
    })

    test('그룹 없이 남긴다', async () => {
        expect((await remove('compare-group-work', 'none')).status).toBe(204)
        for (const uid of ['weekly-3', 'meeting-1']) expect(await readEvent(uid)).toMatchObject({ groupId: null })
        expect((await call<Group[]>('GET', GROUPS)).data).toEqual([])
        expect((await getHub().sql`SELECT id FROM calendar_event WHERE group_id = 'compare-group-admin'`).length).toBe(1)
    })

    test('빈 그룹은 옮길 곳이 있든 없든 지우고, 휴대폰에는 알릴 것이 없다', async () => {
        for (const moveTo of [undefined, 'none']) {
            const { data } = await call<Group>('POST', GROUPS, { name: '빈 그룹', color: 'bg-red-500' })
            const version = await readVersion()
            expect((await remove(data.id, moveTo)).status).toBe(204)
            expect(await remove(data.id, moveTo)).toMatchObject(NOT_FOUND)
            expect(await readVersion()).toBe(version)
        }
    })

    test('지우는 동안 만들거나 옮겨 온 일정도 잃지 않는다', async () => {
        const [from, to] = await Promise.all(
            ['지울 그룹', '남을 그룹'].map(async (name) => (await call<Group>('POST', GROUPS, { name, color: 'bg-red-500' })).data.id),
        )
        const event = { startDate: '2028-01-01', endDate: '2028-01-01', groupId: from }
        const created = Array.from({ length: 10 }, (_, index) => call('POST', `${EVENTS}/create`, { title: `동시 ${index}`, ...event }))
        const moved = ['weekly-3', 'meeting-1'].map((uid) => call('PATCH', `${EVENTS}/${uid}`, { groupId: from }))
        const removed = remove(from ?? '', to)
        const answers = await Promise.all([...created, ...moved])
        expect((await removed).status).toBe(204)
        expect(answers.filter(({ status }) => ![200, 201, 404].includes(status))).toEqual([])
        const done = answers.filter(({ status }) => status !== 404).length
        const [group] = (await call<Group[]>('GET', GROUPS)).data
        expect(group).toMatchObject({ id: to, eventCount: done })
    })
})
