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
    insertPost: mock(() => Promise.resolve({ postId: 2 })),
    updatePost: mock(() => Promise.resolve({ postId: 1 })),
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

        const result = await service.getById(1)
        expect(result).not.toBeNull()
        expect(result!.post.postId).toBe(1)
        expect(result!.prev!.postId).toBe(0)
        expect(result!.next).toBeNull()
        expect(db.incrementViews).toHaveBeenCalledWith(1)
    })

    test('getById는 존재하지 않는 게시글에 null을 반환한다', async () => {
        const { db, service } = createService()

        const result = await service.getById(999)
        expect(result).toBeNull()
        expect(db.incrementViews).not.toHaveBeenCalled()
    })

    test('create는 게시글을 생성한다', async () => {
        const { db, service } = createService()

        const result = await service.create({
            title: 'New Post',
            description: 'Content',
            categoryId: 1,
            tagIds: [1, 2],
            isPublished: true,
        })
        expect(result.postId).toBe(2)
        expect(db.insertPost).toHaveBeenCalledWith({
            title: 'New Post',
            description: 'Content',
            categoryId: 1,
            tagIds: [1, 2],
            isPublished: true,
        })
    })

    test('update는 게시글을 수정한다', async () => {
        const { service } = createService()

        const result = await service.update(1, { title: 'Updated' })
        expect(result).not.toBeNull()
        expect(result!.postId).toBe(1)
    })

    test('update는 존재하지 않는 게시글에 null을 반환한다', async () => {
        const { service } = createService()

        const result = await service.update(999, { title: 'Updated' })
        expect(result).toBeNull()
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

        await expect(service.getById(1)).rejects.toThrow('DB connection failed')
    })

    test('getByIdWithoutView는 게시글 행을 반환하되 조회수를 증가시키지 않는다', async () => {
        const { db, service } = createService()

        const result = await service.getByIdWithoutView(1)
        expect(result).not.toBeNull()
        expect(result!.postId).toBe(1)
        expect(db.getPostById).toHaveBeenCalledWith(1, { includeDraftFlag: false })
        expect(db.incrementViews).not.toHaveBeenCalled()
    })

    test('getByIdWithoutView는 존재하지 않는 게시글에 null을 반환한다', async () => {
        const { service } = createService()

        expect(await service.getByIdWithoutView(999)).toBeNull()
    })

    test('update는 존재 확인에 전체 조회 대신 id 조회만 사용한다', async () => {
        const { db, service } = createService()

        await service.update(1, { title: 'Updated' })

        expect(db.getPostIdById).toHaveBeenCalledWith(1)
        expect(db.getPostById).not.toHaveBeenCalled()
        expect(db.updatePost).toHaveBeenCalledWith(1, { title: 'Updated' })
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
