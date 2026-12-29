import { describe, expect, test } from 'bun:test'
import { createClient } from './calendar'
import { useHub } from './server'

type Page = { id: string; title: string; parentId: string | null; position: string; revision: number; seq: number; trashedAt: string | null }
type Overview = { seq: number; folders: Page[]; recentPages: Page[]; counts: { pages: number; trash: number; expired: number } }
type Changes = { pages: Page[]; deleted: { entity: string; id: string }[]; nextCursor: string; hasMore: boolean }
type Outcomes = { seq: number; results: { id: string; status: string; error?: { code: string } }[] }

const MEMO = '/api/memo'
const id = () => crypto.randomUUID()

describe('메모를 두 기기에서 쓰기', () => {
    const getHub = useHub()
    const call = createClient(getHub)
    const mutate = (mutations: unknown[]) => call<Outcomes>('POST', `${MEMO}/mutations`, { mutations })
    const changes = async (cursor?: string) =>
        (await call<Changes>('GET', `${MEMO}/changes${cursor === undefined ? '' : `?cursor=${encodeURIComponent(cursor)}`}`)).data

    test('떨어져 있던 기기가 쌓은 것을 한 번만 적용하고, 다른 기기는 바뀐 것만 받는다', async () => {
        const phone = await changes()
        expect(phone.pages.map(({ title }) => title)).toEqual(['메모'])

        const [folder, trip, packing] = [id(), id(), id()]
        const written = [
            { id: id(), type: 'page.create', page: { id: folder, kind: 'folder', title: '여행' } },
            { id: id(), type: 'page.create', page: { id: trip, parentId: folder, title: '여행 준비' } },
            { id: id(), type: 'page.create', page: { id: packing, parentId: trip, title: '짐 목록' } },
            { id: id(), type: 'page.update', pageId: trip, changes: { title: '오사카 여행 준비', isPinned: true } },
            { id: id(), type: 'page.move', pageId: id(), parentId: folder },
        ]
        const sent = await mutate(written)
        expect(sent.data.results.map(({ status, error }) => error?.code ?? status)).toEqual([
            'applied',
            'applied',
            'applied',
            'applied',
            'MEMO_PAGE_NOT_FOUND',
        ])
        expect((await mutate(written)).data).toEqual(sent.data)

        const received = await changes(phone.nextCursor)
        expect(received.pages.map(({ title }) => title)).toEqual(['여행', '짐 목록', '오사카 여행 준비'])
        expect((await changes(received.nextCursor)).pages).toEqual([])

        await call('POST', `${MEMO}/pages/${folder}/trash`)
        const { data } = await call<Overview>('GET', `${MEMO}/bootstrap`)
        expect(data).toMatchObject({ counts: { pages: 0, trash: 1 }, seq: sent.data.seq + 3 })
        expect((await changes(received.nextCursor)).pages.every(({ trashedAt }) => trashedAt !== null)).toBe(true)
        await call('POST', `${MEMO}/pages/${folder}/restore`)
        expect((await call<Overview>('GET', `${MEMO}/bootstrap`)).data.counts).toEqual({ pages: 2, trash: 0, expired: 0 })
    })
    test('지우는 권한이 없는 토큰은 묶음으로도 지우지 못한다', async () => {
        const issue = (permissions: string[]) => call<{ token: string }>('POST', '/api/auth/token', { permissions })
        const { data } = await issue(['own:memo:read', 'own:memo:write'])
        const send = (method: string, path: string, json?: unknown) =>
            getHub().request(`${MEMO}${path}`, { method, json, headers: { authorization: `Bearer ${data.token}` } })
        const pageId = id()
        const create = { id: id(), type: 'page.create', page: { id: pageId, title: '토큰으로 씀' } }
        const trash = { id: id(), type: 'page.trash', pageId }

        expect((await send('POST', '/mutations', { mutations: [create, trash] })).status).toBe(403)
        expect((await send('GET', `/pages/${pageId}`)).status).toBe(404)
        expect((await send('POST', '/mutations', { mutations: [create] })).status).toBe(200)
        expect((await send('GET', `/pages/${pageId}`)).status).toBe(200)
        expect((await send('POST', `/pages/${pageId}/trash`)).status).toBe(403)
    })
})
