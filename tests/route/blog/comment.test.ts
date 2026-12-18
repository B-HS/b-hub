import { describe, expect, test, mock } from 'bun:test'
import { Hono } from 'hono'
import { createCommentRoute } from '../../../route/blog/comment'

const createMockDeps = () => ({
    commentService: {
        listByPostId: mock(() =>
            Promise.resolve([
                {
                    commentId: 1,
                    postId: 1,
                    userId: 'user-1',
                    userName: 'Test',
                    userImage: null,
                    comment: 'Great',
                    updatedAt: new Date(),
                    createdAt: new Date(),
                    isHide: false,
                },
            ]),
        ),
        create: mock(() => Promise.resolve({ success: true as const, commentId: 2 })),
        update: mock(() => Promise.resolve({ success: true as const, postId: 7 })),
        delete: mock(() => Promise.resolve({ success: true as const, postId: 7 })),
        adminDelete: mock(() => Promise.resolve({ commentId: 1, postId: 7 })),
        adminUpdateHide: mock(() => Promise.resolve({ commentId: 1, isHide: true, postId: 7 })),
    },
    getSession: mock(() => Promise.resolve({ user: { id: 'user-1', role: 'user' } })),
})

const createApp = (deps = createMockDeps()) => {
    const app = new Hono()
    app.route('/blog/comments', createCommentRoute(deps))
    return { app, deps }
}

describe('GET /blog/comments', () => {
    test('댓글 목록을 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/comments?postId=1')
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data.comments).toHaveLength(1)
    })

    test('postId 없으면 에러를 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/comments')
        expect(res.status).not.toBe(200)
    })

    test('세션이 없으면 손님(null)으로, 있으면 userId · admin 여부를 서비스에 넘긴다', async () => {
        const guest = createMockDeps()
        guest.getSession = mock(() => Promise.resolve(null))
        const admin = createMockDeps()
        admin.getSession = mock(() => Promise.resolve({ user: { id: 'admin-1', role: 'admin' } }))
        const member = createMockDeps()

        await createApp(guest).app.request('/blog/comments?postId=3')
        await createApp(admin).app.request('/blog/comments?postId=3')
        await createApp(member).app.request('/blog/comments?postId=3')

        expect(guest.commentService.listByPostId).toHaveBeenCalledWith(3, null)
        expect(admin.commentService.listByPostId).toHaveBeenCalledWith(3, { userId: 'admin-1', isAdmin: true })
        expect(member.commentService.listByPostId).toHaveBeenCalledWith(3, { userId: 'user-1', isAdmin: false })
    })

    test('공개가 아닌 글(서비스가 null)이면 404 BLOG_POST_NOT_FOUND 를 반환한다', async () => {
        const deps = createMockDeps()
        deps.commentService.listByPostId = mock(() => Promise.resolve(null)) as never
        const { app } = createApp(deps)

        const res = await app.request('/blog/comments?postId=2')

        expect(res.status).toBe(404)
        const body = await res.json()
        expect(body.error.code).toBe('BLOG_POST_NOT_FOUND')
    })

    test('응답 모양은 { comments } 그대로다', async () => {
        const { app } = createApp()

        const body = await (await app.request('/blog/comments?postId=1')).json()

        expect(Object.keys(body.data)).toEqual(['comments'])
        expect(Object.keys(body.data.comments[0])).toEqual([
            'commentId',
            'postId',
            'userId',
            'userName',
            'userImage',
            'comment',
            'updatedAt',
            'createdAt',
            'isHide',
        ])
    })
})

describe('POST /blog/comments', () => {
    test('인증된 사용자가 댓글을 작성한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/comments', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ postId: 1, comment: 'Nice!' }),
        })
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data.commentId).toBe(2)
    })

    test('작성자 · admin 여부를 서비스에 넘긴다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve({ user: { id: 'admin-1', role: 'admin' } }))
        const { app } = createApp(deps)

        await app.request('/blog/comments', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ postId: 3, comment: 'memo', isHide: true }),
        })

        expect(deps.commentService.create).toHaveBeenCalledWith({ userId: 'admin-1', isAdmin: true }, { postId: 3, comment: 'memo', isHide: true })
    })

    test('인증 없으면 401을 반환한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve(null))
        const { app } = createApp(deps)
        const res = await app.request('/blog/comments', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ postId: 1, comment: 'Hack!' }),
        })
        expect(res.status).toBe(401)
    })

    test('게시글이 없으면 404 BLOG_POST_NOT_FOUND를 반환한다', async () => {
        const deps = createMockDeps()
        deps.commentService.create = mock(() => Promise.resolve({ success: false as const, reason: 'post_not_found' as const })) as never
        const { app } = createApp(deps)
        const res = await app.request('/blog/comments', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ postId: 999, comment: 'Nice!' }),
        })
        expect(res.status).toBe(404)
        const body = await res.json()
        expect(body.error.code).toBe('BLOG_POST_NOT_FOUND')
    })

    test('댓글이 비활성화된 게시글이면 403 FORBIDDEN을 반환한다', async () => {
        const deps = createMockDeps()
        deps.commentService.create = mock(() => Promise.resolve({ success: false as const, reason: 'comment_disabled' as const })) as never
        const { app } = createApp(deps)
        const res = await app.request('/blog/comments', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ postId: 1, comment: 'Nice!' }),
        })
        expect(res.status).toBe(403)
        const body = await res.json()
        expect(body.error.code).toBe('FORBIDDEN')
    })
})

describe('PATCH /blog/comments/:id', () => {
    test('자신의 댓글을 수정한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/comments/1', {
            method: 'PATCH',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ comment: 'Updated' }),
        })
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data).toEqual({ success: true, postId: 7 })
    })

    test('댓글이 없으면 404를 반환한다', async () => {
        const deps = createMockDeps()
        deps.commentService.update = mock(() =>
            Promise.resolve({
                success: false as const,
                reason: 'not_found' as const,
            }),
        )
        const { app } = createApp(deps)
        const res = await app.request('/blog/comments/999', {
            method: 'PATCH',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ comment: 'Updated' }),
        })
        expect(res.status).toBe(404)
    })

    test('다른 사용자의 댓글이면 404를 반환한다', async () => {
        const deps = createMockDeps()
        deps.commentService.update = mock(() =>
            Promise.resolve({
                success: false as const,
                reason: 'not_owner' as const,
            }),
        )
        const { app } = createApp(deps)
        const res = await app.request('/blog/comments/1', {
            method: 'PATCH',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ comment: 'Hack' }),
        })
        expect(res.status).toBe(404)
    })
})

describe('PATCH · DELETE /blog/comments/:id 공개가 아닌 글', () => {
    test('보는 사람(userId · admin 여부)을 서비스에 넘기고 post_not_found 면 댓글 없음 404 로 답한다', async () => {
        const deps = createMockDeps()
        deps.commentService.update = mock(() => Promise.resolve({ success: false as const, reason: 'post_not_found' as const }))
        deps.commentService.delete = mock(() => Promise.resolve({ success: false as const, reason: 'post_not_found' as const }))
        const { app } = createApp(deps)

        const patched = await app.request('/blog/comments/1', {
            method: 'PATCH',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ comment: 'edit' }),
        })
        const deleted = await app.request('/blog/comments/1', { method: 'DELETE' })

        expect(patched.status).toBe(404)
        expect((await patched.json()).error.code).toBe('BLOG_COMMENT_NOT_FOUND')
        expect(deleted.status).toBe(404)
        expect(deps.commentService.update).toHaveBeenCalledWith(1, { userId: 'user-1', isAdmin: false }, { comment: 'edit' })
        expect(deps.commentService.delete).toHaveBeenCalledWith(1, { userId: 'user-1', isAdmin: false })
    })
})

describe('DELETE /blog/comments/:id', () => {
    test('자신의 댓글을 삭제한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/comments/1', { method: 'DELETE' })
        expect(res.status).toBe(200)
    })

    test('인증된 작성자가 삭제하면 성공한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/comments/1', { method: 'DELETE' })
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.success).toBe(true)
        expect(body.data).toEqual({ success: true, postId: 7 })
    })

    test('인증 없이 요청하면 401을 반환한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve(null))
        const { app } = createApp(deps)
        const res = await app.request('/blog/comments/1', { method: 'DELETE' })
        expect(res.status).toBe(401)
    })
})

describe('POST · PATCH /blog/comments 레이트 리밋', () => {
    const createLimitResult = (allowed: boolean) => ({ allowed, limit: 5, remaining: allowed ? 4 : 0, resetAt: Date.now() + 60_000 })

    const createLimitedApp = (allowed: boolean, role = 'user') => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve({ user: { id: 'user-1', role } }))
        const writeCheckLimit = mock((_key: string, _path: string) => createLimitResult(allowed))
        const app = new Hono()
        app.route('/blog/comments', createCommentRoute({ ...deps, writeCheckLimit }))
        return { app, deps, writeCheckLimit }
    }

    const jsonRequest = (method: string, body: Record<string, unknown>) => ({
        method,
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body),
    })

    test('작성은 사용자 id 로 한도를 확인한다', async () => {
        const { app, writeCheckLimit } = createLimitedApp(true)

        const res = await app.request('/blog/comments', jsonRequest('POST', { postId: 1, comment: 'Nice!' }))

        expect(res.status).toBe(200)
        expect(writeCheckLimit).toHaveBeenCalledWith('user-1', 'blog:comment')
    })

    test('작성 한도를 넘으면 429 를 반환하고 저장하지 않는다', async () => {
        const { app, deps } = createLimitedApp(false)

        const res = await app.request('/blog/comments', jsonRequest('POST', { postId: 1, comment: 'Nice!' }))

        expect(res.status).toBe(429)
        expect(deps.commentService.create).not.toHaveBeenCalled()
    })

    test('수정 한도를 넘으면 429 를 반환하고 수정하지 않는다', async () => {
        const { app, deps } = createLimitedApp(false)

        const res = await app.request('/blog/comments/1', jsonRequest('PATCH', { comment: 'Edited' }))

        expect(res.status).toBe(429)
        expect(deps.commentService.update).not.toHaveBeenCalled()
    })

    test('로그인하지 않은 요청은 한도보다 401 이 먼저다', async () => {
        const { app, deps, writeCheckLimit } = createLimitedApp(false)
        deps.getSession.mockImplementation(() => Promise.resolve(null as never))

        const res = await app.request('/blog/comments', jsonRequest('POST', { postId: 1, comment: 'Nice!' }))

        expect(res.status).toBe(401)
        expect(writeCheckLimit).not.toHaveBeenCalled()
    })

    test('admin 은 한도를 확인하지 않는다', async () => {
        const { app, writeCheckLimit } = createLimitedApp(false, 'admin')

        const res = await app.request('/blog/comments', jsonRequest('POST', { postId: 1, comment: 'memo' }))

        expect(res.status).toBe(200)
        expect(writeCheckLimit).not.toHaveBeenCalled()
    })
})
