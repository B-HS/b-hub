import { describe, expect, test, mock } from 'bun:test'
import { Hono } from 'hono'
import { createThumbnailRoute } from '../../../route/blog/thumbnail'
import { createPostService } from '../../../service/domain/blog/post'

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
    tags: [{ tagId: 1, tag: 'TypeScript' }],
}

const createMockDeps = () => ({
    postService: {
        list: mock(() => Promise.resolve({ data: [mockPostDetail], total: 1, page: 1, limit: 20 })),
        getById: mock((id: number) => Promise.resolve(id === 1 ? mockPostDetail : null)),
        getByIdWithoutView: mock((id: number) => Promise.resolve(id === 1 ? mockPostDetail : null)),
        create: mock(() => Promise.resolve({ postId: 2 })),
        update: mock((id: number) => Promise.resolve(id === 1 ? { postId: 1 } : null)),
        delete: mock((id: number) => Promise.resolve(id === 1 ? { postId: 1 } : null)),
    },
    imageGenerator: { generate: mock(() => Promise.resolve(Buffer.from([0x89, 0x50, 0x4e, 0x47]))) },
    fontLoader: { load: mock(() => Promise.resolve(null)) },
})

const createApp = (deps = createMockDeps()) => {
    const app = new Hono()
    app.route('/blog/posts', createThumbnailRoute(deps as never))
    return { app, deps }
}

const createFontDeps = () => {
    const deps = createMockDeps()
    deps.fontLoader.load = mock(() =>
        Promise.resolve({ name: 'Noto Sans KR', data: new ArrayBuffer(8), weight: 400, style: 'normal', source: 'local' }),
    ) as never
    return deps
}

const readBytes = async (res: Response) => Buffer.from(await res.arrayBuffer()).toString('hex')

describe('GET /blog/posts/:id/thumbnail 렌더 캐시', () => {
    test('같은 입력이면 재렌더 없이 같은 바이트를 반환한다', async () => {
        const { app, deps } = createApp(createFontDeps())

        const first = await app.request('/blog/posts/1/thumbnail')
        const second = await app.request('/blog/posts/1/thumbnail')

        expect(await readBytes(first)).toBe(await readBytes(second))
        expect(second.headers.get('Content-Type')).toBe('image/png')
        expect(second.headers.get('Cache-Control')).toBe('public, max-age=2592000, immutable')
        expect(deps.imageGenerator.generate).toHaveBeenCalledTimes(1)
    })

    test('제목이 바뀌면 다시 렌더한다', async () => {
        const deps = createFontDeps()
        const { app } = createApp(deps)

        await app.request('/blog/posts/1/thumbnail')
        deps.postService.getByIdWithoutView = mock(() => Promise.resolve({ ...mockPostDetail, title: 'Changed' })) as never
        await app.request('/blog/posts/1/thumbnail')

        expect(deps.imageGenerator.generate).toHaveBeenCalledTimes(2)
    })

    test('폰트를 못 읽은 렌더 결과는 캐시하지 않는다', async () => {
        const { app, deps } = createApp()

        await app.request('/blog/posts/1/thumbnail')
        await app.request('/blog/posts/1/thumbnail')

        expect(deps.imageGenerator.generate).toHaveBeenCalledTimes(2)
    })

    test('배경 그리드는 13행 25열을 유지한다', async () => {
        const { app, deps } = createApp()
        await app.request('/blog/posts/1/thumbnail')

        const element = (deps.imageGenerator.generate as ReturnType<typeof mock>).mock.calls[0][0] as {
            props: { children: [{ props: { children: { props: { children: unknown[] } }[] } }] }
        }
        const rows = element.props.children[0].props.children

        expect(rows).toHaveLength(13)
        expect(rows[0].props.children).toHaveLength(25)
    })
})

describe('GET /blog/posts/:id/thumbnail', () => {
    test('조회수를 증가시키지 않는 읽기 전용 조회를 사용한다 (E-07)', async () => {
        const { app, deps } = createApp()

        const res = await app.request('/blog/posts/1/thumbnail')

        expect(res.status).toBe(200)
        expect(deps.postService.getByIdWithoutView).toHaveBeenCalledWith(1, { publicOnly: true })
        expect(deps.postService.getById).not.toHaveBeenCalled()
    })

    test('PNG 응답 헤더를 유지한다', async () => {
        const { app } = createApp()

        const res = await app.request('/blog/posts/1/thumbnail')

        expect(res.headers.get('Content-Type')).toBe('image/png')
        expect(res.headers.get('Cache-Control')).toBe('public, max-age=2592000, immutable')
    })

    test('존재하지 않는 게시글은 404를 반환한다', async () => {
        const { app } = createApp()

        const res = await app.request('/blog/posts/999/thumbnail')

        expect(res.status).toBe(404)
        const body = await res.json()
        expect(body.error.code).toBe('BLOG_POST_NOT_FOUND')
    })

    test('숫자가 아닌 id는 404를 반환한다', async () => {
        const { app } = createApp()

        const res = await app.request('/blog/posts/abc/thumbnail')

        expect(res.status).toBe(404)
    })
})

describe('GET /blog/posts/:id/thumbnail 공개 필터 (예약 · 초안 · 숨김 누출 방지)', () => {
    const NOW = new Date('2026-12-16T00:00:00.000Z')
    const PAST = new Date('2026-12-01T00:00:00.000Z')
    const FUTURE = new Date('2026-12-31T00:00:00.000Z')
    const POST_ROWS = new Map([
        [1, { ...mockPostDetail, publishedAt: PAST, revision: 0, commentCount: 0, hasDraft: false }],
        [2, { ...mockPostDetail, postId: 2, title: '예약 글', publishedAt: FUTURE, revision: 0, commentCount: 0, hasDraft: false }],
        [3, { ...mockPostDetail, postId: 3, title: '초안', isPublished: false, publishedAt: null, revision: 0, commentCount: 0, hasDraft: false }],
        [4, { ...mockPostDetail, postId: 4, title: '숨긴 글', isHide: true, publishedAt: PAST, revision: 0, commentCount: 0, hasDraft: false }],
    ])

    const createPublicFilterApp = () => {
        const deps = createMockDeps()
        const postService = createPostService({
            db: { getPostById: mock((id: number) => Promise.resolve(POST_ROWS.get(id) ?? null)) } as never,
            now: () => NOW,
            imagePublicBaseUrl: 'https://cdn.test',
        })
        const app = new Hono()
        app.route('/blog/posts', createThumbnailRoute({ ...deps, postService } as never))
        return { app, deps }
    }

    test.each([
        [2, '예약'],
        [3, '초안'],
        [4, '숨김'],
    ])('postId %d(%s) 는 쿠키와 무관하게 404 BLOG_POST_NOT_FOUND 이고 이미지를 그리지 않는다', async (postId) => {
        const { app, deps } = createPublicFilterApp()

        const res = await app.request(`/blog/posts/${postId}/thumbnail`, { headers: { Cookie: '__Secure-better-auth.session_token=admin' } })

        expect(res.status).toBe(404)
        const body = await res.json()
        expect(body.error.code).toBe('BLOG_POST_NOT_FOUND')
        expect(deps.imageGenerator.generate).not.toHaveBeenCalled()
    })

    test('공개 글은 그대로 PNG 를 반환한다', async () => {
        const { app, deps } = createPublicFilterApp()

        const res = await app.request('/blog/posts/1/thumbnail')

        expect(res.status).toBe(200)
        expect(res.headers.get('Content-Type')).toBe('image/png')
        expect(deps.imageGenerator.generate).toHaveBeenCalledTimes(1)
    })
})
