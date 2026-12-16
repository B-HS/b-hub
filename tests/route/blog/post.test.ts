import { describe, expect, test, mock } from 'bun:test'
import { Hono } from 'hono'
import { createPostRoute } from '../../../route/blog/post'

const mockPostDetail = {
    postId: 1,
    categoryId: 1,
    categoryName: 'Tech',
    title: 'Test',
    description: 'Content',
    updatedAt: new Date(),
    createdAt: new Date(),
    views: 0,
    isPublished: true,
    isHide: false,
    isNotice: false,
    isComment: true,
    tags: [],
}

const mockDetailResponse = {
    post: {
        ...mockPostDetail,
        publishedAt: new Date(),
        status: 'published',
        excerpt: 'Content',
        readingMinutes: 1,
        commentCount: 0,
        hasDraft: false,
        images: [],
    },
    prev: { postId: 0, title: 'Older', categoryId: 1, categoryName: 'Tech', publishedAt: new Date() },
    next: null,
}

const mockFeedPost = {
    postId: 1,
    title: 'Test',
    excerpt: 'Content',
    categoryId: 1,
    categoryName: 'Tech',
    tags: [],
    updatedAt: new Date(),
    publishedAt: new Date(),
}

const createMockDeps = () => ({
    postService: {
        list: mock((_query: Record<string, unknown>, _options: { publicOnly: boolean }) =>
            Promise.resolve({ data: [mockPostDetail], total: 1, page: 1, limit: 20 }),
        ),
        getById: mock((id: number, _options?: { publicOnly?: boolean }) => Promise.resolve(id === 1 ? mockDetailResponse : null)),
        getByIdWithoutView: mock((id: number) => Promise.resolve(id === 1 ? mockPostDetail : null)),
        listFeed: mock((_query: { limit: number }) => Promise.resolve([mockFeedPost])),
        countByStatus: mock(() => Promise.resolve({ published: 1, scheduled: 0, draft: 0, hidden: 0, revising: 0 })),
        getEditorState: mock(() => Promise.resolve(null)),
        create: mock(() => Promise.resolve({ postId: 2 })),
        update: mock((id: number) => Promise.resolve(id === 1 ? { postId: 1 } : null)),
        delete: mock((id: number) => Promise.resolve(id === 1 ? { postId: 1 } : null)),
    },
    getSession: mock(() => Promise.resolve({ user: { id: 'user-1', role: 'admin' } })),
})

const createApp = (deps = createMockDeps()) => {
    const app = new Hono()
    app.route('/blog/posts', createPostRoute(deps))
    return { app, deps }
}

describe('GET /blog/posts', () => {
    test('게시글 목록을 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/posts')
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.success).toBe(true)
        expect(body.data).toHaveLength(1)
    })

    test('페이지네이션 정보를 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/posts?page=1&limit=10')
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.pagination).toBeDefined()
    })
})

describe('GET /blog/posts/:id', () => {
    test('게시글 상세를 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/posts/1')
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.success).toBe(true)
        expect(body.data.post.postId).toBe(1)
        expect(body.data.prev.postId).toBe(0)
        expect(body.data.next).toBeNull()
    })

    test('존재하지 않는 게시글은 404를 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/posts/999')
        expect(res.status).toBe(404)
    })
})

describe('POST /blog/posts', () => {
    test('관리자가 게시글을 생성한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/posts', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({
                title: 'New',
                description: 'Content',
                categoryId: 1,
            }),
        })
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.data.postId).toBe(2)
    })

    test('인증 없으면 401을 반환한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve(null))
        const { app } = createApp(deps)
        const res = await app.request('/blog/posts', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({
                title: 'New',
                description: 'Content',
                categoryId: 1,
            }),
        })
        expect(res.status).toBe(401)
    })

    test('관리자가 아니면 403을 반환한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve({ user: { id: 'user-1', role: 'user' } }))
        const { app } = createApp(deps)
        const res = await app.request('/blog/posts', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({
                title: 'New',
                description: 'Content',
                categoryId: 1,
            }),
        })
        expect(res.status).toBe(403)
    })
})

describe('PUT /blog/posts/:id', () => {
    test('관리자가 게시글을 수정한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/posts/1', {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ title: 'Updated' }),
        })
        expect(res.status).toBe(200)
    })

    test('존재하지 않는 게시글 수정은 404를 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/posts/999', {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ title: 'Updated' }),
        })
        expect(res.status).toBe(404)
    })

    test('인증 없으면 401을 반환한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve(null))
        const { app } = createApp(deps)
        const res = await app.request('/blog/posts/1', {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ title: 'Updated' }),
        })
        expect(res.status).toBe(401)
    })

    test('관리자가 아니면 403을 반환한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve({ user: { id: 'user-1', role: 'user' } }))
        const { app } = createApp(deps)
        const res = await app.request('/blog/posts/1', {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ title: 'Updated' }),
        })
        expect(res.status).toBe(403)
    })
})

describe('GET /blog/posts/:id 추가 케이스', () => {
    test('숫자가 아닌 id는 404를 반환한다', async () => {
        const { app } = createApp()
        const res = await app.request('/blog/posts/abc')
        expect(res.status).toBe(404)
    })
})

describe('공개 가시성 강제 (A-5 · 예약 발행)', () => {
    test('비로그인 목록 요청은 isPublished · isHide · status 를 지우고 publicOnly 로 조회한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve(null))
        const { app } = createApp(deps)

        const res = await app.request('/blog/posts?isPublished=false&isHide=true&status=draft')
        expect(res.status).toBe(200)
        expect(deps.postService.list).toHaveBeenCalledWith(
            expect.objectContaining({ isPublished: undefined, isHide: undefined, status: undefined }),
            { publicOnly: true },
        )
    })

    test('일반 사용자 목록 요청도 공개 범위로만 조회한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve({ user: { id: 'user-1', role: 'user' } }))
        const { app } = createApp(deps)

        await app.request('/blog/posts?isPublished=false&status=scheduled')
        expect(deps.postService.list).toHaveBeenCalledWith(expect.objectContaining({ isPublished: undefined, status: undefined }), {
            publicOnly: true,
        })
    })

    test('admin 목록 요청은 쿼리 값을 그대로 전달한다', async () => {
        const deps = createMockDeps()
        const { app } = createApp(deps)

        await app.request('/blog/posts?isPublished=false&isHide=true&status=revising')
        expect(deps.postService.list).toHaveBeenCalledWith(expect.objectContaining({ isPublished: false, isHide: true, status: 'revising' }), {
            publicOnly: false,
        })
    })

    test('admin 목록 요청은 필터가 없으면 강제 조건도 넣지 않는다', async () => {
        const deps = createMockDeps()
        const { app } = createApp(deps)

        await app.request('/blog/posts')
        const query = deps.postService.list.mock.calls[0][0]
        expect('isPublished' in query).toBe(false)
        expect('isHide' in query).toBe(false)
        expect('status' in query).toBe(false)
    })

    test('비로그인 상세 요청은 publicOnly로 조회한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve(null))
        const { app } = createApp(deps)

        const res = await app.request('/blog/posts/1')
        expect(res.status).toBe(200)
        expect(deps.postService.getById).toHaveBeenCalledWith(1, { publicOnly: true })
    })

    test('비로그인 상세 요청에서 비공개 글은 404를 반환한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve(null))
        deps.postService.getById = mock((_id: number, options?: { publicOnly?: boolean }) =>
            Promise.resolve(options?.publicOnly ? null : mockDetailResponse),
        )
        const { app } = createApp(deps)

        const res = await app.request('/blog/posts/1')
        expect(res.status).toBe(404)
        const body = await res.json()
        expect(body.error.code).toBe('BLOG_POST_NOT_FOUND')
    })

    test('admin 상세 요청은 publicOnly=false로 조회한다', async () => {
        const deps = createMockDeps()
        const { app } = createApp(deps)

        const res = await app.request('/blog/posts/1')
        expect(res.status).toBe(200)
        expect(deps.postService.getById).toHaveBeenCalledWith(1, { publicOnly: false })
    })
})

describe('GET /blog/posts 쿼리 확장', () => {
    test('view · tagIds · tagMatch · keyword 를 파싱해 넘긴다', async () => {
        const deps = createMockDeps()
        const { app } = createApp(deps)

        const res = await app.request('/blog/posts?view=summary&tagIds=3,7&tagMatch=all&keyword=%20next%20')
        expect(res.status).toBe(200)
        expect(deps.postService.list).toHaveBeenCalledWith(
            expect.objectContaining({ view: 'summary', tagIds: [3, 7], tagMatch: 'all', keyword: 'next' }),
            { publicOnly: false },
        )
    })

    test('기본값은 view=full · tagMatch=any 다(옛 요청 하위 호환)', async () => {
        const deps = createMockDeps()
        const { app } = createApp(deps)

        await app.request('/blog/posts?page=1&limit=6&isNotice=true')
        expect(deps.postService.list).toHaveBeenCalledWith(expect.objectContaining({ view: 'full', tagMatch: 'any', isNotice: true }), {
            publicOnly: false,
        })
    })

    test('반복 tagIds 파라미터도 배열로 합친다', async () => {
        const deps = createMockDeps()
        const { app } = createApp(deps)

        await app.request('/blog/posts?tagIds=3&tagIds=7')
        expect(deps.postService.list).toHaveBeenCalledWith(expect.objectContaining({ tagIds: [3, 7] }), { publicOnly: false })
    })

    test('잘못된 status · tagIds 는 400 이다', async () => {
        const { app } = createApp()

        expect((await app.request('/blog/posts?status=unknown')).status).toBe(400)
        expect((await app.request('/blog/posts?tagIds=1,a')).status).toBe(400)
        expect((await app.request(`/blog/posts?tagIds=${Array.from({ length: 11 }, (_, index) => index + 1).join(',')}`)).status).toBe(400)
    })
})

describe('GET /blog/posts/feed', () => {
    test('/:id 보다 먼저 매칭되어 공개 피드를 { posts } 로 반환한다', async () => {
        const deps = createMockDeps()
        const { app } = createApp(deps)

        const res = await app.request('/blog/posts/feed')
        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.success).toBe(true)
        expect(body.data.posts).toHaveLength(1)
        expect(body.data.posts[0].postId).toBe(1)
        expect(deps.postService.listFeed).toHaveBeenCalledWith({ limit: 5000 })
        expect(deps.postService.getById).not.toHaveBeenCalled()
    })

    test('세션을 읽지 않는다(쿠키 무시)', async () => {
        const deps = createMockDeps()
        const { app } = createApp(deps)

        await app.request('/blog/posts/feed?limit=20')
        expect(deps.getSession).not.toHaveBeenCalled()
        expect(deps.postService.listFeed).toHaveBeenCalledWith({ limit: 20 })
    })

    test('limit 범위를 벗어나면 400 이다', async () => {
        const { app } = createApp()

        expect((await app.request('/blog/posts/feed?limit=0')).status).toBe(400)
        expect((await app.request('/blog/posts/feed?limit=5001')).status).toBe(400)
    })
})
