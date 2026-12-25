import { describe, expect, test } from 'bun:test'
import { createBlogClient } from './blog-client'
import { BLOG_ORIGIN, CONSOLE_ORIGIN, FOREIGN_ORIGIN } from './request'
import { useHub } from './server'

type Comment = {
    commentId: number
    postId: number
    userId: string
    comment: string
    isHide: boolean
    isModerated: boolean
    isSecret?: boolean
    isMasked: boolean
    isAuthor: boolean
    updatedAt: string
    createdAt: string
}
type Item = Omit<Comment, 'isMasked' | 'isAuthor'> & { isSecret: boolean; postTitle: string | null; userName: string; userEmail: string | null }

const MAIL_ORIGIN = 'https://mail.gumyo.net'
const FIRST_TIME = '2026-02-10T00:00:00.000Z'

const useComments = () => {
    const getHub = useHub()
    const client = createBlogClient(getHub)
    const list = async (actor?: 'user' | 'other' | 'admin' | 'editor', postId = 1) => {
        const { data } = await client.send<{ comments: Comment[] }>('GET', `/comments?postId=${postId}`, actor ? { actor } : {})
        return data.comments
    }
    const find = async (commentId: number, actor?: 'user' | 'other' | 'admin' | 'editor') =>
        (await list(actor)).find((comment) => comment.commentId === commentId)
    return { getHub, ...client, list, find }
}

describe('수정 시각', () => {
    const { getHub, asAdmin, asUser } = useComments()
    const edit = async (json: Record<string, unknown>) => {
        await getHub().sql`UPDATE comments SET comment = 'Hello', updated_at = '2026-02-10', isHide = 0 WHERE commentId = 1`
        const { status, data } = await asUser<{ success: boolean; postId: number; comment: Comment }>('PATCH', '/comments/1', json)
        expect([status, data.success, data.postId]).toEqual([200, true, 1])
        return data.comment
    }

    test('본문이 그대로면 시각도 그대로다', async () => {
        expect(await edit({ isHide: true })).toMatchObject({ isHide: true, comment: 'Hello', updatedAt: FIRST_TIME })
        expect(await edit({ comment: 'Hello', isHide: false })).toMatchObject({ isHide: false, updatedAt: FIRST_TIME })
    })

    test.each(['hello', 'Hello ', 'Hellö'])('조금이라도 다르면 시각이 바뀐다: %p', async (comment) => {
        const changed = await edit({ comment })
        expect(changed.comment).toBe(comment)
        expect(changed.updatedAt > FIRST_TIME).toBe(true)
    })

    test('관리자가 숨기거나 보이면 그대로다', async () => {
        for (const isHide of [true, false]) {
            expect((await asAdmin('PATCH', '/admin/comments/3', { isHide })).status).toBe(200)
            const [row]: { updated_at: Date }[] = await getHub().sql`SELECT updated_at FROM comments WHERE commentId = 3`
            expect(row?.updated_at.toISOString()).toBe('2026-02-12T00:00:00.000Z')
        }
    })
})

describe('표시와 작성 결과', () => {
    const { getHub, send, asEditor, asOther, asUser, list } = useComments()

    test('볼 수 없는 사람에게만 가려진다', async () => {
        const read = async (actor?: Parameters<typeof list>[0]) =>
            (await list(actor)).map(({ commentId, comment, isHide, isMasked }) => [commentId, comment, isHide, isMasked])
        const open = [1, '좋은 글이네요', false, false]
        expect(await read()).toEqual([[2, '', true, true], open])
        expect(await read('user')).toEqual([[2, '', true, true], open])
        for (const actor of ['other', 'admin', 'editor'] as const) expect(await read(actor)).toEqual([[2, '비밀 댓글', true, false], open])
    })

    test('비밀 설정은 작성자와 관리자에게만 알린다', async () => {
        const read = async (actor?: Parameters<typeof list>[0]) => (await list(actor)).map(({ isSecret }) => isSecret)
        expect(await read()).toEqual([undefined, undefined])
        expect(await read('user')).toEqual([undefined, false])
        expect(await read('other')).toEqual([true, undefined])
        for (const actor of ['admin', 'editor'] as const) expect(await read(actor)).toEqual([true, false])
        const elsewhere = await send<{ comments: Comment[] }>('GET', '/comments?postId=1', { actor: 'admin', origin: MAIL_ORIGIN })
        expect(elsewhere.data.comments.map(({ isSecret }) => isSecret)).toEqual([undefined, undefined])
    })

    test('작성한 댓글을 목록과 같은 모양으로 준다', async () => {
        const created = await asEditor<{ commentId: number; comment: Comment; commentCount: number }>('POST', '/comments', {
            postId: 1,
            comment: '편집자의 답',
            isHide: true,
        })
        expect(created.data).toMatchObject({ commentCount: 3, comment: { commentId: created.data.commentId, isMasked: false, isHide: true } })
        expect((await list('editor'))[0]).toEqual(created.data.comment)
        const post = await send<{ post: { commentCount: number } }>('GET', '/posts/1')
        expect(post.data.post.commentCount).toBe(3)
        const changed = await asEditor<{ comment: Comment }>('PATCH', `/comments/${created.data.commentId}`, { comment: '고친 답', isHide: false })
        expect((await list('editor'))[0]).toEqual(changed.data.comment)
        expect(changed.data.comment).toMatchObject({ comment: '고친 답', isHide: false, isSecret: false })
        expect((await list())[0]).toMatchObject({ comment: '고친 답', isMasked: false })
    })

    test('글을 쓰는 사람의 댓글인지 역할을 밝히지 않고 알린다', async () => {
        const written = await asOther<{ comment: Comment }>('POST', '/comments', { postId: 1, comment: '방문자' })
        expect(written.data.comment.isAuthor).toBe(false)
        const { data, text } = await send<{ comments: Comment[] }>('GET', '/comments?postId=1')
        const authors = data.comments.map(({ userId, isAuthor }) => [userId, isAuthor])
        expect(authors).toContainEqual(['compare-user-editor', true])
        expect(authors).toContainEqual(['compare-user-normal', false])
        expect(text).not.toContain('role')
        await getHub().sql`UPDATE user SET role = 'user,admin' WHERE id = 'compare-user-normal'`
        expect((await list()).find(({ userId }) => userId === 'compare-user-normal')?.isAuthor).toBe(true)
        await getHub().sql`UPDATE user SET role = 'user' WHERE id = 'compare-user-normal'`
    })

    test('쓴 사람이 없는 댓글도 나온다', async () => {
        await getHub().sql.begin(async (other) => {
            await other`SET FOREIGN_KEY_CHECKS = 0`
            await other`UPDATE comments SET userId = 'gone' WHERE commentId = 1`
            await other`SET FOREIGN_KEY_CHECKS = 1`
        })
        const found = (await list()).find(({ commentId }) => commentId === 1)
        expect(found).toMatchObject({ userId: 'gone', userName: '', userImage: null, isAuthor: false, isMasked: false })
    })

    test('지운 결과와 남의 댓글의 응답은 그대로다', async () => {
        expect(await asUser('PATCH', '/comments/2', { comment: '남의 것' })).toMatchObject({ status: 404, code: 'BLOG_COMMENT_NOT_FOUND' })
        expect((await asOther('DELETE', '/comments/2')).data).toEqual({ success: true, postId: 1 })
    })
})

describe('관리자의 숨김', () => {
    const { getHub, asEditor, asUser, asOther, find } = useComments()
    const moderate = async (id: number, isHide: boolean) => (await asEditor('PATCH', `/admin/comments/${id}`, { isHide })).data
    const readRow = async (id: number) => {
        const [row] = await getHub().sql`SELECT isHide, moderated_at FROM comments WHERE commentId = ${id}`
        return row as { isHide: number; moderated_at: Date | null }
    }

    test('작성자가 비밀 설정을 바꿔도 가려져 있고, 다시 보이면 원래대로다', async () => {
        expect(await moderate(1, true)).toEqual({ commentId: 1, isHide: true, isModerated: true, postId: 1 })
        expect(await find(1)).toMatchObject({ comment: '', isHide: true, isModerated: true, isMasked: true })
        expect(await find(1, 'user')).toMatchObject({ comment: '좋은 글이네요', isHide: true, isModerated: true, isMasked: false })

        const opened = await asUser<{ comment: Comment }>('PATCH', '/comments/1', { isHide: false })
        expect(opened.data.comment).toMatchObject({ isHide: true, isModerated: true })
        expect(await find(1)).toMatchObject({ comment: '', isMasked: true })
        // The form of the blog starts with the switch as the list has it, and sends it back together with the text.
        const edited = await asUser<{ comment: Comment }>('PATCH', '/comments/1', { comment: '고친 댓글', isHide: true })
        expect(edited.data.comment).toMatchObject({ comment: '고친 댓글', isHide: true, isSecret: false })
        expect((await readRow(1)).isHide).toBe(0)

        expect(await moderate(1, false)).toEqual({ commentId: 1, isHide: false, isModerated: false, postId: 1 })
        expect(await find(1)).toMatchObject({ comment: '고친 댓글', isHide: false, isMasked: false })
        expect((await asUser('PATCH', '/comments/1', { isHide: true })).status).toBe(200)
        expect(await find(1)).toMatchObject({ comment: '', isHide: true, isModerated: false })
    })

    test('작성자의 비밀 댓글은 관리자가 다시 보여도 비밀이다', async () => {
        expect(await moderate(2, true)).toMatchObject({ isHide: true, isModerated: true })
        const first = await readRow(2)
        expect(first.isHide).toBe(1)
        await getHub().sql`UPDATE comments SET moderated_at = '2026-03-01' WHERE commentId = 2`
        await moderate(2, true)
        expect((await readRow(2)).moderated_at?.toISOString()).toBe('2026-03-01T00:00:00.000Z')
        expect(await moderate(2, false)).toEqual({ commentId: 2, isHide: true, isModerated: false, postId: 1 })
        expect(await find(2)).toMatchObject({ comment: '', isHide: true, isModerated: false, isMasked: true })
    })

    test('숨긴 동안 비밀로 바꾸면 다시 보여도 비밀이다', async () => {
        await getHub().sql`UPDATE comments SET isHide = 0 WHERE commentId = 1`
        await moderate(1, true)
        expect(await find(1, 'user')).toMatchObject({ isHide: true, isSecret: false })
        const kept = await asUser<{ comment: Comment }>('PATCH', '/comments/1', { isHide: true })
        expect(kept.data.comment).toMatchObject({ isHide: true, isModerated: true, isSecret: true })
        expect(await moderate(1, false)).toMatchObject({ isHide: true, isModerated: false })
        expect(await find(1)).toMatchObject({ comment: '', isHide: true, isMasked: true })
    })

    test('숨긴 동안 비밀을 풀면 다시 보일 때 공개된다', async () => {
        await moderate(2, true)
        await asOther('PATCH', '/comments/2', { isHide: false })
        expect(await find(2)).toMatchObject({ comment: '', isMasked: true })
        await moderate(2, false)
        expect(await find(2)).toMatchObject({ comment: '비밀 댓글', isHide: false, isMasked: false })
    })

    test('없는 댓글은 404 다', async () => {
        expect(await asEditor('PATCH', '/admin/comments/999', { isHide: true })).toMatchObject({ status: 404, code: 'BLOG_COMMENT_NOT_FOUND' })
        expect(await asEditor('DELETE', '/admin/comments/999')).toMatchObject({ status: 404, code: 'BLOG_COMMENT_NOT_FOUND' })
        expect((await asEditor('DELETE', '/admin/comments/3')).data).toEqual({ commentId: 3, postId: 3 })
    })
})

describe('관리 목록', () => {
    const { getHub, asEditor } = useComments()
    const search = async (query: string) => {
        const { status, data, pagination } = await asEditor<Item[]>('GET', `/admin/comments?${query}`)
        expect(status).toBe(200)
        return { ids: data.map(({ commentId }) => commentId), total: pagination?.total }
    }

    test('쪽 없이 부르면 전과 같은 모양이고, 숨김은 둘을 합친 값이다', async () => {
        await getHub().sql`UPDATE comments SET moderated_at = '2026-03-01' WHERE commentId = 3`
        const { data } = await asEditor<{ comments: Record<string, unknown>[] }>('GET', '/admin/comments')
        expect(data.comments.map(({ commentId, isHide }) => [commentId, isHide])).toEqual([
            [4, false],
            [3, true],
            [2, true],
            [1, false],
        ])
        expect(Object.keys(data.comments[0] ?? {})).toEqual([
            'commentId',
            'postId',
            'postTitle',
            'userId',
            'userName',
            'comment',
            'isHide',
            'createdAt',
        ])
    })

    test('쪽 목록의 항목과 수', async () => {
        const { data, pagination } = await asEditor<Item[]>('GET', '/admin/comments?page=2&limit=3')
        expect(pagination).toEqual({ page: 2, limit: 3, total: 4, totalPages: 2 })
        expect(data).toEqual([
            {
                commentId: 1,
                postId: 1,
                postTitle: '첫 글',
                userId: 'compare-user-normal',
                userName: '일반 사용자',
                userEmail: 'user@example.test',
                comment: '좋은 글이네요',
                isHide: false,
                isModerated: false,
                isSecret: false,
                createdAt: FIRST_TIME,
                updatedAt: FIRST_TIME,
            },
        ])
        const all = await asEditor<Item[]>('GET', '/admin/comments?page=1')
        expect(all.pagination).toMatchObject({ limit: 20, total: 4 })
        expect(all.data.map(({ commentId, isHide, isModerated, isSecret }) => [commentId, isHide, isModerated, isSecret])).toEqual([
            [4, false, false, false],
            [3, true, true, false],
            [2, true, false, true],
            [1, false, false, false],
        ])
        expect(await search('page=9')).toEqual({ ids: [], total: 4 })
    })

    test('조건마다 전체 수가 맞다', async () => {
        await getHub().sql`UPDATE comments SET comment = '100% 동의_합니다' WHERE commentId = 4`
        expect(await search('page=1&q=댓글')).toEqual({ ids: [3, 2], total: 2 })
        expect(await search('page=1&q=%25')).toEqual({ ids: [4], total: 1 })
        expect(await search('page=1&q=_')).toEqual({ ids: [4], total: 1 })
        expect(await search('page=1&postId=1')).toEqual({ ids: [2, 1], total: 2 })
        expect(await search('page=1&userId=compare-user-normal')).toEqual({ ids: [3, 1], total: 2 })
        expect(await search('page=1&isHide=true')).toEqual({ ids: [3, 2], total: 2 })
        expect(await search('page=1&isHide=false')).toEqual({ ids: [4, 1], total: 2 })
        expect(await search('page=1&isHide=true&userId=compare-user-normal&limit=1')).toEqual({ ids: [3], total: 1 })
    })

    test('같은 시각의 댓글이 쪽을 넘기는 사이에 겹치거나 빠지지 않는다', async () => {
        await getHub().sql`UPDATE comments SET created_at = '2026-02-10'`
        const pages = [await search('page=1&limit=2'), await search('page=2&limit=2')]
        expect(pages.flatMap(({ ids }) => ids)).toEqual([4, 3, 2, 1])
    })

    test('글과 작성자가 없는 댓글도 나온다', async () => {
        await getHub().sql.begin(async (other) => {
            await other`SET FOREIGN_KEY_CHECKS = 0`
            await other`UPDATE comments SET userId = 'gone', postId = 999 WHERE commentId = 1`
            await other`SET FOREIGN_KEY_CHECKS = 1`
        })
        const { data } = await asEditor<Item[]>('GET', '/admin/comments?page=1&userId=gone')
        expect(data).toMatchObject([{ commentId: 1, postId: 999, postTitle: null, userName: '', userEmail: null }])
        expect((await asEditor('GET', '/admin/comments')).status).toBe(200)
    })

    test('틀린 조건을 거절하고, 쪽 없는 조건을 말없이 버리지 않는다', async () => {
        for (const [query, field] of [
            ['page=0', { path: 'page', reason: 'out_of_range', limit: 1 }],
            ['page=1&limit=0', { path: 'limit', reason: 'out_of_range', limit: 1 }],
            ['page=1&limit=101', { path: 'limit', reason: 'out_of_range', limit: 100 }],
            ['page=1&isHide=1', { path: 'isHide', reason: 'invalid_format' }],
            ['q=a', { path: 'page', reason: 'required' }],
            ['limit=10', { path: 'page', reason: 'required' }],
        ] as const)
            expect(await asEditor('GET', `/admin/comments?${query}`)).toMatchObject({ status: 400, fields: [field] })
    })
})

describe('다른 사이트에서 쓰는 댓글', () => {
    const { getHub, send } = useComments()
    const write = async (origin: string | undefined, postId: number) =>
        send('POST', '/comments', { actor: 'editor', json: { postId, comment: '댓글' }, ...(origin ? { origin } : {}) })

    test('공개한 글에는 쓰지만 편집자로서 쓰지는 못한다', async () => {
        const before = await getHub().readTables()
        for (const postId of [3, 4, 5]) expect(await write(MAIL_ORIGIN, postId)).toMatchObject({ status: 404, code: 'BLOG_POST_NOT_FOUND' })
        expect((await write(FOREIGN_ORIGIN, 1)).status).toBe(403)
        expect(await getHub().readTables()).toEqual(before)
        const written = await write(MAIL_ORIGIN, 1)
        expect([written.status, (written.data as { comment: Comment }).comment.isAuthor]).toEqual([200, true])
        for (const origin of [BLOG_ORIGIN, CONSOLE_ORIGIN, undefined]) expect((await write(origin, 3)).status).toBe(200)
    })

    test('공개하지 않은 글의 내 댓글도 바꾸거나 지우지 못한다', async () => {
        await getHub().sql`UPDATE comments SET userId = 'compare-user-editor' WHERE commentId = 3`
        const attempt = async (method: string, origin: string) =>
            (await send(method, '/comments/3', { actor: 'editor', origin, ...(method === 'PATCH' ? { json: { comment: '고침' } } : {}) })).status
        expect([await attempt('PATCH', MAIL_ORIGIN), await attempt('DELETE', MAIL_ORIGIN)]).toEqual([404, 404])
        expect([await attempt('PATCH', BLOG_ORIGIN), await attempt('DELETE', BLOG_ORIGIN)]).toEqual([200, 200])
    })

    test('쓰는 한도도 방문자와 같다', async () => {
        const statuses: number[] = []
        for (let index = 0; index < 6; index += 1) statuses.push((await write(MAIL_ORIGIN, 1)).status)
        expect(statuses).toContain(429)
        expect((await write(BLOG_ORIGIN, 1)).status).toBe(200)
    })
})
