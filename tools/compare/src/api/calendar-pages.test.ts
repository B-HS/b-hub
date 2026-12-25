import { expect, test } from 'bun:test'
import { createCsrfToken } from '../page-requests'
import { EVENTS, GROUPS, createClient, type Event } from './calendar'
import { useHub } from './server'

type Group = { id: string; name: string; color: string; isVisible: boolean }

const getHub = useHub()
const call = createClient(getHub)

/** Sends a form of the pages that the hub draws itself. Returns where it leads. */
const submit = async (path: string, fields: Record<string, string> = {}) => {
    const response = await getHub().request(`/manage/calendar${path}`, {
        method: 'POST',
        actor: 'user',
        headers: { 'content-type': 'application/x-www-form-urlencoded' },
        body: new URLSearchParams({ _csrf: createCsrfToken('user'), ...fields }).toString(),
    })
    expect(response.status).toBe(303)
    return response.headers.get('location') ?? ''
}
const readEvent = async (uid: string) => (await call<Event>('GET', `${EVENTS}/detail/${uid}`)).data
const readGroups = async () => (await call<Group[]>('GET', GROUPS)).data

test('옛 화면에서 일정을 고친다', async () => {
    const event = { summary: '화면에서', dtstart: '2026-05-04T10:00', dtend: '2026-05-04T12:00' }
    expect(await submit('/events/meeting-1/update', { ...event, groupId: 'compare-group-home' })).toContain('flash=ok')
    expect(await readEvent('meeting-1')).toMatchObject({ title: '화면에서', endTime: '12:00', groupId: 'compare-group-home', color: '#123456' })
    expect(await submit('/events/meeting-1/update', { ...event, groupId: 'compare-group-admin' })).toContain('flash=err')
    expect(await submit('/events/admin-5/update', event)).toContain('flash=err')
    expect(await readEvent('meeting-1')).toMatchObject({ groupId: 'compare-group-home' })
})

test('옛 화면에서 그룹을 만들고 고치고 지운다', async () => {
    expect(await submit('/groups', { name: '화면 그룹', color: '#3b82f6' })).toContain('flash=ok')
    const created = (await readGroups()).at(-1)
    expect(created).toMatchObject({ name: '화면 그룹', color: '#3b82f6' })
    // The page sends every value back, also a color from before there was a rule for them.
    expect(await submit('/groups/compare-group-home/update', { name: '집', color: 'blue', isVisible: 'true' })).toContain('flash=ok')
    expect((await readGroups()).find(({ id }) => id === 'compare-group-home')).toMatchObject({ color: 'blue', isVisible: true })
    expect(await submit(`/groups/${created?.id}/update`, { name: '화면 그룹', color: 'red' })).toContain('flash=err')
    expect(await submit(`/groups/${created?.id}/delete`)).toContain('flash=ok')
    expect(await submit('/groups/compare-group-home/delete')).toContain('flash=err')
    expect((await readGroups()).map(({ id }) => id)).toEqual(['compare-group-home', 'compare-group-work'])
})
