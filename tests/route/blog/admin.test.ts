import { describe, expect, test, mock } from 'bun:test'
import { Hono } from 'hono'
import { createAdminRoute } from '../../../route/blog/admin'

const mockEditorState = {
    post: {
        postId: 1,
        categoryId: null,
        categoryName: null,
        title: 'Draft',
        description: 'Body',
        updatedAt: new Date(),
        createdAt: new Date(),
        views: 0,
        isPublished: false,
        isHide: false,
        isNotice: false,
        isComment: true,
        tags: [],
        publishedAt: null,
        status: 'draft' as const,
        excerpt: 'Body',
        readingMinutes: 1,
        commentCount: 0,
        hasDraft: false,
        images: [],
    },
    draft: null,
    revision: '2.0',
}

const createMockDeps = () => ({
    postService: {
        list: mock(() => Promise.resolve({ data: [], total: 0, page: 1, limit: 20 })),
        getById: mock(() => Promise.resolve(null)),
        getByIdWithoutView: mock(() => Promise.resolve(null)),
        listFeed: mock(() => Promise.resolve([])),
        countByStatus: mock(() => Promise.resolve({ published: 5, scheduled: 1, draft: 2, hidden: 3, revising: 1 })),
        getEditorState: mock((id: number) => Promise.resolve(id === 1 ? mockEditorState : null)),
        create: mock(() => Promise.resolve({ postId: 1 })),
        update: mock((id: number) => Promise.resolve(id === 1 ? { postId: 1 } : null)),
        delete: mock((id: number) => Promise.resolve(id === 1 ? { postId: 1 } : null)),
    },
    commentService: {
        listByPostId: mock(() => Promise.resolve([])),
        create: mock(() => Promise.resolve({ commentId: 1 })),
        update: mock(() => Promise.resolve({ success: true as const })),
        delete: mock(() => Promise.resolve({ success: true as const })),
        adminDelete: mock((id: number) => Promise.resolve(id === 1 ? { commentId: 1 } : null)),
        adminUpdateHide: mock((id: number, isHide: boolean) => Promise.resolve(id === 1 ? { commentId: 1, isHide } : null)),
    },
    getSession: mock(() => Promise.resolve({ user: { id: 'admin-1', role: 'admin' } })),
    db: {
        getAllUsers: mock(() =>
            Promise.resolve([
                {
                    id: 'user-1',
                    name: 'Test',
                    email: 'test@test.com',
                    image: null,
                    role: 'user',
                    createdAt: new Date(),
                    postsCount: 5,
                    commentsCount: 10,
                },
            ]),
        ),
        getAllPosts: mock(() =>
            Promise.resolve([
                {
                    postId: 1,
                    categoryId: 1,
                    categoryName: 'Tech',
                    title: 'Test',
                    isPublished: true,
                    isHide: false,
                    createdAt: new Date(),
                    publishedAt: new Date('2026-12-01T00:00:00Z'),
                    hasDraft: true,
                    status: 'published' as const,
                },
            ]),
        ),
        getAllComments: mock(() =>
            Promise.resolve([
                {
                    commentId: 1,
                    postId: 1,
                    postTitle: 'Test',
                    userId: 'user-1',
                    userName: 'Test',
                    comment: 'Great',
                    isHide: false,
                    createdAt: new Date(),
                },
            ]),
        ),
        deleteUser: mock(() => Promise.resolve({ id: 'user-1' })),
    },
})

const createApp = (deps = createMockDeps()) => {
    const app = new Hono()
    app.route('/blog/admin', createAdminRoute(deps))
    return { app, deps }
}

describe('GET /blog/admin/users', () => {
    test('관리자가 사용자 목록을 조회한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/admin/users')
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data.users).toHaveLength(1)
    })

    test('인증 없으면 401을 반환한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve(null))
        const { app } = createApp(deps)
        const res = await app.request('/blog/admin/users')
        expect(res.status).toBe(401)
    })

    test('관리자가 아니면 403을 반환한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve({ user: { id: 'user-1', role: 'user' } }))
        const { app } = createApp(deps)
        const res = await app.request('/blog/admin/users')
        expect(res.status).toBe(403)
    })
})

describe('DELETE /blog/admin/users/:id', () => {
    test('관리자가 사용자를 삭제한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/admin/users/user-1', {
            method: 'DELETE',
        })
        expect(res.status).toBe(200)
    })
})

describe('GET /blog/admin/posts', () => {
    test('관리자가 전체 게시글을 조회한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/admin/posts')
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data.posts).toHaveLength(1)
    })

    test('기존 필드에 status · publishedAt · hasDraft 를 더해 돌려준다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/admin/posts')
        const body = await res.json()
        expect(body.data.posts[0]).toMatchObject({
            postId: 1,
            categoryId: 1,
            categoryName: 'Tech',
            title: 'Test',
            isPublished: true,
            isHide: false,
            publishedAt: '2026-12-01T00:00:00.000Z',
            hasDraft: true,
            status: 'published',
        })
        expect(typeof body.data.posts[0].createdAt).toBe('string')
    })
})

describe('GET /blog/admin/posts/counts', () => {
    test('관리자가 상태별 개수를 조회하고 /posts/:id 보다 먼저 매칭된다', async () => {
        const { app, deps } = createApp()
        const res = await app.request('/blog/admin/posts/counts')
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data).toEqual({ published: 5, scheduled: 1, draft: 2, hidden: 3, revising: 1 })
        expect(deps.postService.getEditorState).not.toHaveBeenCalled()
    })

    test('인증 없으면 401, 관리자가 아니면 403 을 반환한다', async () => {
        const guest = createMockDeps()
        guest.getSession = mock(() => Promise.resolve(null))
        const user = createMockDeps()
        user.getSession = mock(() => Promise.resolve({ user: { id: 'user-1', role: 'user' } }))

        expect((await createApp(guest).app.request('/blog/admin/posts/counts')).status).toBe(401)
        expect((await createApp(user).app.request('/blog/admin/posts/counts')).status).toBe(403)
        expect(guest.postService.countByStatus).not.toHaveBeenCalled()
        expect(user.postService.countByStatus).not.toHaveBeenCalled()
    })
})

describe('GET /blog/admin/posts/:id', () => {
    test('관리자가 편집용 상태(post · draft · revision)를 조회한다', async () => {
        const { app, deps } = createApp()
        const res = await app.request('/blog/admin/posts/1')
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data.post.postId).toBe(1)
        expect(body.data.post.status).toBe('draft')
        expect(body.data.draft).toBeNull()
        expect(body.data.revision).toBe('2.0')
        expect(deps.postService.getEditorState).toHaveBeenCalledWith(1)
        expect(deps.postService.getById).not.toHaveBeenCalled()
    })

    test('없는 글 · 숫자가 아닌 id 는 404 를 반환한다', async () => {
        const { app } = createApp()
        expect((await app.request('/blog/admin/posts/999')).status).toBe(404)
        expect((await app.request('/blog/admin/posts/abc')).status).toBe(404)
    })

    test('인증 없으면 401, 관리자가 아니면 403 을 반환한다', async () => {
        const guest = createMockDeps()
        guest.getSession = mock(() => Promise.resolve(null))
        const user = createMockDeps()
        user.getSession = mock(() => Promise.resolve({ user: { id: 'user-1', role: 'user' } }))

        expect((await createApp(guest).app.request('/blog/admin/posts/1')).status).toBe(401)
        expect((await createApp(user).app.request('/blog/admin/posts/1')).status).toBe(403)
        expect(guest.postService.getEditorState).not.toHaveBeenCalled()
    })
})

describe('DELETE /blog/admin/posts/:id', () => {
    test('관리자가 게시글을 삭제한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/admin/posts/1', { method: 'DELETE' })
        expect(res.status).toBe(200)
    })

    test('존재하지 않는 게시글은 404를 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/admin/posts/999', {
            method: 'DELETE',
        })
        expect(res.status).toBe(404)
    })
})

describe('PATCH /blog/admin/posts/:id', () => {
    test('관리자가 게시글 숨김을 토글한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/admin/posts/1', {
            method: 'PATCH',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ isHide: true }),
        })
        expect(res.status).toBe(200)
    })

    test('숨김 토글은 플래그만 넘겨 글 수정 규칙(updated_at 그대로 · revision += 1)을 탄다', async () => {
        const deps = createMockDeps()
        const { app } = createApp(deps)

        await app.request('/blog/admin/posts/1', {
            method: 'PATCH',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ isHide: false }),
        })

        expect(deps.postService.update).toHaveBeenCalledWith(1, { isHide: false })
    })
})

describe('GET /blog/admin/comments', () => {
    test('관리자가 전체 댓글을 조회한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/admin/comments')
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data.comments).toHaveLength(1)
    })
})

describe('DELETE /blog/admin/comments/:id', () => {
    test('관리자가 댓글을 삭제한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/admin/comments/1', {
            method: 'DELETE',
        })
        expect(res.status).toBe(200)
    })

    test('존재하지 않는 댓글은 404를 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/admin/comments/999', {
            method: 'DELETE',
        })
        expect(res.status).toBe(404)
    })
})

describe('PATCH /blog/admin/comments/:id', () => {
    test('관리자가 댓글 숨김을 토글한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/admin/comments/1', {
            method: 'PATCH',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ isHide: true }),
        })
        expect(res.status).toBe(200)
    })

    test('존재하지 않는 댓글은 404를 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/admin/comments/999', {
            method: 'PATCH',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ isHide: true }),
        })
        expect(res.status).toBe(404)
    })
})
