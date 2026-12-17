import { describe, expect, test, mock } from 'bun:test'
import { Hono } from 'hono'
import { createAdminRoute } from '../../../route/blog/admin'
import { createSiteLinkService, createSiteLinkVersion } from '../../../service/domain/blog/site-link'
import { createSiteSettingsService, createSiteSettingsVersion } from '../../../service/domain/blog/site-settings'

const SITE_LINK_ROWS = [
    { id: 1, slug: 'github', section: 'about', label: '깃허브', href: 'https://github.com/B-HS', icon: 'github', sortOrder: 10, isHide: false },
    { id: 2, slug: 'storage', section: 'tools', label: '스토리지', href: 'https://storage.gumyo.net', icon: 'box', sortOrder: 10, isHide: true },
]

const createSiteLinkMockService = () =>
    createSiteLinkService({
        db: {
            getVisibleSiteLinks: mock(async () => SITE_LINK_ROWS.filter((row) => !row.isHide)),
            listSiteLinks: mock(async () => SITE_LINK_ROWS),
            runLockedSiteLinkWrite: mock(async (write) =>
                write(SITE_LINK_ROWS, {
                    deleteSiteLinks: mock(async () => {}),
                    updateSiteLink: mock(async () => {}),
                    insertSiteLinks: mock(async () => {}),
                    listSiteLinks: mock(async () => SITE_LINK_ROWS),
                }),
            ),
        },
        now: () => new Date('2026-12-17T00:00:00.000Z'),
        createSlugSuffix: () => 'abcd1234',
    })

const SITE_PROFILE = {
    name: 'Hyunseok Byun',
    handle: '@B-HS',
    roleLabel: 'Frontend Developer',
    tagline: '잡식성 개발자',
    logBio: 'テッテレー',
    startedOn: '2023-04-01',
    location: 'South Korea @ Seoul',
}

const createSiteSettingsMockService = () =>
    createSiteSettingsService({
        db: {
            getSiteProfile: mock(async () => SITE_PROFILE),
            getVisibleSiteLinks: mock(async () => SITE_LINK_ROWS.filter((row) => !row.isHide)),
            listSiteLinks: mock(async () => SITE_LINK_ROWS),
            runLockedSiteSettingsWrite: mock(async (write) =>
                write(
                    { profile: SITE_PROFILE, links: SITE_LINK_ROWS },
                    {
                        deleteSiteLinks: mock(async () => {}),
                        updateSiteLink: mock(async () => {}),
                        insertSiteLinks: mock(async () => {}),
                        listSiteLinks: mock(async () => SITE_LINK_ROWS),
                        getSiteProfile: mock(async () => SITE_PROFILE),
                        insertSiteProfile: mock(async () => {}),
                        updateSiteProfile: mock(async () => {}),
                    },
                ),
            ),
        },
        now: () => new Date('2026-12-17T00:00:00.000Z'),
        createSlugSuffix: () => 'abcd1234',
    })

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
    siteLinkService: createSiteLinkMockService(),
    siteSettingsService: createSiteSettingsMockService(),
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

describe('/blog/admin/site-links', () => {
    const SITE_LINK_REQUEST = {
        version: createSiteLinkVersion(SITE_LINK_ROWS),
        about: [{ id: 1, label: '깃허브', href: 'https://github.com/B-HS', icon: 'github', isHide: false }],
        tools: [{ id: 2, label: '스토리지', href: 'https://storage.gumyo.net', icon: 'box', isHide: true }],
    }
    const put = (app: Hono, body: unknown) =>
        app.request('/blog/admin/site-links', { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) })

    test('관리자 GET 은 숨김을 포함한 두 구역과 version 을 준다', async () => {
        const { app } = createApp()

        const res = await app.request('/blog/admin/site-links')

        expect(res.status).toBe(200)
        const body = await res.json()
        expect(Object.keys(body.data)).toEqual(['about', 'tools', 'version'])
        expect(body.data.tools[0]).toMatchObject({ id: 2, isHide: true })
        expect(body.data.version).toBe(createSiteLinkVersion(SITE_LINK_ROWS))
    })

    test('관리자 PUT 은 GET 과 같은 모양을 준다', async () => {
        const { app } = createApp()

        const res = await put(app, SITE_LINK_REQUEST)

        expect(res.status).toBe(200)
        expect(Object.keys((await res.json()).data)).toEqual(['about', 'tools', 'version'])
    })

    test('비로그인은 401, 비admin 은 403 이고 서비스를 부르지 않는다', async () => {
        const guest = createMockDeps()
        guest.getSession = mock(() => Promise.resolve(null))
        const user = createMockDeps()
        user.getSession = mock(() => Promise.resolve({ user: { id: 'user-1', role: 'user' } }))

        expect((await createApp(guest).app.request('/blog/admin/site-links')).status).toBe(401)
        expect((await put(createApp(guest).app, SITE_LINK_REQUEST)).status).toBe(401)
        expect((await createApp(user).app.request('/blog/admin/site-links')).status).toBe(403)
        expect((await put(createApp(user).app, SITE_LINK_REQUEST)).status).toBe(403)
    })

    test('version 이 다르면 409 BLOG_SITE_LINK_CONFLICT', async () => {
        const res = await put(createApp().app, { ...SITE_LINK_REQUEST, version: 'stale' })

        expect(res.status).toBe(409)
        expect((await res.json()).error.code).toBe('BLOG_SITE_LINK_CONFLICT')
    })

    test('tools 의 mailto · 중복 id 는 400 이다', async () => {
        const { app } = createApp()
        const mailtoTool = { ...SITE_LINK_REQUEST.tools[0], href: 'mailto:hs@gumyo.net' }

        expect((await put(app, { ...SITE_LINK_REQUEST, tools: [mailtoTool] })).status).toBe(400)
        expect((await put(app, { ...SITE_LINK_REQUEST, about: [...SITE_LINK_REQUEST.about, SITE_LINK_REQUEST.tools[0]] })).status).toBe(400)
    })
})

describe('/blog/admin/site-settings', () => {
    const SITE_SETTINGS_REQUEST = {
        version: createSiteSettingsVersion(SITE_PROFILE, SITE_LINK_ROWS),
        profile: SITE_PROFILE,
        about: [{ id: 1, label: '깃허브', href: 'https://github.com/B-HS', icon: 'github', isHide: false }],
        tools: [{ id: 2, label: '스토리지', href: 'https://storage.gumyo.net', icon: 'box', isHide: true }],
    }
    const put = (app: Hono, body: unknown) =>
        app.request('/blog/admin/site-settings', { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) })

    test('관리자 GET 은 version · 프로필 · 숨김 포함 두 구역을 준다', async () => {
        const res = await createApp().app.request('/blog/admin/site-settings')

        expect(res.status).toBe(200)
        const body = await res.json()
        expect(Object.keys(body.data)).toEqual(['version', 'profile', 'about', 'tools'])
        expect(body.data.profile).toEqual(SITE_PROFILE)
        expect(body.data.tools[0]).toMatchObject({ id: 2, isHide: true })
        expect(body.data.version).toBe(createSiteSettingsVersion(SITE_PROFILE, SITE_LINK_ROWS))
    })

    test('관리자 PUT 은 GET 과 같은 모양을 준다', async () => {
        const res = await put(createApp().app, SITE_SETTINGS_REQUEST)

        expect(res.status).toBe(200)
        expect(Object.keys((await res.json()).data)).toEqual(['version', 'profile', 'about', 'tools'])
    })

    test('비로그인은 401, 비admin 은 403 이다', async () => {
        const guest = createMockDeps()
        guest.getSession = mock(() => Promise.resolve(null))
        const user = createMockDeps()
        user.getSession = mock(() => Promise.resolve({ user: { id: 'user-1', role: 'user' } }))

        expect((await createApp(guest).app.request('/blog/admin/site-settings')).status).toBe(401)
        expect((await put(createApp(guest).app, SITE_SETTINGS_REQUEST)).status).toBe(401)
        expect((await createApp(user).app.request('/blog/admin/site-settings')).status).toBe(403)
        expect((await put(createApp(user).app, SITE_SETTINGS_REQUEST)).status).toBe(403)
    })

    test('version 이 다르면 409 BLOG_SITE_LINK_CONFLICT 이고 링크 전용 version 도 통하지 않는다', async () => {
        const res = await put(createApp().app, { ...SITE_SETTINGS_REQUEST, version: createSiteLinkVersion(SITE_LINK_ROWS) })

        expect(res.status).toBe(409)
        expect((await res.json()).error.code).toBe('BLOG_SITE_LINK_CONFLICT')
    })

    test('프로필 검증 실패 · 프로필 누락 · 중복 링크 id 는 400 이다', async () => {
        const { app } = createApp()
        const { profile: _profile, ...withoutProfile } = SITE_SETTINGS_REQUEST

        expect((await put(app, { ...SITE_SETTINGS_REQUEST, profile: { ...SITE_PROFILE, startedOn: '2023-02-30' } })).status).toBe(400)
        expect((await put(app, { ...SITE_SETTINGS_REQUEST, profile: { ...SITE_PROFILE, tagline: '줄\n바꿈' } })).status).toBe(400)
        expect((await put(app, withoutProfile)).status).toBe(400)
        expect((await put(app, { ...SITE_SETTINGS_REQUEST, about: [...SITE_SETTINGS_REQUEST.about, SITE_SETTINGS_REQUEST.tools[0]] })).status).toBe(
            400,
        )
    })
})
