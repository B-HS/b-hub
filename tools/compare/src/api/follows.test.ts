import { expect, test } from 'bun:test'
import type { Actor } from '../session'
import { BLOG_ORIGIN } from './request'
import { useHub } from './server'

const FOLLOWS = '/api/blog/admin/follows'
const CREATED_AT = '2026-03-01T00:00:00.000Z'
const [ADMIN, NORMAL, OTHER] = ['compare-user-admin', 'compare-user-normal', 'compare-user-other']

type Follow = { followerId: string; followerEmail: string | null; followingId: string; followingEmail: string | null; createdAt: string }

const getHub = useHub()
const read = async (query = '', actor: Actor = 'admin') => {
    const { status, json } = await getHub().request(`${FOLLOWS}${query}`, { actor, origin: BLOG_ORIGIN })
    expect(status).toBe(200)
    const { data, pagination } = json as { data: Follow[]; pagination: unknown }
    return { items: data, pairs: data.map(({ followerId, followingId }) => [followerId, followingId]), pagination }
}

test('같은 시각의 것은 두 사용자로 순서를 고정한다', async () => {
    const { items, pagination } = await read()
    expect(items).toEqual([
        { followerId: ADMIN, followerEmail: 'admin@example.test', followingId: OTHER, followingEmail: 'other@example.test', createdAt: CREATED_AT },
        { followerId: NORMAL, followerEmail: 'user@example.test', followingId: ADMIN, followingEmail: 'admin@example.test', createdAt: CREATED_AT },
        { followerId: OTHER, followerEmail: 'other@example.test', followingId: ADMIN, followingEmail: 'admin@example.test', createdAt: CREATED_AT },
    ])
    expect(pagination).toEqual({ page: 1, limit: 20, total: 3, totalPages: 1 })
    expect((await read('?limit=1&page=3')).pairs).toEqual([[OTHER, ADMIN]])
    await getHub().sql`UPDATE follows SET created_at = '2026-03-02' WHERE followerId = ${OTHER}`
    expect((await read('?limit=1')).pairs).toEqual([[OTHER, ADMIN]])
    await getHub().sql`UPDATE follows SET created_at = '2026-03-01' WHERE followerId = ${OTHER}`
})

test('편집자에게는 이메일을 주지 않는다', async () => {
    const [seen, hidden] = [await read(), await read('', 'editor')]
    expect(hidden.items).toEqual(seen.items.map((follow) => ({ ...follow, followerEmail: null, followingEmail: null })))
})

test('사용자가 어느 쪽에 있어도 찾는다', async () => {
    expect(await read(`?userId=${OTHER}`)).toMatchObject({
        pairs: [
            [ADMIN, OTHER],
            [OTHER, ADMIN],
        ],
        pagination: { total: 2 },
    })
    expect((await read(`?userId=${NORMAL}`)).pairs).toEqual([[NORMAL, ADMIN]])
    expect(await read('?userId=nobody')).toMatchObject({ pairs: [], pagination: { total: 0, totalPages: 0 } })
})
