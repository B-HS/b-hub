import { describe, expect, test } from 'bun:test'
import { createBlogClient, waitForLocks } from './blog-client'
import { useHub, type Hub } from './server'

type Image = {
    id: string
    r2Key: string
    url: string
    bucket: string
    uploadedBy: { id: string; email: string } | null
    usedBy: { posts: { postId: number; title: string; isDraft: boolean }[]; messageCount: number }
    createdAt: string
}

const IN_POST = '11111111-1111-4111-8111-111111111111'
const IN_POST_WITH_PREFIX = '22222222-2222-4222-8222-222222222222'
const IN_MESSAGE = '33333333-3333-4333-8333-333333333333'
const UNKNOWN = '99999999-9999-4999-8999-999999999999'
const PIXEL = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64')

const addImage = async ({ sql }: Hub, id: string, key = `${id}.webp`) => {
    await sql`
        INSERT INTO image_assets (id, r2_key, bucket, mime_type, size_bytes, uploaded_by, created_at, updated_at)
        VALUES (${id}, ${key}, 'compare-bucket', 'image/webp', 10, 'compare-user-editor', '2026-03-01', '2026-03-01')`
    return id
}

const useImages = (options?: Parameters<typeof useHub>[0]) => {
    const getHub = useHub(options)
    const { asEditor } = createBlogClient(getHub)
    const list = async (query = '') => {
        const { status, data, pagination } = await asEditor<Image[]>('GET', `/admin/images${query}`)
        expect(status).toBe(200)
        return { images: data, ids: data.map(({ id }) => id), pagination }
    }
    const remove = async (id: string, query = '') => asEditor<{ id: string }>('DELETE', `/admin/images/${id}${query}`)
    const find = async (id: string) => (await list('?limit=100')).images.find((image) => image.id === id)
    return { getHub, asEditor, list, remove, find }
}

describe('이미지 목록', () => {
    const { getHub, asEditor, list, find } = useImages()

    test('항목과 사용처', async () => {
        const { images, pagination } = await list()
        expect(pagination).toEqual({ page: 1, limit: 20, total: 4, totalPages: 1 })
        expect(images.map(({ usedBy }) => usedBy)).toEqual([
            { posts: [], messageCount: 1 },
            { posts: [], messageCount: 1 },
            { posts: [{ postId: 6, title: '100% 완성_글', isDraft: false }], messageCount: 0 },
            { posts: [{ postId: 6, title: '100% 완성_글', isDraft: false }], messageCount: 0 },
        ])
        const { data } = await asEditor<{ images: Record<string, unknown>[] }>('GET', '/images')
        const known = data.images.find(({ id }) => id === IN_POST)
        expect(images.at(-1)).toEqual({
            ...(known as Image),
            bucket: 'compare-bucket',
            uploadedBy: { id: 'compare-user-admin', email: 'admin@example.test' },
            usedBy: { posts: [{ postId: 6, title: '100% 완성_글', isDraft: false }], messageCount: 0 },
        })
        expect(images.find(({ id }) => id === IN_MESSAGE)?.uploadedBy).toBeNull()
    })

    test('작업본에만 있으면 그렇다고 알린다', async () => {
        const id = await addImage(getHub(), '55555555-5555-4555-8555-555555555551')
        await getHub()
            .sql`UPDATE post_drafts SET description = ${`![](https://img.test/${id}.webp) ![](https://img.test/${IN_POST}.webp)`} WHERE post_id IN (2, 6)`
        expect((await find(id))?.usedBy.posts).toEqual([
            { postId: 6, title: '100% 완성_글', isDraft: true },
            { postId: 2, title: '공지 "따옴표" & <태그>', isDraft: true },
        ])
        expect((await find(IN_POST))?.usedBy.posts.map(({ postId, isDraft }) => [postId, isDraft])).toEqual([
            [6, false],
            [2, true],
        ])
    })

    test('지운 메시지에 붙은 그림도 되돌릴 수 있으므로 쓰는 것으로 센다', async () => {
        await getHub().sql`UPDATE messages SET deleted_at = NOW() WHERE id = 'compare-message-2'`
        expect((await find(IN_MESSAGE))?.usedBy.messageCount).toBe(1)
        expect((await list('?usage=message')).ids).toContain(IN_MESSAGE)
        await getHub().sql`UPDATE messages SET deleted_at = NULL WHERE id = 'compare-message-2'`
    })

    test('쓰임으로 거를 때도 쪽수가 맞다', async () => {
        const unused = await Promise.all([1, 2, 3].map(async (index) => addImage(getHub(), `66666666-6666-4666-8666-66666666666${index}`)))
        const pages = [await list('?usage=unused&limit=2'), await list('?usage=unused&limit=2&page=2')]
        expect(pages.map(({ pagination }) => pagination)).toEqual([
            { page: 1, limit: 2, total: 3, totalPages: 2 },
            { page: 2, limit: 2, total: 3, totalPages: 2 },
        ])
        expect(pages.flatMap(({ ids }) => ids)).toEqual(unused.toReversed())
        const [all, post, message] = [await list('?usage=all'), await list('?usage=post'), await list('?usage=message')]
        expect(post.ids).toEqual(expect.arrayContaining([IN_POST, IN_POST_WITH_PREFIX]))
        expect(message.pagination?.total).toBe(2)
        expect((post.pagination?.total ?? 0) + (message.pagination?.total ?? 0) + 3).toBe(all.pagination?.total ?? 0)
    })

    test('키에 있는 특수 문자와 대소문자를 그대로 찾는다', async () => {
        const wildcard = await addImage(getHub(), 'old-1', 'old/a_b%.webp')
        const upper = await addImage(getHub(), 'old-2', 'old/ABC.webp')
        await getHub().sql`UPDATE posts SET description = '![](https://img.test/old/aXb1.webp) ![](https://img.test/old/abc.webp)' WHERE postId = 1`
        expect([(await find(wildcard))?.usedBy.posts, (await find(upper))?.usedBy.posts]).toEqual([[], []])
        const byKey = await list('?q=a_b%25')
        expect(byKey.images.map(({ id, usedBy }) => [id, usedBy.posts])).toEqual([[wildcard, []]])
        await getHub().sql`UPDATE posts SET description = '<img src="https://img.test/old/a_b%.webp">' WHERE postId = 1`
        expect((await list('?q=a_b%25')).images[0]?.usedBy.posts).toEqual([{ postId: 1, title: '첫 글', isDraft: false }])
    })

    test('글의 주소에 인코딩되어 들어간 키도 찾는다', async () => {
        const keys = ['old/my photo.webp', 'old/사진 (1).webp', 'old/100%.webp', 'old/다른 사진.webp']
        const ids = await Promise.all(keys.map(async (key, index) => addImage(getHub(), `escaped-${index}`, key)))
        const [photo, korean, percent] = keys.map((key) => `![](https://img.test/${encodeURI(key)})`)
        await getHub().sql`UPDATE posts SET description = ${`${photo} ${keys[0]} ${percent}`} WHERE postId = 1`
        await getHub().sql`UPDATE post_drafts SET description = ${`${korean} ${photo}`} WHERE post_id = 2`
        const post = { postId: 1, title: '첫 글', isDraft: false }
        const draft = { postId: 2, title: '공지 "따옴표" & <태그>', isDraft: true }
        const uses = await Promise.all(ids.map(async (id) => (await find(id))?.usedBy.posts))
        expect(uses).toEqual([[draft, post], [draft], [post], []])

        const search = async (usage: string) => (await list(`?usage=${usage}&q=old/&limit=100`)).ids.filter((id) => id.startsWith('escaped'))
        expect((await search('post')).toSorted()).toEqual(ids.slice(0, 3))
        expect(await search('unused')).toEqual(ids.slice(3))
    })

    test('틀린 조건을 거절한다', async () => {
        for (const [query, field] of [
            ['usage=none', { path: 'usage', reason: 'invalid_value' }],
            ['limit=101', { path: 'limit', reason: 'out_of_range', limit: 100 }],
            ['page=0', { path: 'page', reason: 'out_of_range', limit: 1 }],
        ] as const)
            expect(await asEditor('GET', `/admin/images?${query}`)).toMatchObject({ status: 400, fields: [field] })
        expect((await list('?page=99')).images).toEqual([])
    })
})

describe('이미지 한 건', () => {
    const { getHub, asEditor } = useImages()

    test('목록의 항목과 같고, 메시지에 붙은 그림도 준다', async () => {
        const { data } = await asEditor<{ images: { id: string }[] }>('GET', '/images')
        expect((await asEditor('GET', `/images/${IN_POST}`)).data).toEqual(data.images.find(({ id }) => id === IN_POST))
        expect((await asEditor('GET', `/images/${IN_MESSAGE}`)).data).toMatchObject({ id: IN_MESSAGE, r2Key: 'messages/33333333.webp', width: 100 })
        expect(await asEditor('GET', `/images/${UNKNOWN}`)).toMatchObject({ status: 404, code: 'NOT_FOUND' })
    })

    test('방금 올린 그림을 읽는다', async () => {
        const { data } = await asEditor<{ assetId: string; s3Key: string; uploadToken: string }>('POST', '/images/prepare')
        const { assetId, s3Key, uploadToken } = data
        expect((await asEditor('GET', `/images/${assetId}`)).status).toBe(404)
        const form = new FormData()
        for (const [name, value] of Object.entries({ assetId, s3Key, uploadToken })) form.append(name, value)
        form.append('file', new File([PIXEL], 'a.png', { type: 'image/png' }))
        expect((await fetch(`${getHub().baseUrl}/upload?kind=picture`, { method: 'POST', body: form })).status).toBe(200)
        expect((await asEditor('GET', `/images/${assetId}`)).data).toMatchObject({ id: assetId, mimeType: 'image/webp', width: 1, height: 1 })
    })
})

describe('이미지 삭제', () => {
    const { getHub, asEditor, remove } = useImages()

    test('쓰는 곳이 있으면 거절하고, 강제로만 지운다', async () => {
        const draftOnly = await addImage(getHub(), '55555555-5555-4555-8555-555555555552')
        await getHub().sql`UPDATE post_drafts SET description = ${`![](/${draftOnly}.webp)`} WHERE post_id = 2`
        const before = await getHub().readTables()
        for (const id of [IN_POST, IN_POST_WITH_PREFIX, IN_MESSAGE, draftOnly])
            expect(await remove(id)).toMatchObject({ status: 409, code: 'BLOG_IMAGE_IN_USE' })
        expect((await remove(IN_POST, '?force=false')).status).toBe(409)
        expect(await remove(IN_POST, '?force=yes')).toMatchObject({ status: 400, fields: [{ path: 'force', reason: 'invalid_format' }] })
        expect(getHub().takeUpstreamRequests()).toEqual([])
        expect(await getHub().readTables()).toEqual(before)

        expect(await remove(IN_POST, '?force=true')).toMatchObject({ status: 200, data: { id: IN_POST } })
        expect(getHub().takeUpstreamRequests()).toEqual([`DELETE /r2/compare-bucket/${IN_POST}.webp`])
        expect(await remove(IN_POST, '?force=true')).toMatchObject({ status: 404, code: 'NOT_FOUND' })
    })

    test('인코딩된 주소로만 쓰는 그림도 거절한다', async () => {
        const id = await addImage(getHub(), 'old-4', 'old/내 사진.webp')
        await getHub().sql`UPDATE posts SET description = '![](https://img.test/old/%EB%82%B4%20%EC%82%AC%EC%A7%84.webp)' WHERE postId = 3`
        expect(await remove(id)).toMatchObject({ status: 409, code: 'BLOG_IMAGE_IN_USE' })
        expect(getHub().takeUpstreamRequests()).toEqual([])
    })

    test('쓰지 않는 예전 키의 그림을 지운다', async () => {
        const id = await addImage(getHub(), 'old-3', 'elsewhere/old name.webp')
        expect((await remove(id)).status).toBe(200)
        expect(getHub().takeUpstreamRequests()).toEqual(['DELETE /r2/compare-bucket/elsewhere/old%20name.webp'])
        expect((await asEditor('GET', `/images/${id}`)).status).toBe(404)
    })

    test('메시지에 붙이는 중인 그림은 기다렸다가 거절한다', async () => {
        const id = await addImage(getHub(), '55555555-5555-4555-8555-555555555553')
        const { answer } = await getHub().sql.begin(async (other) => {
            await other`INSERT INTO message_images (messageId, imageId, created_at) VALUES ('compare-message-1', ${id}, NOW())`
            const answer = remove(id)
            await waitForLocks(getHub())
            return { answer }
        })
        expect(await answer).toMatchObject({ status: 409, code: 'BLOG_IMAGE_IN_USE' })
        expect(getHub().takeUpstreamRequests()).toEqual([])
    })

    test('원본 블로그가 쓰는 삭제는 전처럼 확인하지 않는다', async () => {
        expect((await asEditor('DELETE', `/images/${IN_POST_WITH_PREFIX}`)).status).toBe(200)
        expect((await asEditor('DELETE', `/images/${IN_MESSAGE}`)).status).toBe(403)
    })
})

describe('저장소가 실패할 때', () => {
    const { getHub, remove } = useImages({ upstream: [{ match: /^DELETE \/r2\//, status: 500, body: '' }] })

    test('그림의 행을 남긴다', async () => {
        const id = await addImage(getHub(), '55555555-5555-4555-8555-555555555554')
        const before = await getHub().readTables()
        expect(await remove(id)).toMatchObject({ status: 500, code: 'INTERNAL_ERROR' })
        expect(getHub().takeUpstreamRequests()).toEqual([`DELETE /r2/compare-bucket/${id}.webp`])
        expect(await getHub().readTables()).toEqual(before)
    })
})

describe('저장소에 연결하지 못할 때', () => {
    const { getHub, remove } = useImages({ environment: { R2_END_POINT: 'http://127.0.0.1:9/r2' } })

    // The errors of src/storage.rs still contain the address. The test passes once they no longer do.
    test.todo('서명한 주소를 기록에 남기지 않는다', async () => {
        const id = await addImage(getHub(), '55555555-5555-4555-8555-555555555555')
        expect(await remove(id)).toMatchObject({ status: 500, code: 'INTERNAL_ERROR' })
        const description = await getHub().waitFor(async () => {
            const [row]: { error_description: string }[] = await getHub()
                .sql`SELECT error_description FROM log_events WHERE error_description LIKE 'object storage request failed%'`
            return row?.error_description
        })
        for (const secret of ['X-Amz-', 'compare-r2-id', id]) expect(description).not.toContain(secret)
    })
})
