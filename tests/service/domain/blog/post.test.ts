import { describe, expect, test, mock } from 'bun:test'
import { createPostService } from '../../../../service/domain/blog/post'

const NOW = new Date('2026-12-16T00:00:00Z')
const PAST = new Date('2026-12-01T00:00:00Z')
const FUTURE = new Date('2026-12-20T00:00:00Z')
const IMAGE_BASE_URL = 'https://blogimg.gumyo.net'

const LIST_QUERY = { page: 1, limit: 20, view: 'full', tagMatch: 'any' } as const

const mockPostDetail = {
    postId: 1,
    categoryId: 1,
    categoryName: 'Tech',
    title: 'Test Post',
    description: 'Content',
    updatedAt: PAST,
    createdAt: PAST,
    publishedAt: PAST,
    revision: 3,
    views: 10,
    isPublished: true,
    isHide: false,
    isNotice: false,
    isComment: true,
    tags: [{ tagId: 1, tag: 'TypeScript' }],
    commentCount: 2,
    hasDraft: false,
}

type MockPostRow = typeof mockPostDetail

const createMockDb = () => ({
    getPostList: mock((_params: { visibility: { scope: string }; now: Date }) =>
        Promise.resolve({ data: [mockPostDetail] as MockPostRow[], total: 1 }),
    ),
    getPostById: mock((id: number, _options: { includeDraftFlag: boolean }) => Promise.resolve(id === 1 ? (mockPostDetail as MockPostRow) : null)),
    getAdjacentPosts: mock(() =>
        Promise.resolve({
            prev: { postId: 0, title: 'Older', categoryId: 1, categoryName: 'Tech', publishedAt: new Date('2026-11-01T00:00:00Z') },
            next: null as null | { postId: number; title: string; categoryId: number | null; categoryName: string | null; publishedAt: Date | null },
        }),
    ),
    getFeedPosts: mock((_params: { limit: number; now: Date }) =>
        Promise.resolve([
            {
                postId: 1,
                title: 'Test Post',
                categoryId: 1,
                categoryName: 'Tech',
                tags: [],
                updatedAt: PAST,
                publishedAt: PAST as Date | null,
                descriptionHead: '## Heading\n\nBody',
            },
        ]),
    ),
    getPostDraft: mock(() =>
        Promise.resolve(
            null as null | {
                title: string
                description: string
                categoryId: number | null
                tagIds: number[] | null
                isNotice: boolean
                isHide: boolean
                isComment: boolean
                revision: number
                baseRevision: number
                savedAt: Date
            },
        ),
    ),
    getImageAssetDimensions: mock((_keys: string[]) => Promise.resolve([] as { r2Key: string; width: number | null; height: number | null }[])),
    countPostsByStatus: mock((_now: Date) => Promise.resolve({ published: 10, scheduled: 1, draft: 2, hidden: 3, revising: 4 })),
    getPostIdById: mock((id: number) => Promise.resolve(id === 1 ? { postId: 1 } : null)),
    runPostInsert: mock(() => Promise.reject(new Error('runPostInsert not stubbed'))),
    runLockedPostWrite: mock(() => Promise.resolve(null)),
    deletePost: mock(() => Promise.resolve({ postId: 1 })),
    incrementViews: mock(() => Promise.resolve()),
})

const createService = (db = createMockDb()) => ({ db, service: createPostService({ db, now: () => NOW, imagePublicBaseUrl: IMAGE_BASE_URL }) })

describe('createPostService', () => {
    test('list는 게시글 목록을 반환한다', async () => {
        const { db, service } = createService()

        const result = await service.list(LIST_QUERY, { publicOnly: true })
        expect(result.data).toHaveLength(1)
        expect(result.total).toBe(1)
        expect(result.page).toBe(1)
        expect(db.getPostList).toHaveBeenCalledWith({
            offset: 0,
            limit: 20,
            now: NOW,
            visibility: { scope: 'public' },
            sort: 'publishedAt',
            includeDraftFlag: false,
            keyword: undefined,
            categoryId: undefined,
            tagIds: [],
            tagMatch: 'any',
            isNotice: undefined,
        })
    })

    test('list는 올바른 offset을 계산한다', async () => {
        const { db, service } = createService()

        await service.list({ ...LIST_QUERY, page: 3, limit: 10 }, { publicOnly: true })
        expect(db.getPostList).toHaveBeenCalledWith(expect.objectContaining({ offset: 20, limit: 10 }))
    })

    test('list는 필터를 전달한다', async () => {
        const { db, service } = createService()

        await service.list({ ...LIST_QUERY, keyword: 'test', categoryId: 2, isNotice: true }, { publicOnly: true })
        expect(db.getPostList).toHaveBeenCalledWith(expect.objectContaining({ keyword: 'test', categoryId: 2, isNotice: true }))
    })

    test('getById는 게시글과 이웃 글을 반환하고 조회수를 증가시킨다', async () => {
        const { db, service } = createService()

        const result = await service.getById(1, { publicOnly: false })
        expect(result).not.toBeNull()
        expect(result!.post.postId).toBe(1)
        expect(result!.prev!.postId).toBe(0)
        expect(result!.next).toBeNull()
        expect(db.incrementViews).toHaveBeenCalledWith(1)
    })

    test('getById는 존재하지 않는 게시글에 null을 반환한다', async () => {
        const { db, service } = createService()

        const result = await service.getById(999, { publicOnly: false })
        expect(result).toBeNull()
        expect(db.incrementViews).not.toHaveBeenCalled()
    })

    test('delete는 게시글을 삭제한다', async () => {
        const { db, service } = createService()

        const result = await service.delete(1)
        expect(result).not.toBeNull()
        expect(db.deletePost).toHaveBeenCalledWith(1)
    })

    test('delete는 존재하지 않는 게시글에 null을 반환한다', async () => {
        const { service } = createService()

        const result = await service.delete(999)
        expect(result).toBeNull()
    })

    test('list에서 결과가 없으면 빈 배열과 total 0을 반환한다', async () => {
        const db = createMockDb()
        db.getPostList = mock(() => Promise.resolve({ data: [] as MockPostRow[], total: 0 }))
        const { service } = createService(db)

        const result = await service.list(LIST_QUERY, { publicOnly: true })
        expect(result.data).toHaveLength(0)
        expect(result.total).toBe(0)
        expect(result.page).toBe(1)
        expect(result.limit).toBe(20)
    })

    test('list에서 page가 1보다 작으면 음수 offset을 그대로 계산한다', async () => {
        const { db, service } = createService()

        await service.list({ ...LIST_QUERY, page: 0, limit: 10 }, { publicOnly: true })
        expect(db.getPostList).toHaveBeenCalledWith(expect.objectContaining({ offset: -10, limit: 10 }))
    })

    test('getById에서 DB 에러가 전파된다', async () => {
        const db = createMockDb()
        db.getPostById = mock(() => Promise.reject(new Error('DB connection failed')))
        const { service } = createService(db)

        await expect(service.getById(1, { publicOnly: false })).rejects.toThrow('DB connection failed')
    })

    test('getByIdWithoutView는 게시글 행을 반환하되 조회수를 증가시키지 않는다', async () => {
        const { db, service } = createService()

        const result = await service.getByIdWithoutView(1, { publicOnly: false })
        expect(result).not.toBeNull()
        expect(result!.postId).toBe(1)
        expect(db.getPostById).toHaveBeenCalledWith(1, { includeDraftFlag: false })
        expect(db.incrementViews).not.toHaveBeenCalled()
    })

    test('getByIdWithoutView는 존재하지 않는 게시글에 null을 반환한다', async () => {
        const { service } = createService()

        expect(await service.getByIdWithoutView(999, { publicOnly: false })).toBeNull()
    })

    test('delete는 존재 확인에 전체 조회 대신 id 조회만 사용한다', async () => {
        const { db, service } = createService()

        await service.delete(1)

        expect(db.getPostIdById).toHaveBeenCalledWith(1)
        expect(db.getPostById).not.toHaveBeenCalled()
        expect(db.deletePost).toHaveBeenCalledWith(1)
    })

    test('publicOnly라도 공개 게시글은 반환하고 조회수를 올린다', async () => {
        const { db, service } = createService()

        const result = await service.getById(1, { publicOnly: true })
        expect(result).not.toBeNull()
        expect(db.getPostById).toHaveBeenCalledWith(1, { includeDraftFlag: false })
        expect(db.incrementViews).toHaveBeenCalledWith(1)
    })

    test('shouldCountView 가 false 면 공개 글도 조회수를 올리지 않고 이웃 글 · 본문 이미지는 그대로 돌려준다', async () => {
        const { db, service } = createService()

        const result = await service.getById(1, { publicOnly: true, shouldCountView: false })
        expect(result!.post.postId).toBe(1)
        expect(result!.post.images).toEqual([])
        expect(result!.prev!.postId).toBe(0)
        expect(db.getAdjacentPosts).toHaveBeenCalledTimes(1)
        expect(db.incrementViews).not.toHaveBeenCalled()
    })
})

describe('createPostService.list 목록 확장', () => {
    test('목록 항목에 발행 시각 · 상태 · 요약 · 읽는 시간 · 댓글 수 · 작업본 여부를 붙인다', async () => {
        const db = createMockDb()
        const description = `# 제목\n\n${'가'.repeat(600)}`
        db.getPostList = mock(() => Promise.resolve({ data: [{ ...mockPostDetail, description, hasDraft: true }], total: 1 }))
        const { service } = createService(db)

        const result = await service.list(LIST_QUERY, { publicOnly: false })

        expect(result.data[0]).toMatchObject({
            description,
            publishedAt: PAST,
            status: 'published',
            excerpt: `제목 ${'가'.repeat(197)}…`,
            readingMinutes: 2,
            commentCount: 2,
            hasDraft: true,
        })
    })

    test('view=summary 는 본문을 빼고 나머지 필드는 그대로 둔다', async () => {
        const { service } = createService()

        const result = await service.list({ ...LIST_QUERY, view: 'summary' }, { publicOnly: true })

        expect('description' in result.data[0]).toBe(false)
        expect(result.data[0]).toMatchObject({ postId: 1, excerpt: 'Content', readingMinutes: 1, tags: [{ tagId: 1, tag: 'TypeScript' }] })
    })

    test('view=full 은 하위 호환으로 본문을 포함한다', async () => {
        const { service } = createService()

        const result = await service.list(LIST_QUERY, { publicOnly: true })

        expect(result.data[0]).toMatchObject({ description: 'Content' })
    })

    test('상태는 요청 시각 기준으로 파생한다(초안 · 예약 · 발행, 경계 시각은 발행)', async () => {
        const db = createMockDb()
        db.getPostList = mock(() =>
            Promise.resolve({
                data: [
                    { ...mockPostDetail, postId: 1, isPublished: false, publishedAt: null as Date | null },
                    { ...mockPostDetail, postId: 2, publishedAt: FUTURE },
                    { ...mockPostDetail, postId: 3, publishedAt: NOW },
                    { ...mockPostDetail, postId: 4, publishedAt: null as Date | null },
                ],
                total: 4,
            }),
        )
        const { service } = createService(db)

        const result = await service.list(LIST_QUERY, { publicOnly: false })

        expect(result.data.map((item) => item.status)).toEqual(['draft', 'scheduled', 'published', 'scheduled'])
    })

    test('tagIds 와 레거시 tagId 를 합치고 중복을 뺀다', async () => {
        const { db, service } = createService()

        await service.list({ ...LIST_QUERY, tagIds: [3, 7, 3], tagId: 7, tagMatch: 'all' }, { publicOnly: true })

        expect(db.getPostList).toHaveBeenCalledWith(expect.objectContaining({ tagIds: [3, 7], tagMatch: 'all' }))
    })
})

describe('createPostService.list 상태 필터와 정렬', () => {
    test('비admin 은 status · isPublished · isHide 를 보내도 공개 범위로만 조회한다', async () => {
        const { db, service } = createService()

        await service.list({ ...LIST_QUERY, status: 'draft', isPublished: false, isHide: true }, { publicOnly: true })

        expect(db.getPostList).toHaveBeenCalledWith(
            expect.objectContaining({ visibility: { scope: 'public' }, sort: 'publishedAt', includeDraftFlag: false, now: NOW }),
        )
    })

    test('admin 이 status 를 주면 상태 조건으로 조회하고 레거시 불리언은 무시한다', async () => {
        const { db, service } = createService()

        await service.list({ ...LIST_QUERY, status: 'scheduled', isPublished: false }, { publicOnly: false })

        expect(db.getPostList).toHaveBeenCalledWith(
            expect.objectContaining({ visibility: { scope: 'status', status: 'scheduled' }, sort: 'publishedAt', includeDraftFlag: true }),
        )
    })

    test('admin status=draft 는 수정 시각, revising 은 작업본 저장 시각으로 정렬한다', async () => {
        const { db, service } = createService()

        await service.list({ ...LIST_QUERY, status: 'draft' }, { publicOnly: false })
        await service.list({ ...LIST_QUERY, status: 'revising' }, { publicOnly: false })

        expect(db.getPostList.mock.calls[0][0]).toMatchObject({ sort: 'updatedAt' })
        expect(db.getPostList.mock.calls[1][0]).toMatchObject({ sort: 'draftSavedAt' })
    })

    test('admin 이 status 없이 조회하면 레거시 불리언을 그대로 쓴다', async () => {
        const { db, service } = createService()

        await service.list({ ...LIST_QUERY, isPublished: true, isHide: false }, { publicOnly: false })

        expect(db.getPostList).toHaveBeenCalledWith(expect.objectContaining({ visibility: { scope: 'flags', isPublished: true, isHide: false } }))
    })
})

const LEAK_ROWS = [
    { ...mockPostDetail, postId: 1, title: 'public' },
    { ...mockPostDetail, postId: 2, title: 'scheduled', publishedAt: FUTURE },
    { ...mockPostDetail, postId: 3, title: 'draft', isPublished: false, publishedAt: null as Date | null },
    { ...mockPostDetail, postId: 4, title: 'hidden', isHide: true },
]

const isRowVisibleTo = (row: MockPostRow, params: { visibility: { scope: string }; now: Date }) =>
    params.visibility.scope !== 'public' ||
    (row.isPublished && !row.isHide && row.publishedAt !== null && row.publishedAt.getTime() <= params.now.getTime())

describe('누출 회귀: 미래 발행 시각 · 초안 · 숨김 글', () => {
    test('목록: 비admin 에게는 공개 글만, admin 에게는 전부 보인다', async () => {
        const db = createMockDb()
        db.getPostList = mock((params: { visibility: { scope: string }; now: Date }) => {
            const data = LEAK_ROWS.filter((row) => isRowVisibleTo(row, params))
            return Promise.resolve({ data, total: data.length })
        })
        const { service } = createService(db)

        const visitor = await service.list(LIST_QUERY, { publicOnly: true })
        const admin = await service.list({ ...LIST_QUERY, status: 'all' }, { publicOnly: false })

        expect(visitor.data.map((item) => item.title)).toEqual(['public'])
        expect(visitor.total).toBe(1)
        expect(admin.data.map((item) => item.title)).toEqual(['public', 'scheduled', 'draft', 'hidden'])
    })

    test.each([
        ['미래 발행 시각', { publishedAt: FUTURE }],
        ['초안', { isPublished: false, publishedAt: null }],
        ['숨김', { isHide: true }],
        ['발행 시각 없음(백필 전)', { publishedAt: null }],
    ])('상세: %s 글은 비admin 에게 null 이고 이웃 · 조회수 · 이미지 조회도 하지 않는다', async (_label, overrides) => {
        const db = createMockDb()
        db.getPostById = mock(() => Promise.resolve({ ...mockPostDetail, ...overrides } as MockPostRow))
        const { service } = createService(db)

        expect(await service.getById(1, { publicOnly: true })).toBeNull()
        expect(db.getAdjacentPosts).not.toHaveBeenCalled()
        expect(db.incrementViews).not.toHaveBeenCalled()
        expect(db.getImageAssetDimensions).not.toHaveBeenCalled()
    })

    test.each([
        ['미래 발행 시각', { publishedAt: FUTURE }, 'scheduled'],
        ['초안', { isPublished: false, publishedAt: null }, 'draft'],
        ['숨김', { isHide: true }, 'published'],
    ])('상세 · 이웃: admin 은 %s 글을 보지만 이웃은 비우고 조회수를 올리지 않는다', async (_label, overrides, status) => {
        const db = createMockDb()
        db.getPostById = mock(() => Promise.resolve({ ...mockPostDetail, ...overrides } as MockPostRow))
        const { service } = createService(db)

        const result = await service.getById(1, { publicOnly: false })

        expect(result!.post.status).toBe(status as never)
        expect(result!.prev).toBeNull()
        expect(result!.next).toBeNull()
        expect(db.getAdjacentPosts).not.toHaveBeenCalled()
        expect(db.incrementViews).not.toHaveBeenCalled()
        expect(db.getPostById).toHaveBeenCalledWith(1, { includeDraftFlag: true })
    })

    test('이웃: 공개 글의 이웃은 요청 시각과 대상 글의 발행 시각으로 조회한다', async () => {
        const { db, service } = createService()

        await service.getById(1, { publicOnly: true })

        expect(db.getAdjacentPosts).toHaveBeenCalledWith({ postId: 1, publishedAt: PAST, now: NOW })
    })

    test('이웃: 발행 시각이 없는 이웃 행은 응답에서 null 로 바꾼다', async () => {
        const db = createMockDb()
        db.getAdjacentPosts = mock(() =>
            Promise.resolve({
                prev: { postId: 0, title: 'Older', categoryId: 1, categoryName: 'Tech', publishedAt: null as Date | null },
                next: null,
            }),
        )
        const { service } = createService(db)

        const result = await service.getById(1, { publicOnly: true })

        expect(result!.prev).toBeNull()
    })

    test('피드: 요청 시각을 넘기고 발행 시각이 없는 행은 빼며 요약은 본문 앞부분에서 만든다', async () => {
        const db = createMockDb()
        db.getFeedPosts = mock((params: { limit: number; now: Date }) =>
            Promise.resolve(
                [
                    { postId: 1, publishedAt: PAST as Date | null },
                    { postId: 2, publishedAt: FUTURE as Date | null },
                    { postId: 3, publishedAt: null as Date | null },
                ]
                    .filter((row) => row.publishedAt !== null && row.publishedAt.getTime() <= params.now.getTime())
                    .concat([{ postId: 4, publishedAt: null }])
                    .map((row) => ({
                        ...row,
                        title: `post ${row.postId}`,
                        categoryId: 1,
                        categoryName: 'Tech',
                        tags: [],
                        updatedAt: PAST,
                        descriptionHead: '## Heading\n\nBody',
                    })),
            ),
        )
        const { service } = createService(db)

        const posts = await service.listFeed({ limit: 100 })

        expect(db.getFeedPosts).toHaveBeenCalledWith({ limit: 100, now: NOW })
        expect(posts).toEqual([
            {
                postId: 1,
                title: 'post 1',
                excerpt: 'Heading Body',
                categoryId: 1,
                categoryName: 'Tech',
                tags: [],
                updatedAt: PAST,
                publishedAt: PAST,
            },
        ])
    })
})

describe('createPostService.getById 본문 이미지 크기', () => {
    test('공개 이미지 URL 을 키로 바꿔 한 번에 찾고 크기를 아는 것만 본문 순서대로 돌려준다', async () => {
        const db = createMockDb()
        const description = [
            '![a](https://blogimg.gumyo.net/a.webp)',
            '![external](https://example.com/x.png)',
            '<img src="https://blogimg.gumyo.net/b.webp">',
            '![again](https://blogimg.gumyo.net/a.webp)',
            '![unknown](https://blogimg.gumyo.net/c.webp)',
        ].join('\n')
        db.getPostById = mock(() => Promise.resolve({ ...mockPostDetail, description }))
        db.getImageAssetDimensions = mock(() =>
            Promise.resolve([
                { r2Key: 'b.webp', width: 1200, height: 900 },
                { r2Key: 'a.webp', width: 800, height: 600 },
                { r2Key: 'c.webp', width: null, height: null },
            ]),
        )
        const { service } = createService(db)

        const result = await service.getById(1, { publicOnly: true })

        expect(db.getImageAssetDimensions).toHaveBeenCalledWith(['a.webp', 'b.webp', 'c.webp'])
        expect(result!.post.images).toEqual([
            { url: 'https://blogimg.gumyo.net/a.webp', width: 800, height: 600 },
            { url: 'https://blogimg.gumyo.net/b.webp', width: 1200, height: 900 },
        ])
    })

    test('본문에 공개 이미지가 없으면 image_assets 조회를 하지 않는다', async () => {
        const { db, service } = createService()

        const result = await service.getById(1, { publicOnly: true })

        expect(result!.post.images).toEqual([])
        expect(db.getImageAssetDimensions).not.toHaveBeenCalled()
    })

    test('응답의 post 에는 내부 revision 숫자가 나가지 않는다', async () => {
        const { service } = createService()

        const result = await service.getById(1, { publicOnly: true })

        expect('revision' in result!.post).toBe(false)
    })
})

describe('createPostService admin 조회', () => {
    test('countByStatus 는 요청 시각으로 상태별 개수를 센다', async () => {
        const { db, service } = createService()

        const counts = await service.countByStatus()

        expect(db.countPostsByStatus).toHaveBeenCalledWith(NOW)
        expect(counts).toEqual({ published: 10, scheduled: 1, draft: 2, hidden: 3, revising: 4 })
    })

    test('getEditorState 는 작업본이 없으면 draft null 과 "{posts.revision}.0" 을 준다', async () => {
        const { db, service } = createService()

        const result = await service.getEditorState(1)

        expect(result!.draft).toBeNull()
        expect(result!.revision).toBe('3.0')
        expect(result!.post.postId).toBe(1)
        expect(db.getPostById).toHaveBeenCalledWith(1, { includeDraftFlag: true })
        expect(db.incrementViews).not.toHaveBeenCalled()
    })

    test('getEditorState 는 작업본을 PostDraft 모양으로 주고 기준 리비전이 다르면 isStale 이다', async () => {
        const db = createMockDb()
        const savedAt = new Date('2026-12-10T00:00:00Z')
        db.getPostDraft = mock(() =>
            Promise.resolve({
                title: '작업본',
                description: '본문',
                categoryId: null,
                tagIds: null,
                isNotice: false,
                isHide: false,
                isComment: true,
                revision: 5,
                baseRevision: 2,
                savedAt,
            }),
        )
        const { service } = createService(db)

        const result = await service.getEditorState(1)

        expect(result!.revision).toBe('3.5')
        expect(result!.draft).toEqual({
            title: '작업본',
            description: '본문',
            categoryId: null,
            tagIds: [],
            isNotice: false,
            isHide: false,
            isComment: true,
            savedAt,
            revision: 5,
            baseRevision: 2,
            isStale: true,
        })
    })

    test('getEditorState 는 기준 리비전이 같으면 isStale 이 false 다', async () => {
        const db = createMockDb()
        db.getPostDraft = mock(() =>
            Promise.resolve({
                title: '작업본',
                description: '본문',
                categoryId: 1,
                tagIds: [1],
                isNotice: false,
                isHide: false,
                isComment: true,
                revision: 1,
                baseRevision: 3,
                savedAt: PAST,
            }),
        )
        const { service } = createService(db)

        const result = await service.getEditorState(1)

        expect(result!.draft!.isStale).toBe(false)
    })

    test('getEditorState 는 상태와 무관하게 초안 · 예약 · 숨김 글도 돌려준다', async () => {
        const db = createMockDb()
        db.getPostById = mock(() => Promise.resolve({ ...mockPostDetail, isPublished: false, publishedAt: null as Date | null }))
        const { service } = createService(db)

        const result = await service.getEditorState(1)

        expect(result!.post.status).toBe('draft')
    })

    test('getEditorState 는 없는 글에 null 을 반환한다', async () => {
        const { service } = createService()

        expect(await service.getEditorState(999)).toBeNull()
    })
})

const LOCKED_POST_ID = 7
const EXISTING_CATEGORY_ID = 2
const MISSING_CATEGORY_ID = 99
const EXISTING_TAG_IDS = [3, 7]
const INSERTED_POST_ID = 42
const ONE_SECOND_MS = 1000
const BEFORE_2000 = new Date('1999-12-31T23:59:59Z')
const AFTER_366_DAYS = new Date(NOW.getTime() + 367 * 24 * 60 * 60 * 1000)

type LockedPostFixture = {
    postId: number
    title: string
    description: string
    categoryId: number | null
    isPublished: boolean
    isHide: boolean
    isNotice: boolean
    isComment: boolean
    publishedAt: Date | null
    revision: number
}

type LockedDraftFixture = { title: string; description: string; categoryId: number | null; tagIds: number[] | null; revision: number }

type LockedFixture = { post: LockedPostFixture; draft: LockedDraftFixture | null }

type UpdatePostParams = { postId: number; revision: number; changes: Record<string, unknown>; notPublishedAt?: Date }

const createLockedPost = (overrides: Partial<LockedPostFixture> = {}) => ({
    postId: LOCKED_POST_ID,
    title: '기존 제목',
    description: '기존 본문',
    categoryId: EXISTING_CATEGORY_ID,
    isPublished: false,
    isHide: false,
    isNotice: false,
    isComment: true,
    publishedAt: null,
    revision: 3,
    ...overrides,
})

const createLockedDraft = (overrides: Partial<LockedDraftFixture> = {}) => ({
    title: '작업본 제목',
    description: '작업본 본문',
    categoryId: EXISTING_CATEGORY_ID,
    tagIds: [3],
    revision: 4,
    ...overrides,
})

const DRAFT_POST = createLockedPost()
const SCHEDULED_POST = createLockedPost({ isPublished: true, publishedAt: FUTURE })
const PUBLISHED_POST = createLockedPost({ isPublished: true, publishedAt: PAST })

const CONTENT = {
    title: '새 제목',
    description: '새 본문',
    categoryId: EXISTING_CATEGORY_ID,
    tagIds: [3, 3, 5, 7],
    isNotice: true,
    isHide: false,
    isComment: false,
}
const CONTENT_VALUES = { title: '새 제목', description: '새 본문', categoryId: EXISTING_CATEGORY_ID, isNotice: true, isHide: false, isComment: false }
const LOOSE_CONTENT = { title: '', description: '', categoryId: null, tagIds: [], isNotice: false, isHide: false, isComment: true }
const LEGACY_BODY = { title: '옛 제목', description: '옛 본문', categoryId: EXISTING_CATEGORY_ID, tagIds: [7] }

const createWriteStore = (isWriteApplied: boolean) => ({
    findExistingTagIds: mock((tagIds: number[]) => Promise.resolve(tagIds.filter((tagId) => EXISTING_TAG_IDS.includes(tagId)))),
    hasCategory: mock((categoryId: number) => Promise.resolve(categoryId === EXISTING_CATEGORY_ID)),
    insertPost: mock((_values: Record<string, unknown>) => Promise.resolve({ postId: INSERTED_POST_ID })),
    updatePost: mock((_params: UpdatePostParams) => Promise.resolve(isWriteApplied)),
    replacePostTags: mock((_postId: number, _tagIds: number[]) => Promise.resolve()),
    insertPostDraft: mock((_values: Record<string, unknown>) => Promise.resolve()),
    updatePostDraft: mock((_params: { postId: number; revision: number; changes: Record<string, unknown> }) => Promise.resolve(isWriteApplied)),
    deletePostDraft: mock((_postId: number) => Promise.resolve()),
})

type WriteStore = ReturnType<typeof createWriteStore>

const createWriteService = (locked: LockedFixture | null, options: { now?: Date; nowAfterLock?: Date; isWriteApplied?: boolean } = {}) => {
    const store = createWriteStore(options.isWriteApplied ?? true)
    let isLockAcquired = false
    const db = {
        ...createMockDb(),
        runPostInsert: mock((write: (writeStore: WriteStore) => Promise<unknown>) => write(store)),
        runLockedPostWrite: mock((_postId: number, write: (lockedPost: LockedFixture, writeStore: WriteStore) => Promise<unknown>) => {
            isLockAcquired = true
            return locked ? write(locked, store) : Promise.resolve(null)
        }),
    }
    const now = () => (isLockAcquired && options.nowAfterLock ? options.nowAfterLock : (options.now ?? NOW))
    const service = createPostService({ db: db as never, now, imagePublicBaseUrl: IMAGE_BASE_URL })
    return { service, store, db }
}

const updatePostCall = (store: WriteStore) => store.updatePost.mock.calls[0][0]

const expectNoWrites = (store: WriteStore) => {
    expect(store.insertPost).not.toHaveBeenCalled()
    expect(store.updatePost).not.toHaveBeenCalled()
    expect(store.replacePostTags).not.toHaveBeenCalled()
    expect(store.insertPostDraft).not.toHaveBeenCalled()
    expect(store.updatePostDraft).not.toHaveBeenCalled()
    expect(store.deletePostDraft).not.toHaveBeenCalled()
}

describe('글 쓰기 · 생성(POST /posts)', () => {
    test('없음 → 초안 생성: 기본은 초안이고 빈 제목 · 본문 · 카테고리 없음도 저장한다', async () => {
        const { service, store } = createWriteService(null)

        const result = await service.create({ tagIds: [], isPublished: false })

        expect(result).toEqual({ postId: INSERTED_POST_ID, status: 'draft', publishedAt: null, revision: '0.0' })
        expect(store.insertPost).toHaveBeenCalledWith({
            title: '',
            description: '',
            categoryId: null,
            isNotice: false,
            isHide: false,
            isComment: true,
            isPublished: false,
            publishedAt: null,
            createdAt: NOW,
            updatedAt: NOW,
        })
        expect(store.hasCategory).not.toHaveBeenCalled()
        expect(store.replacePostTags).not.toHaveBeenCalled()
    })

    test('없음 → 바로 발행: 옛 bblog 요청 그대로 now 에 발행하고 응답 첫 키는 postId 다', async () => {
        const { service, store } = createWriteService(null)

        const result = await service.create({ ...LEGACY_BODY, tagIds: [7, 9], isPublished: true })

        expect(Object.keys(result)).toEqual(['postId', 'status', 'publishedAt', 'revision'])
        expect(result).toEqual({ postId: INSERTED_POST_ID, status: 'published', publishedAt: NOW, revision: '0.0' })
        expect(store.insertPost.mock.calls[0][0]).toMatchObject({ title: '옛 제목', isPublished: true, publishedAt: NOW, isComment: true })
        expect(store.replacePostTags).toHaveBeenCalledWith(INSERTED_POST_ID, [7])
    })

    test('없음 → 예약: 미래 publishedAt 이면 scheduled, 과거면 소급 발행된다', async () => {
        const scheduled = createWriteService(null)
        expect(await scheduled.service.create({ ...LEGACY_BODY, isPublished: true, publishedAt: FUTURE })).toMatchObject({
            status: 'scheduled',
            publishedAt: FUTURE,
        })

        const backdated = createWriteService(null)
        expect(await backdated.service.create({ ...LEGACY_BODY, isPublished: true, publishedAt: PAST })).toMatchObject({
            status: 'published',
            publishedAt: PAST,
        })
    })

    test('바로 발행은 엄격하게 검증한다: 공백 제목 · 공백 본문 · 카테고리 없음은 VALIDATION_ERROR', async () => {
        for (const body of [
            { ...LEGACY_BODY, title: '   ' },
            { ...LEGACY_BODY, description: ' \n ' },
            { ...LEGACY_BODY, categoryId: null },
            { tagIds: [] },
        ]) {
            const { service, store } = createWriteService(null)
            await expect(service.create({ ...body, isPublished: true })).rejects.toMatchObject({ code: 'VALIDATION_ERROR' })
            expect(store.insertPost).not.toHaveBeenCalled()
        }
    })

    test('없는 카테고리는 초안 · 발행 모두 BLOG_CATEGORY_NOT_FOUND 이고 저장하지 않는다', async () => {
        for (const isPublished of [false, true]) {
            const { service, store } = createWriteService(null)
            await expect(service.create({ ...LEGACY_BODY, categoryId: MISSING_CATEGORY_ID, isPublished })).rejects.toMatchObject({
                code: 'BLOG_CATEGORY_NOT_FOUND',
            })
            expect(store.insertPost).not.toHaveBeenCalled()
        }
    })

    test('발행 시각이 2000-01-01 이전이거나 now + 366일 뒤면 VALIDATION_ERROR', async () => {
        for (const publishedAt of [BEFORE_2000, AFTER_366_DAYS]) {
            const { service } = createWriteService(null)
            await expect(service.create({ ...LEGACY_BODY, isPublished: true, publishedAt })).rejects.toMatchObject({ code: 'VALIDATION_ERROR' })
        }
    })

    test('초안 생성에서 publishedAt 은 무시하고 플래그는 준 값을 쓴다', async () => {
        const { service, store } = createWriteService(null)

        const result = await service.create({ tagIds: [], isPublished: false, publishedAt: FUTURE, isNotice: true, isHide: true, isComment: false })

        expect(result.publishedAt).toBeNull()
        expect(store.insertPost.mock.calls[0][0]).toMatchObject({ publishedAt: null, isNotice: true, isHide: true, isComment: false })
    })
})

describe('글 쓰기 · 임시저장(PUT /posts/:id/draft)', () => {
    test('draft → 저장: 본행을 제자리에서 고치고 updated_at = now, revision += 1, published_at 은 그대로다', async () => {
        const { service, store } = createWriteService({ post: DRAFT_POST, draft: null })

        const result = await service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.0', force: false })

        expect(result).toEqual({ postId: LOCKED_POST_ID, target: 'post', revision: '4.0', savedAt: NOW })
        expect(store.updatePost).toHaveBeenCalledWith({
            postId: LOCKED_POST_ID,
            revision: 3,
            changes: { ...CONTENT_VALUES, updatedAt: NOW },
            notPublishedAt: NOW,
        })
        expect('publishedAt' in updatePostCall(store).changes).toBe(false)
        expect('isPublished' in updatePostCall(store).changes).toBe(false)
        expect(store.findExistingTagIds).toHaveBeenCalledWith([3, 5, 7])
        expect(store.replacePostTags).toHaveBeenCalledWith(LOCKED_POST_ID, [3, 7])
        expect(store.insertPostDraft).not.toHaveBeenCalled()
        expect(store.deletePostDraft).not.toHaveBeenCalled()
    })

    test('scheduled → 저장: 예약 글도 제자리에 저장하고 예약 시각은 건드리지 않는다', async () => {
        const { service, store } = createWriteService({ post: SCHEDULED_POST, draft: null })

        const result = await service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.0', force: false })

        expect(result.target).toBe('post')
        expect(updatePostCall(store).changes.publishedAt).toBeUndefined()
        expect(updatePostCall(store).notPublishedAt).toEqual(NOW)
        expect(store.insertPostDraft).not.toHaveBeenCalled()
    })

    test('published → 저장: 처음이면 작업본을 만들고(baseRevision = posts.revision, revision 1) 공개본은 건드리지 않는다', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: null })

        const result = await service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.0', force: false })

        expect(result).toEqual({ postId: LOCKED_POST_ID, target: 'draft', revision: '3.1', savedAt: NOW })
        expect(store.insertPostDraft).toHaveBeenCalledWith({
            ...CONTENT_VALUES,
            tagIds: [3, 7],
            savedAt: NOW,
            postId: LOCKED_POST_ID,
            revision: 1,
            baseRevision: 3,
        })
        expect(store.updatePost).not.toHaveBeenCalled()
        expect(store.replacePostTags).not.toHaveBeenCalled()
    })

    test('published → 저장: 작업본이 있으면 작업본 리비전을 조건으로 갱신하고 1 올린다', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft() })

        const result = await service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.4', force: false })

        expect(result).toEqual({ postId: LOCKED_POST_ID, target: 'draft', revision: '3.5', savedAt: NOW })
        expect(store.updatePostDraft).toHaveBeenCalledWith({
            postId: LOCKED_POST_ID,
            revision: 4,
            changes: { ...CONTENT_VALUES, tagIds: [3, 7], savedAt: NOW },
        })
        expect(store.updatePost).not.toHaveBeenCalled()
        expect(store.insertPostDraft).not.toHaveBeenCalled()
    })

    test('숨김 글도 공개본이 있으므로 작업본에 저장한다', async () => {
        const { service, store } = createWriteService({ post: { ...PUBLISHED_POST, isHide: true }, draft: null })

        expect((await service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.0', force: false })).target).toBe('draft')
        expect(store.updatePost).not.toHaveBeenCalled()
    })

    test('예약 시각 경계: published_at == now 인 순간 도착한 저장은 작업본으로 가고 공개본을 덮지 않는다', async () => {
        const { service, store } = createWriteService({ post: { ...SCHEDULED_POST, publishedAt: NOW }, draft: null })

        const result = await service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.0', force: false })

        expect(result.target).toBe('draft')
        expect(store.insertPostDraft).toHaveBeenCalledTimes(1)
        expect(store.updatePost).not.toHaveBeenCalled()
    })

    test('예약 시각 1초 전에 도착한 저장은 본행에 쓰되 같은 now 로 "아직 공개 전" 조건을 건다', async () => {
        const publishedAt = new Date(NOW.getTime() + ONE_SECOND_MS)
        const { service, store } = createWriteService({ post: { ...SCHEDULED_POST, publishedAt }, draft: null })

        const result = await service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.0', force: false })

        expect(result.target).toBe('post')
        expect(updatePostCall(store).notPublishedAt).toEqual(NOW)
        expect(updatePostCall(store).changes.updatedAt).toEqual(NOW)
    })

    test('now 의 밀리초는 버린다: 저장 시각이 DB datetime 과 같고 경계 판정도 같다', async () => {
        const nowWithMs = new Date(NOW.getTime() + 700)
        const { service, store } = createWriteService({ post: { ...SCHEDULED_POST, publishedAt: NOW }, draft: null }, { now: nowWithMs })

        const result = await service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.0', force: false })

        expect(result).toMatchObject({ target: 'draft', savedAt: NOW })
        expect(store.insertPostDraft.mock.calls[0][0]).toMatchObject({ savedAt: NOW })
    })

    test('느슨한 검증: 빈 제목 · 빈 본문 · 카테고리 null 도 저장하고 카테고리 조회를 하지 않는다', async () => {
        const { service, store } = createWriteService({ post: DRAFT_POST, draft: null })

        const result = await service.saveDraft(LOCKED_POST_ID, { ...LOOSE_CONTENT, revision: '3.0', force: false })

        expect(result!.target).toBe('post')
        expect(updatePostCall(store).changes).toMatchObject({ title: '', description: '', categoryId: null })
        expect(store.hasCategory).not.toHaveBeenCalled()
        expect(store.replacePostTags).toHaveBeenCalledWith(LOCKED_POST_ID, [])
    })

    test('없는 카테고리는 BLOG_CATEGORY_NOT_FOUND 이고 아무것도 쓰지 않는다', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: null })

        await expect(
            service.saveDraft(LOCKED_POST_ID, { ...CONTENT, categoryId: MISSING_CATEGORY_ID, revision: '3.0', force: false }),
        ).rejects.toMatchObject({ code: 'BLOG_CATEGORY_NOT_FOUND' })
        expectNoWrites(store)
    })

    test('제자리 모드에 남은 작업본이 있으면 지워 "작업본은 공개 글에만" 을 지킨다', async () => {
        const { service, store } = createWriteService({ post: DRAFT_POST, draft: createLockedDraft({ revision: 2 }) })

        const result = await service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.2', force: false })

        expect(result!.revision).toBe('4.0')
        expect(store.deletePostDraft).toHaveBeenCalledWith(LOCKED_POST_ID)
    })
})

describe('글 쓰기 · 예약 글 임시저장의 엄격 검증(PUT /posts/:id/draft)', () => {
    test('scheduled → 저장: 빈 제목 · 빈 본문 · 카테고리 null 이면 VALIDATION_ERROR 이고 아무것도 쓰지 않는다', async () => {
        const { service, store } = createWriteService({ post: SCHEDULED_POST, draft: null })

        await expect(service.saveDraft(LOCKED_POST_ID, { ...LOOSE_CONTENT, revision: '3.0', force: false })).rejects.toMatchObject({
            code: 'VALIDATION_ERROR',
        })
        expectNoWrites(store)
        expect(store.hasCategory).not.toHaveBeenCalled()
    })

    test('scheduled → 저장: 항목 하나만 비어도 거절한다(공백 제목 · 공백 본문 · 카테고리 해제)', async () => {
        for (const missing of [{ title: '  ' }, { description: '\n' }, { categoryId: null }]) {
            const { service, store } = createWriteService({ post: SCHEDULED_POST, draft: null })

            await expect(service.saveDraft(LOCKED_POST_ID, { ...CONTENT, ...missing, revision: '3.0', force: false })).rejects.toMatchObject({
                code: 'VALIDATION_ERROR',
            })
            expectNoWrites(store)
        }
    })

    test('엄격 검증은 revision 비교 뒤에 한다: 예약 글이라도 revision 이 다르면 409 다', async () => {
        const { service } = createWriteService({ post: SCHEDULED_POST, draft: null })

        await expect(service.saveDraft(LOCKED_POST_ID, { ...LOOSE_CONTENT, revision: '2.0', force: false })).rejects.toMatchObject({
            code: 'BLOG_POST_CONFLICT',
        })
    })

    test('초안 · 공개 글의 임시저장은 그대로 느슨하다', async () => {
        const draft = createWriteService({ post: DRAFT_POST, draft: null })
        const published = createWriteService({ post: PUBLISHED_POST, draft: null })

        expect((await draft.service.saveDraft(LOCKED_POST_ID, { ...LOOSE_CONTENT, revision: '3.0', force: false }))!.target).toBe('post')
        expect((await published.service.saveDraft(LOCKED_POST_ID, { ...LOOSE_CONTENT, revision: '3.0', force: false }))!.target).toBe('draft')
    })
})

describe('글 쓰기 · 잠근 시점의 now', () => {
    const BEFORE_LOCK = new Date(NOW.getTime() - 5 * ONE_SECOND_MS)

    test('저장: 잠금을 기다리는 사이 예약 시각이 지나면 작업본으로 보내 공개본을 덮지 않는다', async () => {
        const publishedAt = new Date(NOW.getTime() - ONE_SECOND_MS)
        const { service, store } = createWriteService(
            { post: { ...SCHEDULED_POST, publishedAt }, draft: null },
            { now: BEFORE_LOCK, nowAfterLock: NOW },
        )

        const result = await service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.0', force: false })

        expect(result).toMatchObject({ target: 'draft', savedAt: NOW })
        expect(store.updatePost).not.toHaveBeenCalled()
    })

    test('저장: 본행에 쓸 때 "아직 공개 전" 조건과 updated_at 은 잠근 뒤의 now 다', async () => {
        const { service, store } = createWriteService({ post: SCHEDULED_POST, draft: null }, { now: BEFORE_LOCK, nowAfterLock: NOW })

        await service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.0', force: false })

        expect(updatePostCall(store).notPublishedAt).toEqual(NOW)
        expect(updatePostCall(store).changes.updatedAt).toEqual(NOW)
    })

    test('발행: 잠금을 기다리는 사이 공개된 글에는 미래 시각을 받지 않는다', async () => {
        const publishedAt = new Date(NOW.getTime() - ONE_SECOND_MS)
        const { service, store } = createWriteService(
            { post: { ...SCHEDULED_POST, publishedAt }, draft: null },
            { now: BEFORE_LOCK, nowAfterLock: NOW },
        )

        await expect(service.publish(LOCKED_POST_ID, { content: CONTENT, publishedAt: FUTURE, revision: '3.0', force: false })).rejects.toMatchObject(
            { code: 'VALIDATION_ERROR' },
        )
        expectNoWrites(store)
    })

    test('발행 취소: 잠금을 기다리는 사이 공개된 글은 첫 공개 시각을 보존한다', async () => {
        const publishedAt = new Date(NOW.getTime() - ONE_SECOND_MS)
        const { service, store } = createWriteService(
            { post: { ...SCHEDULED_POST, publishedAt }, draft: null },
            { now: BEFORE_LOCK, nowAfterLock: NOW },
        )

        await service.unpublish(LOCKED_POST_ID, { content: CONTENT, revision: '3.0', force: false })

        expect(updatePostCall(store).changes).toMatchObject({ isPublished: false, publishedAt, updatedAt: NOW })
    })

    test('레거시 수정 · 플래그 토글도 잠근 뒤의 now 로 시각을 정한다', async () => {
        const legacy = createWriteService({ post: DRAFT_POST, draft: null }, { now: BEFORE_LOCK, nowAfterLock: NOW })
        const toggled = createWriteService({ post: DRAFT_POST, draft: null }, { now: BEFORE_LOCK, nowAfterLock: NOW })

        await legacy.service.update(LOCKED_POST_ID, { title: '새 제목' })
        await toggled.service.toggleFlag(LOCKED_POST_ID, 'isPublished')

        expect(updatePostCall(legacy.store).changes.updatedAt).toEqual(NOW)
        expect(updatePostCall(toggled.store).changes.publishedAt).toEqual(NOW)
    })
})

describe('글 쓰기 · 어드민 플래그 토글(toggleFlag, SSR 어드민 발행 · 숨김 · 공지 · 댓글 버튼)', () => {
    test('초안 → 발행: published_at = now, isPublished = true, 내용을 쓰지 않으므로 updated_at 그대로, 작업본 · 태그는 건드리지 않는다', async () => {
        const { service, store } = createWriteService({ post: DRAFT_POST, draft: null })

        const result = await service.toggleFlag(LOCKED_POST_ID, 'isPublished')

        expect(result).toEqual({ postId: LOCKED_POST_ID, status: 'published', publishedAt: NOW, revision: '4.0' })
        expect(updatePostCall(store)).toMatchObject({ postId: LOCKED_POST_ID, revision: 3 })
        expect(updatePostCall(store).changes).toMatchObject({ isPublished: true, publishedAt: NOW, updatedAt: undefined })
        expect(store.replacePostTags).not.toHaveBeenCalled()
        expect(store.deletePostDraft).not.toHaveBeenCalled()
    })

    test('예전에 공개됐던 초안은 첫 공개 시각을 보존한 채 다시 발행한다', async () => {
        const { service, store } = createWriteService({ post: { ...DRAFT_POST, publishedAt: PAST }, draft: null })

        await service.toggleFlag(LOCKED_POST_ID, 'isPublished')

        expect(updatePostCall(store).changes).toMatchObject({ isPublished: true, publishedAt: undefined })
    })

    test('공개 → 발행 취소(작업본 없음): 첫 공개 시각을 보존하고 updated_at 그대로다', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: null })

        const result = await service.toggleFlag(LOCKED_POST_ID, 'isPublished')

        expect(result).toMatchObject({ status: 'draft', publishedAt: PAST })
        expect(updatePostCall(store).changes).toMatchObject({ isPublished: false, publishedAt: undefined, updatedAt: undefined })
        expect(store.replacePostTags).not.toHaveBeenCalled()
        expect(store.deletePostDraft).not.toHaveBeenCalled()
    })

    test('예약 → 발행 취소: 미래 published_at 을 지운다', async () => {
        const { service, store } = createWriteService({ post: SCHEDULED_POST, draft: null })

        await service.toggleFlag(LOCKED_POST_ID, 'isPublished')

        expect(updatePostCall(store).changes).toMatchObject({ isPublished: false, publishedAt: null })
    })

    test('작업본이 있는 공개 글을 내리면 작업본 내용(플래그 제외)을 본행에 합치고 updated_at = now, 태그를 다시 걸고 작업본을 지운다', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft({ tagIds: [3, 5] }) })

        const result = await service.toggleFlag(LOCKED_POST_ID, 'isPublished')

        expect(result!.revision).toBe('4.0')
        const { changes } = updatePostCall(store)
        expect(changes).toMatchObject({
            title: '작업본 제목',
            description: '작업본 본문',
            categoryId: EXISTING_CATEGORY_ID,
            isPublished: false,
            updatedAt: NOW,
        })
        expect(changes.isHide).toBeUndefined()
        expect(changes.isNotice).toBeUndefined()
        expect(changes.isComment).toBeUndefined()
        expect(store.replacePostTags).toHaveBeenCalledWith(LOCKED_POST_ID, [3])
        expect(store.deletePostDraft).toHaveBeenCalledWith(LOCKED_POST_ID)
    })

    test('작업본의 태그 목록이 비어 있으면 본행 태그를 모두 지운다', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft({ tagIds: [] }) })

        await service.toggleFlag(LOCKED_POST_ID, 'isPublished')

        expect(store.replacePostTags).toHaveBeenCalledWith(LOCKED_POST_ID, [])
    })

    test('발행은 API 발행과 같은 엄격 검증이다: 카테고리 없음 · 공백 제목 · 빈 본문은 VALIDATION_ERROR 이고 쓰지 않는다', async () => {
        for (const overrides of [{ categoryId: null }, { title: '   ' }, { description: '' }]) {
            const { service, store } = createWriteService({ post: { ...DRAFT_POST, ...overrides }, draft: null })

            await expect(service.toggleFlag(LOCKED_POST_ID, 'isPublished')).rejects.toMatchObject({ code: 'VALIDATION_ERROR' })
            expectNoWrites(store)
        }
    })

    test('숨김 · 공지 · 댓글 허용은 현재 값을 뒤집고 updated_at · published_at 은 그대로, revision 만 올린다', async () => {
        for (const flag of ['isHide', 'isNotice', 'isComment'] as const) {
            const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft() })

            const result = await service.toggleFlag(LOCKED_POST_ID, flag)

            expect(result).toMatchObject({ status: 'published', publishedAt: PAST, revision: '4.4' })
            expect(updatePostCall(store).changes[flag]).toBe(!PUBLISHED_POST[flag])
            expect(updatePostCall(store).changes).toMatchObject({ updatedAt: undefined, publishedAt: undefined, isPublished: undefined })
            expect(store.deletePostDraft).not.toHaveBeenCalled()
        }
    })

    test('숨김 토글은 오래된 행(카테고리 없음)이어도 엄격 검증으로 막지 않는다', async () => {
        const { service } = createWriteService({ post: { ...PUBLISHED_POST, categoryId: null }, draft: null })

        expect(await service.toggleFlag(LOCKED_POST_ID, 'isHide')).toMatchObject({ status: 'published' })
    })

    test('없는 글은 null 이다', async () => {
        const { service } = createWriteService(null)

        expect(await service.toggleFlag(999, 'isPublished')).toBeNull()
    })
})

describe('글 쓰기 · 충돌(revision · force)', () => {
    test('revision 이 다르면 409 BLOG_POST_CONFLICT 이고 아무것도 쓰지 않는다', async () => {
        const locked = { post: PUBLISHED_POST, draft: createLockedDraft() }
        const calls = [
            (service: ReturnType<typeof createWriteService>['service']) =>
                service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.3', force: false }),
            (service: ReturnType<typeof createWriteService>['service']) =>
                service.publish(LOCKED_POST_ID, { content: CONTENT, revision: '2.4', force: false }),
            (service: ReturnType<typeof createWriteService>['service']) =>
                service.unpublish(LOCKED_POST_ID, { content: CONTENT, revision: '3.0', force: false }),
            (service: ReturnType<typeof createWriteService>['service']) => service.update(LOCKED_POST_ID, { isHide: true, revision: '3.0' }),
        ]
        for (const call of calls) {
            const { service, store } = createWriteService(locked)
            await expect(call(service)).rejects.toMatchObject({ code: 'BLOG_POST_CONFLICT', statusCode: 409 })
            expectNoWrites(store)
        }
    })

    test('작업본을 버린 뒤 다시 만든 같은 번호(ABA)도 posts.revision 이 올라 있어 충돌한다', async () => {
        const { service } = createWriteService({ post: { ...PUBLISHED_POST, revision: 4 }, draft: createLockedDraft() })

        await expect(service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.4', force: false })).rejects.toMatchObject({
            code: 'BLOG_POST_CONFLICT',
        })
    })

    test('force 면 revision 이 달라도 지금 상태 기준으로 덮어쓴다', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft() })

        const result = await service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '1.0', force: true })

        expect(result!.revision).toBe('3.5')
        expect(store.updatePostDraft.mock.calls[0][0].revision).toBe(4)
    })

    test('잠근 뒤의 조건부 갱신이 0행이면 409 로 끝낸다(방어)', async () => {
        const inPlace = createWriteService({ post: DRAFT_POST, draft: null }, { isWriteApplied: false })
        await expect(inPlace.service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.0', force: false })).rejects.toMatchObject({
            code: 'BLOG_POST_CONFLICT',
        })
        expect(inPlace.store.replacePostTags).not.toHaveBeenCalled()

        const draft = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft() }, { isWriteApplied: false })
        await expect(draft.service.saveDraft(LOCKED_POST_ID, { ...CONTENT, revision: '3.4', force: false })).rejects.toMatchObject({
            code: 'BLOG_POST_CONFLICT',
        })
    })

    test('없는 글은 모든 쓰기 메서드가 null 을 준다', async () => {
        const { service, db } = createWriteService(null)

        expect(await service.saveDraft(999, { ...CONTENT, revision: '0.0', force: false })).toBeNull()
        expect(await service.discardDraft(999)).toBeNull()
        expect(await service.publish(999, { content: CONTENT, revision: '0.0', force: false })).toBeNull()
        expect(await service.unpublish(999, { content: CONTENT, revision: '0.0', force: false })).toBeNull()
        expect(await service.update(999, { title: 'Updated' })).toBeNull()
        expect(db.runLockedPostWrite).toHaveBeenCalledTimes(5)
        expect(db.runLockedPostWrite.mock.calls[0][0]).toBe(999)
    })
})

describe('글 쓰기 · 발행(POST /posts/:id/publish)', () => {
    test('draft → 발행: 시각이 없으면 now, 내용 · isPublished · updated_at 을 쓰고 revision 을 올린다', async () => {
        const { service, store } = createWriteService({ post: DRAFT_POST, draft: null })

        const result = await service.publish(LOCKED_POST_ID, { content: CONTENT, revision: '3.0', force: false })

        expect(result).toEqual({ postId: LOCKED_POST_ID, status: 'published', publishedAt: NOW, revision: '4.0' })
        expect(store.updatePost).toHaveBeenCalledWith({
            postId: LOCKED_POST_ID,
            revision: 3,
            changes: { ...CONTENT_VALUES, isPublished: true, publishedAt: NOW, updatedAt: NOW },
            notPublishedAt: undefined,
        })
        expect(store.replacePostTags).toHaveBeenCalledWith(LOCKED_POST_ID, [3, 7])
    })

    test('draft → 발행: 예전에 공개됐던 글(published_at <= now)은 첫 공개 시각을 보존한다', async () => {
        const { service } = createWriteService({ post: { ...DRAFT_POST, publishedAt: PAST }, draft: null })

        expect(await service.publish(LOCKED_POST_ID, { content: CONTENT, revision: '3.0', force: false })).toMatchObject({
            status: 'published',
            publishedAt: PAST,
        })
    })

    test('draft → 예약: 미래 시각이면 scheduled 다', async () => {
        const { service, store } = createWriteService({ post: DRAFT_POST, draft: null })

        const result = await service.publish(LOCKED_POST_ID, { content: CONTENT, publishedAt: FUTURE, revision: '3.0', force: false })

        expect(result).toMatchObject({ status: 'scheduled', publishedAt: FUTURE })
        expect(updatePostCall(store).changes).toMatchObject({ isPublished: true, publishedAt: FUTURE, updatedAt: NOW })
    })

    test('scheduled → 시각 변경: 새 시각으로 바꾸고, 지난 시각이면 바로 published 다', async () => {
        const later = new Date('2026-12-28T00:00:00Z')
        const rescheduled = createWriteService({ post: SCHEDULED_POST, draft: null })
        expect(
            await rescheduled.service.publish(LOCKED_POST_ID, { content: CONTENT, publishedAt: later, revision: '3.0', force: false }),
        ).toMatchObject({
            status: 'scheduled',
            publishedAt: later,
        })

        const backdated = createWriteService({ post: SCHEDULED_POST, draft: null })
        expect(await backdated.service.publish(LOCKED_POST_ID, { content: CONTENT, publishedAt: PAST, revision: '3.0', force: false })).toMatchObject(
            {
                status: 'published',
                publishedAt: PAST,
            },
        )
    })

    test('scheduled → 지금 발행: 시각이 없거나 null 이면 now 다', async () => {
        for (const publishedAt of [undefined, null]) {
            const { service } = createWriteService({ post: SCHEDULED_POST, draft: null })
            expect(await service.publish(LOCKED_POST_ID, { content: CONTENT, publishedAt, revision: '3.0', force: false })).toMatchObject({
                status: 'published',
                publishedAt: NOW,
            })
        }
    })

    test('published → 변경 발행: 공개 시각을 보존하고 작업본을 지운다', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft() })

        const result = await service.publish(LOCKED_POST_ID, { content: CONTENT, revision: '3.4', force: false })

        expect(result).toEqual({ postId: LOCKED_POST_ID, status: 'published', publishedAt: PAST, revision: '4.0' })
        expect(updatePostCall(store).changes).toMatchObject({ ...CONTENT_VALUES, publishedAt: PAST, updatedAt: NOW })
        expect(store.deletePostDraft).toHaveBeenCalledWith(LOCKED_POST_ID)
    })

    test('published → 변경 발행: now 이하 입력은 받고 미래 시각은 VALIDATION_ERROR 다', async () => {
        const accepted = createWriteService({ post: PUBLISHED_POST, draft: null })
        const earlier = new Date('2026-11-01T00:00:00Z')
        expect(
            await accepted.service.publish(LOCKED_POST_ID, { content: CONTENT, publishedAt: earlier, revision: '3.0', force: false }),
        ).toMatchObject({
            publishedAt: earlier,
        })

        const rejected = createWriteService({ post: PUBLISHED_POST, draft: null })
        await expect(
            rejected.service.publish(LOCKED_POST_ID, { content: CONTENT, publishedAt: FUTURE, revision: '3.0', force: false }),
        ).rejects.toMatchObject({ code: 'VALIDATION_ERROR' })
        expectNoWrites(rejected.store)
    })

    test('발행은 엄격하게 검증한다: 공백 제목 · 공백 본문 · 카테고리 없음은 VALIDATION_ERROR, 없는 카테고리는 404', async () => {
        for (const content of [
            { ...CONTENT, title: ' ' },
            { ...CONTENT, description: '\n\t' },
            { ...CONTENT, categoryId: null },
        ]) {
            const { service, store } = createWriteService({ post: DRAFT_POST, draft: null })
            await expect(service.publish(LOCKED_POST_ID, { content, revision: '3.0', force: false })).rejects.toMatchObject({
                code: 'VALIDATION_ERROR',
            })
            expectNoWrites(store)
        }

        const { service, store } = createWriteService({ post: DRAFT_POST, draft: null })
        await expect(
            service.publish(LOCKED_POST_ID, { content: { ...CONTENT, categoryId: MISSING_CATEGORY_ID }, revision: '3.0', force: false }),
        ).rejects.toMatchObject({ code: 'BLOG_CATEGORY_NOT_FOUND', statusCode: 404 })
        expectNoWrites(store)
    })

    test('발행 시각이 2000-01-01 이전이거나 now + 366일 뒤면 VALIDATION_ERROR 다', async () => {
        for (const publishedAt of [BEFORE_2000, AFTER_366_DAYS]) {
            const { service } = createWriteService({ post: DRAFT_POST, draft: null })
            await expect(service.publish(LOCKED_POST_ID, { content: CONTENT, publishedAt, revision: '3.0', force: false })).rejects.toMatchObject({
                code: 'VALIDATION_ERROR',
            })
        }
    })
})

describe('글 쓰기 · 발행 취소(POST /posts/:id/unpublish)', () => {
    test('scheduled → 예약 취소: 초안이 되고 미래 published_at 을 지운다', async () => {
        const { service, store } = createWriteService({ post: SCHEDULED_POST, draft: null })

        const result = await service.unpublish(LOCKED_POST_ID, { content: CONTENT, revision: '3.0', force: false })

        expect(result).toEqual({ postId: LOCKED_POST_ID, status: 'draft', revision: '4.0' })
        expect(updatePostCall(store).changes).toEqual({ ...CONTENT_VALUES, isPublished: false, publishedAt: null, updatedAt: NOW })
    })

    test('published → 발행 취소: 첫 공개 시각을 보존하고 요청 content 로 본행을 쓴 뒤 작업본을 지운다', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft() })

        const result = await service.unpublish(LOCKED_POST_ID, { content: CONTENT, revision: '3.4', force: false })

        expect(result).toEqual({ postId: LOCKED_POST_ID, status: 'draft', revision: '4.0' })
        expect(updatePostCall(store).changes).toEqual({ ...CONTENT_VALUES, isPublished: false, publishedAt: PAST, updatedAt: NOW })
        expect(store.replacePostTags).toHaveBeenCalledWith(LOCKED_POST_ID, [3, 7])
        expect(store.deletePostDraft).toHaveBeenCalledWith(LOCKED_POST_ID)
    })

    test('이미 draft 면 내용만 저장한다(시각 그대로)', async () => {
        const { service, store } = createWriteService({ post: { ...DRAFT_POST, publishedAt: PAST }, draft: null })

        await service.unpublish(LOCKED_POST_ID, { content: CONTENT, revision: '3.0', force: false })

        expect(updatePostCall(store).changes).toMatchObject({ ...CONTENT_VALUES, isPublished: false, publishedAt: PAST })
    })

    test('발행 취소는 느슨하게 검증한다', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: null })

        expect(await service.unpublish(LOCKED_POST_ID, { content: LOOSE_CONTENT, revision: '3.0', force: false })).toMatchObject({ status: 'draft' })
        expect(updatePostCall(store).changes).toMatchObject({ title: '', categoryId: null })
    })
})

describe('글 쓰기 · 작업본 버리기(DELETE /posts/:id/draft)', () => {
    test('published → 버리기: 작업본을 지우고 posts.revision 만 올린다(updated_at · published_at 그대로)', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft() })

        const result = await service.discardDraft(LOCKED_POST_ID)

        expect(result).toEqual({ postId: LOCKED_POST_ID, discarded: true, revision: '4.0' })
        expect(store.deletePostDraft).toHaveBeenCalledWith(LOCKED_POST_ID)
        expect(store.updatePost).toHaveBeenCalledWith({ postId: LOCKED_POST_ID, revision: 3, changes: {} })
    })

    test('작업본이 없으면 discarded false 이고 아무것도 쓰지 않는다(멱등)', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: null })

        expect(await service.discardDraft(LOCKED_POST_ID)).toEqual({ postId: LOCKED_POST_ID, discarded: false, revision: '3.0' })
        expectNoWrites(store)
    })
})

describe('글 쓰기 · 플래그 변경(PUT /posts/:id 의 isNotice · isHide · isComment)', () => {
    test('플래그만 바꾸면 updated_at · published_at 이 그대로이고 revision 만 올라 작업본은 isStale 이 된다', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft() })

        const result = await service.update(LOCKED_POST_ID, { isNotice: true })

        expect(result).toEqual({ postId: LOCKED_POST_ID, status: 'published', publishedAt: PAST, revision: '4.4' })
        const changes = updatePostCall(store).changes
        expect(changes.isNotice).toBe(true)
        expect(changes.updatedAt).toBeUndefined()
        expect(changes.publishedAt).toBeUndefined()
        expect(changes.isPublished).toBeUndefined()
        expect(changes.title).toBeUndefined()
        expect(store.replacePostTags).not.toHaveBeenCalled()
        expect(store.deletePostDraft).not.toHaveBeenCalled()
    })

    test('admin 숨김 토글(update { isHide })도 같은 규칙이고 엄격 검증을 하지 않는다', async () => {
        const { service, store } = createWriteService({ post: { ...PUBLISHED_POST, title: '' }, draft: null })

        expect(await service.update(LOCKED_POST_ID, { isHide: true })).toMatchObject({ status: 'published', revision: '4.0' })
        expect(updatePostCall(store).changes).toMatchObject({ isHide: true })
        expect(updatePostCall(store).changes.updatedAt).toBeUndefined()
        expect(updatePostCall(store).changes.isPublished).toBeUndefined()
    })
})

describe('글 쓰기 · 레거시 PUT /posts/:id 하위 호환(옛 bblog)', () => {
    test('발행 글 수정(isPublished:true + 전체 내용): 공개본을 바로 고치고 시각은 그대로, updated_at = now', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: null })

        const result = await service.update(LOCKED_POST_ID, { ...LEGACY_BODY, isPublished: true })

        expect(result).toEqual({ postId: LOCKED_POST_ID, status: 'published', publishedAt: PAST, revision: '4.0' })
        const changes = updatePostCall(store).changes
        expect(changes).toMatchObject({ title: '옛 제목', description: '옛 본문', categoryId: EXISTING_CATEGORY_ID, updatedAt: NOW })
        expect(changes.isPublished).toBeUndefined()
        expect(changes.publishedAt).toBeUndefined()
        expect(store.replacePostTags).toHaveBeenCalledWith(LOCKED_POST_ID, [7])
    })

    test('발행 글에서 임시저장(isPublished:false): 비공개로 내려가고 첫 공개 시각을 보존한다', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft() })

        const result = await service.update(LOCKED_POST_ID, { ...LEGACY_BODY, isPublished: false })

        expect(result).toEqual({ postId: LOCKED_POST_ID, status: 'draft', publishedAt: PAST, revision: '4.0' })
        const changes = updatePostCall(store).changes
        expect(changes).toMatchObject({
            title: '옛 제목',
            description: '옛 본문',
            categoryId: EXISTING_CATEGORY_ID,
            isPublished: false,
            updatedAt: NOW,
        })
        expect(changes.publishedAt).toBeUndefined()
        expect(store.replacePostTags).toHaveBeenCalledWith(LOCKED_POST_ID, [7])
        expect(store.deletePostDraft).toHaveBeenCalledWith(LOCKED_POST_ID)
    })

    test('발행 취소에서 요청에 없는 내용은 작업본에서 합친다(태그가 null 이면 태그는 그대로)', async () => {
        const merged = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft({ categoryId: null }) })
        await merged.service.update(LOCKED_POST_ID, { isPublished: false })
        expect(updatePostCall(merged.store).changes).toMatchObject({
            title: '작업본 제목',
            description: '작업본 본문',
            categoryId: null,
            updatedAt: NOW,
        })
        expect(merged.store.replacePostTags).toHaveBeenCalledWith(LOCKED_POST_ID, [3])

        const withoutTags = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft({ tagIds: null }) })
        await withoutTags.service.update(LOCKED_POST_ID, { isPublished: false })
        expect(withoutTags.store.replacePostTags).not.toHaveBeenCalled()
    })

    test('초안 발행(isPublished:true): publish 규칙으로 시각을 채우고 엄격하게 검증한다', async () => {
        const published = createWriteService({ post: DRAFT_POST, draft: null })
        expect(await published.service.update(LOCKED_POST_ID, { ...LEGACY_BODY, isPublished: true })).toMatchObject({
            status: 'published',
            publishedAt: NOW,
        })

        const reopened = createWriteService({ post: { ...DRAFT_POST, publishedAt: PAST }, draft: null })
        expect(await reopened.service.update(LOCKED_POST_ID, { isPublished: true })).toMatchObject({ publishedAt: PAST })

        const invalid = createWriteService({ post: { ...DRAFT_POST, categoryId: null }, draft: null })
        await expect(invalid.service.update(LOCKED_POST_ID, { isPublished: true })).rejects.toMatchObject({ code: 'VALIDATION_ERROR' })
        expectNoWrites(invalid.store)
    })

    test('결과가 발행 상태면 결과 행 전체를 엄격 검증한다(공백 제목 거부)', async () => {
        const { service, store } = createWriteService({ post: PUBLISHED_POST, draft: null })

        await expect(service.update(LOCKED_POST_ID, { title: '   ' })).rejects.toMatchObject({ code: 'VALIDATION_ERROR' })
        expectNoWrites(store)
    })

    test('초안으로 남는 저장은 느슨하다: 기존 행이 카테고리 없이도 내용만 바뀐다', async () => {
        const { service, store } = createWriteService({ post: { ...DRAFT_POST, categoryId: null }, draft: null })

        expect(await service.update(LOCKED_POST_ID, { title: '제목만', isPublished: false })).toMatchObject({ status: 'draft', publishedAt: null })
        expect(updatePostCall(store).changes).toMatchObject({ title: '제목만', updatedAt: NOW })
    })

    test('공개본이 있는 글에 미래 publishedAt 은 VALIDATION_ERROR, 예약 글은 시각을 바꾼다', async () => {
        const rejected = createWriteService({ post: PUBLISHED_POST, draft: null })
        await expect(rejected.service.update(LOCKED_POST_ID, { publishedAt: FUTURE })).rejects.toMatchObject({ code: 'VALIDATION_ERROR' })

        const later = new Date('2026-12-28T00:00:00Z')
        const rescheduled = createWriteService({ post: SCHEDULED_POST, draft: null })
        expect(await rescheduled.service.update(LOCKED_POST_ID, { publishedAt: later })).toMatchObject({ status: 'scheduled', publishedAt: later })
        expect(updatePostCall(rescheduled.store).changes.updatedAt).toBeUndefined()
    })

    test('예약 글을 isPublished:false 로 내리면 미래 시각을 지운다', async () => {
        const { service } = createWriteService({ post: SCHEDULED_POST, draft: null })

        expect(await service.update(LOCKED_POST_ID, { isPublished: false })).toMatchObject({ status: 'draft', publishedAt: null })
    })

    test('revision 을 주면 충돌 검사를 하고, 주지 않으면 하지 않는다(옛 bblog)', async () => {
        const matched = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft() })
        expect(await matched.service.update(LOCKED_POST_ID, { isHide: true, revision: '3.4' })).toMatchObject({ revision: '4.4' })

        const legacy = createWriteService({ post: PUBLISHED_POST, draft: createLockedDraft() })
        expect(await legacy.service.update(LOCKED_POST_ID, { isHide: true })).toMatchObject({ revision: '4.4' })
    })

    test('없는 카테고리 · 태그: 카테고리는 404, 태그는 조용히 뺀다', async () => {
        const missing = createWriteService({ post: PUBLISHED_POST, draft: null })
        await expect(missing.service.update(LOCKED_POST_ID, { categoryId: MISSING_CATEGORY_ID })).rejects.toMatchObject({
            code: 'BLOG_CATEGORY_NOT_FOUND',
        })

        const tags = createWriteService({ post: PUBLISHED_POST, draft: null })
        await tags.service.update(LOCKED_POST_ID, { tagIds: [9, 3, 3] })
        expect(tags.store.replacePostTags).toHaveBeenCalledWith(LOCKED_POST_ID, [3])
    })
})
