import { describe, expect, test, mock } from 'bun:test'
import { Hono } from 'hono'
import { createPostRoute } from '../../../route/blog/post'
import { createAppError } from '../../../lib/error'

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

const SAVED_AT = new Date('2026-12-16T03:00:00Z')
const SCHEDULED_AT = new Date('2026-12-24T00:00:00Z')

const mockMutationResult = { postId: 1, status: 'published', publishedAt: new Date('2026-12-01T00:00:00Z'), revision: '4.0' }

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
        create: mock((_input: Record<string, unknown>) => Promise.resolve({ ...mockMutationResult, postId: 2 })),
        update: mock((id: number, _input: Record<string, unknown>) => Promise.resolve(id === 1 ? mockMutationResult : null)),
        saveDraft: mock((id: number, _input: Record<string, unknown>) =>
            Promise.resolve(id === 1 ? { postId: 1, target: 'draft', revision: '3.1', savedAt: SAVED_AT } : null),
        ),
        discardDraft: mock((id: number) => Promise.resolve(id === 1 ? { postId: 1, discarded: true, revision: '4.0' } : null)),
        publish: mock((id: number, _input: Record<string, unknown>) =>
            Promise.resolve(id === 1 ? { postId: 1, status: 'scheduled', publishedAt: SCHEDULED_AT, revision: '4.0' } : null),
        ),
        unpublish: mock((id: number, _input: Record<string, unknown>) =>
            Promise.resolve(id === 1 ? { postId: 1, status: 'draft', revision: '4.0' } : null),
        ),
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
    test('비로그인 목록 요청은 쿼리를 그대로 넘기고 publicOnly 로 조회한다(공개 범위 강제는 서비스 한 곳)', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve(null))
        const { app } = createApp(deps)

        const res = await app.request('/blog/posts?isPublished=false&isHide=true&status=draft')
        expect(res.status).toBe(200)
        expect(deps.postService.list).toHaveBeenCalledWith(expect.objectContaining({ isPublished: false, isHide: true, status: 'draft' }), {
            publicOnly: true,
        })
    })

    test('일반 사용자 목록 요청도 publicOnly 로 조회한다', async () => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve({ user: { id: 'user-1', role: 'user' } }))
        const { app } = createApp(deps)

        await app.request('/blog/posts?isPublished=false&status=scheduled')
        expect(deps.postService.list).toHaveBeenCalledWith(expect.objectContaining({ isPublished: false, status: 'scheduled' }), {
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

const CONTENT_BODY = { title: '', description: '', categoryId: null, tagIds: [], isNotice: false, isHide: false, isComment: true }

const LEGACY_WRITE_BODY = { title: 'Legacy', description: 'Body', categoryId: 1, tagIds: [1, 2], isPublished: true }

const jsonRequest = (method: string, body: unknown) => ({
    method,
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
})

const createAppWithSession = (session: { user: { id: string; role: string | null } } | null) => {
    const deps = createMockDeps()
    deps.getSession = mock(() => Promise.resolve(session as never))
    return createApp(deps)
}

const WRITE_ENDPOINTS = [
    { name: 'PUT /:id/draft', path: '/blog/posts/1/draft', init: () => jsonRequest('PUT', { ...CONTENT_BODY, revision: '3.0' }) },
    { name: 'DELETE /:id/draft', path: '/blog/posts/1/draft', init: () => ({ method: 'DELETE' }) },
    { name: 'POST /:id/publish', path: '/blog/posts/1/publish', init: () => jsonRequest('POST', { content: CONTENT_BODY, revision: '3.0' }) },
    { name: 'POST /:id/unpublish', path: '/blog/posts/1/unpublish', init: () => jsonRequest('POST', { content: CONTENT_BODY, revision: '3.0' }) },
] as const

describe('글 쓰기 엔드포인트 인증 · 404', () => {
    for (const endpoint of WRITE_ENDPOINTS) {
        test(`${endpoint.name}: 세션이 없으면 401, admin 이 아니면 403`, async () => {
            expect((await createAppWithSession(null).app.request(endpoint.path, endpoint.init())).status).toBe(401)
            expect((await createAppWithSession({ user: { id: 'user-1', role: 'user' } }).app.request(endpoint.path, endpoint.init())).status).toBe(
                403,
            )
        })

        test(`${endpoint.name}: 없는 글 · 숫자가 아닌 id 는 404 BLOG_POST_NOT_FOUND`, async () => {
            const { app } = createApp()
            const missing = await app.request(endpoint.path.replace('/1/', '/999/'), endpoint.init())
            expect(missing.status).toBe(404)
            expect((await missing.json()).error.code).toBe('BLOG_POST_NOT_FOUND')
            expect((await app.request(endpoint.path.replace('/1/', '/abc/'), endpoint.init())).status).toBe(404)
        })
    }
})

describe('PUT /blog/posts/:id/draft', () => {
    test('내용과 revision 을 서비스에 넘기고 { postId, target, revision, savedAt } 을 준다', async () => {
        const { app, deps } = createApp()

        const res = await app.request('/blog/posts/1/draft', jsonRequest('PUT', { ...CONTENT_BODY, revision: '3.0' }))

        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body).toEqual({ success: true, data: { postId: 1, target: 'draft', revision: '3.1', savedAt: SAVED_AT.toISOString() } })
        expect(deps.postService.saveDraft).toHaveBeenCalledWith(1, { ...CONTENT_BODY, revision: '3.0', force: false })
    })

    test('force 를 그대로 넘긴다', async () => {
        const { app, deps } = createApp()

        await app.request('/blog/posts/1/draft', jsonRequest('PUT', { ...CONTENT_BODY, revision: '3.0', force: true }))

        expect(deps.postService.saveDraft.mock.calls[0][1]).toMatchObject({ force: true })
    })

    test('revision · 내용 필드가 빠지거나 길이를 넘으면 400 이고 서비스를 부르지 않는다', async () => {
        const { app, deps } = createApp()

        for (const body of [
            CONTENT_BODY,
            { ...CONTENT_BODY, isNotice: undefined, revision: '3.0' },
            { ...CONTENT_BODY, title: 'a'.repeat(256), revision: '3.0' },
        ]) {
            expect((await app.request('/blog/posts/1/draft', jsonRequest('PUT', body))).status).toBe(400)
        }
        expect(deps.postService.saveDraft).not.toHaveBeenCalled()
    })

    test('서비스의 충돌은 409 BLOG_POST_CONFLICT 로 나간다', async () => {
        const deps = createMockDeps()
        deps.postService.saveDraft = mock(() => Promise.reject(createAppError('BLOG_POST_CONFLICT')))
        const { app } = createApp(deps)

        const res = await app.request('/blog/posts/1/draft', jsonRequest('PUT', { ...CONTENT_BODY, revision: '1.0' }))

        expect(res.status).toBe(409)
        const body = await res.json()
        expect(body.success).toBe(false)
        expect(body.error.code).toBe('BLOG_POST_CONFLICT')
        expect(body.error.message).toBe('다른 곳에서 글이 바뀌었습니다')
    })

    test('서비스의 카테고리 없음은 404 BLOG_CATEGORY_NOT_FOUND 로 나간다', async () => {
        const deps = createMockDeps()
        deps.postService.saveDraft = mock(() => Promise.reject(createAppError('BLOG_CATEGORY_NOT_FOUND')))
        const { app } = createApp(deps)

        const res = await app.request('/blog/posts/1/draft', jsonRequest('PUT', { ...CONTENT_BODY, categoryId: 99, revision: '1.0' }))

        expect(res.status).toBe(404)
        expect((await res.json()).error.code).toBe('BLOG_CATEGORY_NOT_FOUND')
    })
})

describe('DELETE /blog/posts/:id/draft', () => {
    test('{ postId, discarded, revision } 을 준다', async () => {
        const { app, deps } = createApp()

        const res = await app.request('/blog/posts/1/draft', { method: 'DELETE' })

        expect(res.status).toBe(200)
        expect((await res.json()).data).toEqual({ postId: 1, discarded: true, revision: '4.0' })
        expect(deps.postService.discardDraft).toHaveBeenCalledWith(1)
    })

    test('/:id 의 다른 메서드와 섞이지 않는다', async () => {
        const { app, deps } = createApp()

        await app.request('/blog/posts/1/draft', { method: 'DELETE' })

        expect(deps.postService.delete).not.toHaveBeenCalled()
        expect(deps.postService.update).not.toHaveBeenCalled()
    })
})

describe('POST /blog/posts/:id/publish', () => {
    test('오프셋 ISO publishedAt 을 Date 로 바꿔 넘기고 { postId, status, publishedAt, revision } 을 준다', async () => {
        const { app, deps } = createApp()

        const res = await app.request(
            '/blog/posts/1/publish',
            jsonRequest('POST', { content: CONTENT_BODY, publishedAt: '2026-12-24T09:00:00+09:00', revision: '3.0' }),
        )

        expect(res.status).toBe(200)
        expect((await res.json()).data).toEqual({ postId: 1, status: 'scheduled', publishedAt: SCHEDULED_AT.toISOString(), revision: '4.0' })
        expect(deps.postService.publish).toHaveBeenCalledWith(1, {
            content: CONTENT_BODY,
            publishedAt: SCHEDULED_AT,
            revision: '3.0',
            force: false,
        })
    })

    test('오프셋 없는 시각 · content 누락은 400 이다', async () => {
        const { app, deps } = createApp()

        expect(
            (
                await app.request(
                    '/blog/posts/1/publish',
                    jsonRequest('POST', { content: CONTENT_BODY, publishedAt: '2026-12-24T09:00:00', revision: '3.0' }),
                )
            ).status,
        ).toBe(400)
        expect((await app.request('/blog/posts/1/publish', jsonRequest('POST', { revision: '3.0' }))).status).toBe(400)
        expect(deps.postService.publish).not.toHaveBeenCalled()
    })

    test('서비스의 엄격 검증 실패는 400 VALIDATION_ERROR 봉투로 나간다', async () => {
        const deps = createMockDeps()
        deps.postService.publish = mock(() => Promise.reject(createAppError('VALIDATION_ERROR')))
        const { app } = createApp(deps)

        const res = await app.request('/blog/posts/1/publish', jsonRequest('POST', { content: CONTENT_BODY, revision: '3.0' }))

        expect(res.status).toBe(400)
        expect((await res.json()).error.code).toBe('VALIDATION_ERROR')
    })
})

describe('POST /blog/posts/:id/unpublish', () => {
    test('{ postId, status: draft, revision } 을 준다', async () => {
        const { app, deps } = createApp()

        const res = await app.request('/blog/posts/1/unpublish', jsonRequest('POST', { content: CONTENT_BODY, revision: '3.0' }))

        expect(res.status).toBe(200)
        expect((await res.json()).data).toEqual({ postId: 1, status: 'draft', revision: '4.0' })
        expect(deps.postService.unpublish).toHaveBeenCalledWith(1, { content: CONTENT_BODY, revision: '3.0', force: false })
    })
})

describe('레거시 POST · PUT 하위 호환(옛 bblog 요청 본문)', () => {
    test('POST 옛 본문은 그대로 서비스에 가고 응답 data 에 postId 가 있다(필드는 추가만)', async () => {
        const { app, deps } = createApp()

        const res = await app.request('/blog/posts', jsonRequest('POST', LEGACY_WRITE_BODY))

        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.success).toBe(true)
        expect(body.data.postId).toBe(2)
        expect(Object.keys(body.data)).toEqual(['postId', 'status', 'publishedAt', 'revision'])
        expect(deps.postService.create).toHaveBeenCalledWith(LEGACY_WRITE_BODY)
    })

    test('POST 임시저장(isPublished:false · 카테고리 없음)도 400 이 아니다', async () => {
        const { app } = createApp()

        const res = await app.request('/blog/posts', jsonRequest('POST', { title: '', description: '', tagIds: [], isPublished: false }))

        expect(res.status).toBe(200)
    })

    test('PUT 옛 본문(isPublished true · false)은 그대로 서비스에 가고 응답 data 에 postId 가 있다', async () => {
        for (const isPublished of [true, false]) {
            const { app, deps } = createApp()

            const res = await app.request('/blog/posts/1', jsonRequest('PUT', { ...LEGACY_WRITE_BODY, isPublished }))

            expect(res.status).toBe(200)
            expect((await res.json()).data.postId).toBe(1)
            expect(deps.postService.update).toHaveBeenCalledWith(1, { ...LEGACY_WRITE_BODY, isPublished })
        }
    })

    test('PUT 의 옛 필드 검증은 그대로다(빈 제목은 400)', async () => {
        const { app, deps } = createApp()

        expect((await app.request('/blog/posts/1', jsonRequest('PUT', { ...LEGACY_WRITE_BODY, title: '' }))).status).toBe(400)
        expect(deps.postService.update).not.toHaveBeenCalled()
    })

    test('PUT 플래그 변경은 revision 과 함께 넘어가고 충돌은 409 다', async () => {
        const deps = createMockDeps()
        deps.postService.update = mock(() => Promise.reject(createAppError('BLOG_POST_CONFLICT')))
        const { app } = createApp(deps)

        const res = await app.request('/blog/posts/1', jsonRequest('PUT', { isNotice: true, revision: '2.0' }))

        expect(res.status).toBe(409)
        expect(deps.postService.update).toHaveBeenCalledWith(1, { isNotice: true, revision: '2.0' })
    })
})

describe('GET /blog/posts 검색 레이트 리밋', () => {
    const createLimitResult = (allowed: boolean) => ({ allowed, limit: 30, remaining: allowed ? 29 : 0, resetAt: Date.now() + 60_000 })

    const createLimitedApp = (allowed: boolean, role = 'user') => {
        const deps = createMockDeps()
        deps.getSession = mock(() => Promise.resolve({ user: { id: 'user-1', role } }))
        const searchCheckLimit = mock((_key: string, _path: string) => createLimitResult(allowed))
        const app = new Hono()
        app.route('/blog/posts', createPostRoute({ ...deps, searchCheckLimit }))
        return { app, deps, searchCheckLimit }
    }

    test('키워드 검색은 클라이언트 IP 로 한도를 확인한다', async () => {
        const { app, searchCheckLimit } = createLimitedApp(true)

        const res = await app.request('/blog/posts?keyword=next', { headers: { 'x-forwarded-for': '203.0.113.7, 10.0.0.1' } })

        expect(res.status).toBe(200)
        expect(res.headers.get('X-RateLimit-Limit')).toBe('30')
        expect(searchCheckLimit).toHaveBeenCalledWith('203.0.113.7', 'blog:search')
    })

    test('한도를 넘으면 429 를 반환하고 목록을 조회하지 않는다', async () => {
        const { app, deps } = createLimitedApp(false)

        const res = await app.request('/blog/posts?keyword=next')

        expect(res.status).toBe(429)
        expect(deps.postService.list).not.toHaveBeenCalled()
    })

    test('키워드가 없으면 한도를 확인하지 않는다', async () => {
        const { app, searchCheckLimit } = createLimitedApp(false)

        const res = await app.request('/blog/posts?page=2')

        expect(res.status).toBe(200)
        expect(searchCheckLimit).not.toHaveBeenCalled()
    })

    test('admin 검색은 한도를 확인하지 않는다', async () => {
        const { app, searchCheckLimit } = createLimitedApp(false, 'admin')

        const res = await app.request('/blog/posts?keyword=next')

        expect(res.status).toBe(200)
        expect(searchCheckLimit).not.toHaveBeenCalled()
    })
})
