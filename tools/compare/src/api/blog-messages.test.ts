import { describe, expect, test } from 'bun:test'
import { CRON_SECRET } from '../config'
import { createBlogClient } from './blog-client'
import { useHub } from './server'

type Item = {
    id: string
    body: string
    likeCount: number
    bookmarkCount: number
    imageCount: number
    createdAt: string
    deletedAt: string | null
}
type Reaction = { userId: string; userName: string; userEmail: string | null; createdAt: string }
type Detail = Item & {
    original: { id: string; deletedAt: string | null } | null
    images: { id: string }[]
    likes: Reaction[]
    bookmarks: Reaction[]
}
type Message = { id: string; userId: string; body: string; createdAt: string; images: { id: string }[] }
type Timeline = { content: Message[]; nextCursor: string | null; totalElements: number }

const IMAGES = ['11111111-1111-4111-8111-111111111111', '22222222-2222-4222-8222-222222222222']
const MAX_REACTIONS = 100

describe('메시지 관리', () => {
    const getHub = useHub()
    const { asEditor, send } = createBlogClient(getHub)
    const search = async (query = '') => {
        const { status, data, pagination } = await asEditor<Item[]>('GET', `/admin/messages${query}`)
        expect(status).toBe(200)
        return { ids: data.map(({ id }) => id.replace('compare-message-', '')), total: pagination?.total, items: data, pagination }
    }

    test('항목과 조건', async () => {
        const { items, pagination } = await search()
        expect(pagination).toEqual({ page: 1, limit: 30, total: 3, totalPages: 1 })
        expect(items.at(-1)).toEqual({
            id: 'compare-message-1',
            userId: 'compare-user-admin',
            userName: '관리자',
            userEmail: 'admin@example.test',
            body: '첫 메시지',
            replyToId: null,
            retweetOfId: null,
            likeCount: 2,
            bookmarkCount: 1,
            imageCount: 0,
            createdAt: '2026-03-01T00:00:00.000Z',
            updatedAt: '2026-03-01T00:00:00.000Z',
            deletedAt: null,
        } as Item)
        expect(items[1]?.imageCount).toBe(2)
        expect(await search('?deleted=exclude')).toMatchObject({ ids: ['4', '2', '1'], total: 3 })
        expect(await search('?deleted=include&limit=2&page=2')).toMatchObject({ ids: ['2', '1'], total: 4 })
        expect(await search('?deleted=only')).toMatchObject({ ids: ['3'], total: 1 })
        expect(await search('?q=다른 사람')).toMatchObject({ ids: ['4'], total: 1 })
        expect(await search('?q=%25')).toMatchObject({ ids: [], total: 0 })
        expect(await search('?userId=compare-user-admin')).toMatchObject({ ids: ['2', '1'], total: 2 })
        expect((await search('?limit=200')).total).toBe(3)
    })

    test('세 종류를 더하면 전체와 같다', async () => {
        await getHub().sql`
            INSERT INTO messages (id, userId, body, replyToId, retweetOfId, created_at, updated_at)
            VALUES ('compare-message-5', 'compare-user-admin', '둘 다', 'compare-message-1', 'compare-message-2', '2026-03-06', '2026-03-06')`
        const count = async (query: string) => (await search(`?deleted=include&${query}`)).ids
        expect([await count('kind=post'), await count('kind=reply'), await count('kind=retweet')]).toEqual([['4', '1'], ['5', '2'], ['3']])
        expect((await count('')).length).toBe(5)
    })

    test('틀린 조건을 거절한다', async () => {
        for (const [query, field] of [
            ['deleted=yes', { path: 'deleted', reason: 'invalid_value' }],
            ['kind=quote', { path: 'kind', reason: 'invalid_value' }],
            ['limit=201', { path: 'limit', reason: 'out_of_range', limit: 200 }],
            ['page=0', { path: 'page', reason: 'out_of_range', limit: 1 }],
        ] as const)
            expect(await asEditor('GET', `/admin/messages?${query}`)).toMatchObject({ status: 400, fields: [field] })
    })

    test('상세에 그림, 반응, 원글이 있다', async () => {
        const first = (await asEditor<Detail>('GET', '/admin/messages/compare-message-1')).data
        expect(first).toMatchObject({ original: null, images: [], likeCount: 2 })
        expect(first.likes).toEqual([
            { userId: 'compare-user-other', userName: 'Other "User" & <b>', userEmail: 'other@example.test', createdAt: '2026-03-07T00:00:00.000Z' },
            { userId: 'compare-user-normal', userName: '일반 사용자', userEmail: 'user@example.test', createdAt: '2026-03-06T00:00:00.000Z' },
        ])
        expect(first.bookmarks.map(({ userId }) => userId)).toEqual(['compare-user-other'])
        const reply = (await asEditor<Detail>('GET', '/admin/messages/compare-message-2')).data
        expect(reply.images.map(({ id }) => id.slice(0, 1))).toEqual(['4', '3'])
        expect(reply.original).toEqual({
            id: 'compare-message-1',
            userId: 'compare-user-admin',
            userName: '관리자',
            body: '첫 메시지',
            createdAt: '2026-03-01T00:00:00.000Z',
            deletedAt: null,
        } as Detail['original'])
        const retweet = (await asEditor<Detail>('GET', '/admin/messages/compare-message-3')).data
        expect([retweet.original?.id, retweet.deletedAt]).toEqual(['compare-message-1', '2026-03-04T00:00:00.000Z'])
        expect(await asEditor('GET', '/admin/messages/none')).toMatchObject({ status: 404, code: 'NOT_FOUND' })
    })

    test('반응은 최근 100개까지 준다', async () => {
        const ids = Array.from({ length: MAX_REACTIONS + 1 }, (_, index) => `fan-${String(index).padStart(3, '0')}`)
        await getHub().sql`INSERT INTO user ${getHub().sql(ids.map((id) => ({ id, name: id, email: `${id}@example.test` })))}`
        for (const table of ['message_likes', 'message_bookmarks'])
            await getHub().sql.unsafe(
                `INSERT INTO ${table} (messageId, userId, created_at)
                 SELECT 'compare-message-4', id, TIMESTAMPADD(SECOND, CAST(SUBSTRING(id, 5) AS SIGNED), '2026-04-01') FROM user WHERE id LIKE 'fan-%'`,
            )
        const { data } = await asEditor<Detail>('GET', '/admin/messages/compare-message-4')
        expect([data.likeCount, data.likes.length, data.bookmarks.length]).toEqual([MAX_REACTIONS + 1, MAX_REACTIONS, MAX_REACTIONS])
        expect([data.likes[0]?.userId, data.likes.at(-1)?.userId]).toEqual(['fan-100', 'fan-001'])
    })

    test('지우고 되돌린다', async () => {
        const id = 'compare-message-1'
        const isPublic = async () => (await send<Timeline>('GET', '/messages')).data.content.some((message) => message.id === id)
        expect(await isPublic()).toBe(true)
        const deleted = await asEditor<{ id: string; deletedAt: string }>('DELETE', `/admin/messages/${id}`)
        expect(deleted).toMatchObject({ status: 200, data: { id } })
        const reply = (await asEditor<Detail>('GET', '/admin/messages/compare-message-2')).data
        expect([await isPublic(), reply.original?.deletedAt]).toEqual([false, deleted.data.deletedAt])
        expect(await asEditor('DELETE', `/admin/messages/${id}`)).toMatchObject({ status: 404, code: 'NOT_FOUND' })
        for (let index = 0; index < 2; index += 1)
            expect((await asEditor('POST', `/admin/messages/${id}/restore`)).data).toEqual({ id, deletedAt: null })
        expect(await isPublic()).toBe(true)
        expect(await asEditor('POST', '/admin/messages/none/restore')).toMatchObject({ status: 404, code: 'NOT_FOUND' })
        expect((await asEditor('DELETE', '/admin/messages/none')).status).toBe(404)
    })

    test('원글이 완전히 지워진 답글도 열린다', async () => {
        await getHub().sql`DELETE FROM messages WHERE id = 'compare-message-1'`
        const { status, data } = await asEditor<Detail & { replyToId: string }>('GET', '/admin/messages/compare-message-2')
        expect([status, data.original, data.replyToId]).toEqual([200, null, 'compare-message-1'])
    })
})

describe('공개 목록', () => {
    const getHub = useHub()
    const { send } = createBlogClient(getHub)
    const read = async (query = '') => (await send<Timeline>('GET', `/messages${query}`)).data
    const add = async (id: string, createdAt: string, userId = 'compare-user-editor') => {
        await getHub()
            .sql`INSERT INTO messages (id, userId, body, created_at, updated_at) VALUES (${id}, ${userId}, ${id}, ${createdAt}, ${createdAt})`
    }
    const walk = async (limit: number, between: () => Promise<void> = async () => undefined) => {
        const ids: string[] = []
        let cursor: string | null = null
        do {
            const page: Timeline = await read(`?limit=${limit}${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ''}`)
            ids.push(...page.content.map(({ id }) => id))
            cursor = page.nextCursor
            if (cursor && ids.length === limit) await between()
        } while (cursor)
        return ids
    }

    test('쓸 권한이 있는 사람의 지우지 않은 메시지만, 사용자별 목록과 같은 모양으로 준다', async () => {
        const { content, nextCursor, totalElements } = await read()
        const known = await send<{ content: Message[] }>('GET', '/messages/user/compare-user-admin')
        expect(content).toEqual(known.data.content)
        expect([nextCursor, totalElements]).toEqual([null, 2])
        await getHub().sql`UPDATE user SET role = 'user,editor' WHERE id = 'compare-user-normal'`
        expect((await read()).content[0]?.id).toBe('compare-message-4')
        await getHub().sql`UPDATE user SET role = 'user,operator' WHERE id = 'compare-user-normal'`
        expect((await read()).totalElements).toBe(2)
    })

    test('같은 초의 메시지도 순서가 고정되고 겹치거나 빠지지 않는다', async () => {
        for (const id of ['c', 'a', 'e', 'b', 'd']) await add(id, '2026-05-01 00:00:00')
        const expected = ['e', 'd', 'c', 'b', 'a', 'compare-message-2', 'compare-message-1']
        for (const limit of [1, 2, 3, 7, 100]) expect(await walk(limit)).toEqual(expected)
        expect(await read('?limit=2')).toMatchObject({ totalElements: 7 })
    })

    test('읽는 중에 생기거나 지워져도 겹치거나 빠지지 않는다', async () => {
        const ids = await walk(2, async () => {
            await add('new', '2026-06-01 00:00:00')
            await getHub().sql`UPDATE messages SET deleted_at = NOW() WHERE id IN ('d', 'b')`
        })
        expect(ids).toEqual(['e', 'd', 'c', 'a', 'compare-message-2', 'compare-message-1'])
    })

    test('DB 가 비교할 수 없는 해의 자리를 거절한다', async () => {
        const readFrom = async (createdAt: string | number) =>
            send('GET', `/messages?cursor=${Buffer.from(JSON.stringify([createdAt, 'zzz'])).toString('base64url')}`)
        for (const createdAt of ['-0001-01-01', '+10000-01-01T00:00:00', '+262142-12-31', 253402300800000, -62167219200001])
            expect(await readFrom(createdAt)).toMatchObject({ status: 400, fields: [{ path: 'cursor', reason: 'invalid_format' }] })
        for (const createdAt of ['0000-01-01', '9999-12-31T23:59:59.999Z', 253402300799999, -62167219200000])
            expect((await readFrom(createdAt)).status).toBe(200)
    })

    test('깨진 자리와 틀린 개수를 거절한다', async () => {
        const { nextCursor } = await read('?limit=1')
        for (const [query, field] of [
            ['cursor=abc', { path: 'cursor', reason: 'invalid_format' }],
            [`cursor=${nextCursor?.slice(1)}`, { path: 'cursor', reason: 'invalid_format' }],
            ['limit=0', { path: 'limit', reason: 'out_of_range', limit: 1 }],
            ['limit=101', { path: 'limit', reason: 'out_of_range', limit: 100 }],
        ] as const)
            expect(await send('GET', `/messages?${query}`)).toMatchObject({ status: 400, fields: [field] })
    })

    test.each(['utf8mb4_unicode_ci', 'utf8mb4_bin', 'utf8mb3_general_ci'])('역할의 조합 규칙이 %s 인 DB 에서도 같다', async (collation) => {
        const { content, totalElements } = await read()
        await getHub().sql.unsafe(`ALTER TABLE user MODIFY role text CHARACTER SET ${collation.split('_')[0]} COLLATE ${collation}`)
        const changed = await send<Timeline>('GET', '/messages')
        expect([changed.status, changed.data]).toEqual([200, { content, nextCursor: null, totalElements }])
        expect(totalElements).toBeGreaterThan(0)
    })
})

describe('두 번 만들지 않기', () => {
    const getHub = useHub()
    const { asEditor, asAdmin } = createBlogClient(getHub)
    const readRows = async (id: string) => {
        const { sql } = getHub()
        const [messages, images] = [
            await sql`SELECT body, deleted_at FROM messages WHERE id = ${id}`,
            await sql`SELECT imageId FROM message_images WHERE messageId = ${id} ORDER BY \`order\``,
        ]
        return { messages: [...messages], images: images.map(({ imageId }: { imageId: string }) => imageId) }
    }

    test('같은 번호로 다시 보내면 처음 것을 그대로 둔다', async () => {
        const id = crypto.randomUUID()
        for (const body of ['처음', '다시'])
            expect(await asEditor('POST', '/messages', { id, body, imageIds: IMAGES })).toMatchObject({ status: 200, data: { id } })
        expect(await readRows(id)).toEqual({ messages: [{ body: '처음', deleted_at: null }], images: IMAGES })
        expect((await asEditor('POST', '/messages', { id: id.toUpperCase(), body: '대문자' })).data).toEqual({ id })
    })

    test('동시에 보내도 메시지와 그림이 하나씩이다', async () => {
        const id = crypto.randomUUID()
        const send = async () => asEditor('POST', '/messages', { id, body: '동시에', imageIds: IMAGES })
        const answers = await Promise.all(Array.from({ length: 4 }, send))
        expect(answers.map(({ status, data }) => [status, data])).toEqual(Array.from({ length: 4 }, () => [200, { id }]))
        expect(await readRows(id)).toMatchObject({ messages: [{ body: '동시에' }], images: IMAGES })
    })

    test('남의 번호는 400 이고, 지운 메시지는 되돌리지 않는다', async () => {
        const id = crypto.randomUUID()
        await asEditor('POST', '/messages', { id, body: '편집자' })
        expect(await asAdmin('POST', '/messages', { id, body: '관리자' })).toMatchObject({
            status: 400,
            fields: [{ path: 'id', reason: 'invalid_value' }],
        })
        await asEditor('DELETE', `/messages/${id}`)
        expect(await asEditor('POST', '/messages', { id, body: '되살리기', imageIds: IMAGES })).toMatchObject({ status: 200, data: { id } })
        const { messages, images } = await readRows(id)
        expect([messages[0]?.body, messages[0]?.deleted_at === null, images]).toEqual(['편집자', false, []])
    })

    test('번호가 없으면 전처럼 매번 새로 만들고, 틀린 번호는 400 이다', async () => {
        const [first, second] = [await asEditor('POST', '/messages', { body: '같은 글' }), await asEditor('POST', '/messages', { body: '같은 글' })]
        expect(first.status).toBe(200)
        expect(first.data).not.toEqual(second.data)
        expect(await asEditor('POST', '/messages', { id: 'compare-message-1', body: '글' })).toMatchObject({
            status: 400,
            fields: [{ path: 'id' }],
        })
    })
})

const PURGE = '/lifecycle/purge-messages'
const SECRET = { headers: { authorization: `Bearer ${CRON_SECRET}` } }

const usePurge = (options?: Parameters<typeof useHub>[0]) => {
    const getHub = useHub(options)
    const { send } = createBlogClient(getHub)
    /** Adds a message that was deleted some time ago, with images of its own. */
    const add = async (id: string, age: string, images: string[] = []) => {
        const { sql } = getHub()
        await sql.unsafe(
            `INSERT INTO messages (id, userId, body, created_at, updated_at, deleted_at)
             VALUES ('${id}', 'compare-user-admin', '글', '2026-01-01', '2026-01-01', UTC_TIMESTAMP() - INTERVAL ${age})`,
        )
        for (const image of images) {
            await sql`
                INSERT IGNORE INTO image_assets (id, r2_key, bucket, mime_type, size_bytes, created_at, updated_at)
                VALUES (${image}, ${`${image}.webp`}, 'compare-bucket', 'image/webp', 1, NOW(), NOW())`
            await sql`INSERT INTO message_images (messageId, imageId, created_at) VALUES (${id}, ${image}, NOW())`
        }
    }
    const readIds = async (table: 'messages' | 'image_assets') => {
        const rows: { id: string }[] = await getHub().sql.unsafe(`SELECT id FROM ${table} WHERE id LIKE 'old%' ORDER BY id`)
        return rows.map(({ id }) => id)
    }
    return { getHub, send, add, readIds, purge: async (method = 'POST') => send(method, PURGE, SECRET) }
}

describe('영구 삭제', () => {
    const { getHub, send, add, readIds, purge } = usePurge()

    test('비밀 값이 없으면 401 이다', async () => {
        await add('old-guarded', '31 DAY')
        for (const options of [{}, { actor: 'admin' as const }, { headers: { authorization: 'Bearer nope' } }])
            for (const method of ['GET', 'POST']) expect((await send(method, PURGE, options)).status).toBe(401)
        expect(await readIds('messages')).toEqual(['old-guarded'])
        expect(await purge('GET')).toMatchObject({ status: 200, data: { messagesDeleted: 2, imagesDeleted: 0 } })
        expect(await readIds('messages')).toEqual([])
    })

    test('기한이 지난 것만 지우고, 다른 곳에서 쓰는 그림은 남긴다', async () => {
        await add('old-29', '29 DAY', ['old-image-29'])
        await add('old-31', '31 DAY', ['old-image-31', 'old-image-post', 'old-image-draft', 'old-image-shared', 'old-image-29'])
        await add('old-32', '32 DAY', ['old-image-31'])
        await add('old-restored', '31 DAY', ['old-image-restored', 'old-image-shared'])
        await getHub().sql`UPDATE messages SET deleted_at = NULL WHERE id = 'old-restored'`
        await getHub().sql`UPDATE posts SET description = '![](https://img.test/old-image-post.webp)' WHERE postId = 1`
        await getHub().sql`UPDATE post_drafts SET description = '![](https://img.test/old-image-draft.webp)' WHERE post_id = 2`
        getHub().takeUpstreamRequests()

        expect(await purge()).toMatchObject({ status: 200, data: { messagesDeleted: 2, imagesDeleted: 1 } })
        expect(await readIds('messages')).toEqual(['old-29', 'old-restored'])
        expect(await readIds('image_assets')).toEqual(['old-image-29', 'old-image-draft', 'old-image-post', 'old-image-restored', 'old-image-shared'])
        expect(getHub().takeUpstreamRequests()).toEqual(['DELETE /r2/compare-bucket/old-image-31.webp'])
        expect((await purge()).data).toEqual({ messagesDeleted: 0, imagesDeleted: 0 })
    })

    test('글의 주소에 인코딩되어 들어간 키의 그림도 남긴다', async () => {
        const { sql } = getHub()
        await add('old-escaped', '31 DAY', ['old-image-escaped', 'old-image-unused'])
        await sql`UPDATE image_assets SET r2_key = 'old/내 사진.webp' WHERE id = 'old-image-escaped'`
        await sql`UPDATE image_assets SET r2_key = 'old/내 그림.webp' WHERE id = 'old-image-unused'`
        await sql`UPDATE posts SET description = ${`![](${encodeURI('https://img.test/old/내 사진.webp')})`} WHERE postId = 6`
        getHub().takeUpstreamRequests()
        expect((await purge()).data).toEqual({ messagesDeleted: 1, imagesDeleted: 1 })
        expect(await readIds('image_assets')).toContain('old-image-escaped')
        expect(getHub().takeUpstreamRequests()).toEqual([`DELETE /r2/compare-bucket/${encodeURI('old/내 그림.webp')}`])
    })

    test('기한의 바로 앞과 뒤', async () => {
        await add('old-before', '30 DAY - INTERVAL 1 MINUTE')
        await add('old-after', '30 DAY')
        await getHub().sql`UPDATE messages SET deleted_at = deleted_at - INTERVAL 1 MINUTE WHERE id = 'old-after'`
        await getHub().sql`UPDATE messages SET deleted_at = deleted_at + INTERVAL 2 MINUTE WHERE id = 'old-before'`
        expect((await purge()).data).toEqual({ messagesDeleted: 1, imagesDeleted: 0 })
        expect(await readIds('messages')).toContain('old-before')
    })
})

describe('영구 삭제에서 저장소가 실패할 때', () => {
    const { getHub, add, readIds, purge } = usePurge({ upstream: [{ match: /^DELETE \/r2\/.*stuck/, status: 500, body: '' }] })

    test('지우지 못한 그림의 행만 남기고 나머지를 이어서 지운다', async () => {
        await add('old-31', '31 DAY', ['old-a-stuck', 'old-b'])
        expect(await purge()).toMatchObject({ status: 200, data: { messagesDeleted: 2, imagesDeleted: 1 } })
        expect([await readIds('messages'), await readIds('image_assets')]).toEqual([[], ['old-a-stuck']])
        expect(getHub().takeUpstreamRequests().toSorted()).toEqual([
            'DELETE /r2/compare-bucket/old-a-stuck.webp',
            'DELETE /r2/compare-bucket/old-b.webp',
        ])
    })
})
