import { describe, expect, mock, test } from 'bun:test'
import { Hono } from 'hono'
import { createAdminRoute } from '../../../page/admin'
import { createToolsRoute } from '../../../page/admin/pages/tools'
import { issueCsrfToken } from '../../../page/admin/csrf'
import { SITE_TOOL_ICONS } from '../../../lib/site-tool-icon'
import { mockAdmin, mockUser, sessionOf, stubAdminDb } from './helpers'

const CSRF_SECRET = 'test-csrf-secret'

const sampleTools = [
    {
        id: 1,
        slug: 'storage',
        section: 'tools',
        label: 'Storage',
        href: 'https://storage.example.com',
        icon: 'box',
        sortOrder: 10,
        isHide: false,
        createdAt: new Date(),
        updatedAt: new Date(),
    },
    {
        id: 2,
        slug: 'mail',
        section: 'tools',
        label: 'Mail',
        href: 'https://mail.example.com',
        icon: 'mail',
        sortOrder: 20,
        isHide: true,
        createdAt: new Date(),
        updatedAt: new Date(),
    },
    {
        id: 3,
        slug: 'cal',
        section: 'tools',
        label: 'Calendar',
        href: 'https://cal.example.com',
        icon: 'calendar',
        sortOrder: 30,
        isHide: false,
        createdAt: new Date(),
        updatedAt: new Date(),
    },
]

const createApp = (overrides: Parameters<typeof stubAdminDb>[0] = {}, user: typeof mockAdmin | typeof mockUser | null = mockAdmin) => {
    const app = new Hono()
    app.route(
        '/admin/blog/tools',
        createToolsRoute({ getSession: sessionOf(user), adminDb: stubAdminDb({ listSiteTools: () => Promise.resolve(sampleTools), ...overrides }) }),
    )
    return app
}

const post = (app: Hono, path: string, body: Record<string, string> = {}) =>
    app.request(`/admin/blog/tools${path}`, { method: 'POST', body: new URLSearchParams(body) })

const VALID_FORM = { slug: 'drive', section: 'tools', label: 'Drive', href: 'https://drive.example.com', icon: 'cloud' }

describe('GET /admin/blog/tools', () => {
    test('목록과 추가 폼, 허용 아이콘 전부를 렌더링한다', async () => {
        const res = await createApp().request('/admin/blog/tools')
        expect(res.status).toBe(200)
        const html = await res.text()
        for (const text of ['Storage', 'Mail', 'Calendar', 'https://storage.example.com', '새 툴']) expect(html).toContain(text)
        for (const icon of SITE_TOOL_ICONS) expect(html).toContain(`value="${icon}"`)
    })

    test('숨김 상태를 배지로 보여 주고 hide 버튼 라벨이 뒤집힌다', async () => {
        const html = await (await createApp().request('/admin/blog/tools')).text()
        expect(html).toContain('>hidden<')
        expect(html).toContain('>visible<')
        expect(html).toContain('>show<')
        expect(html).toContain('>hide<')
    })

    test('맨 위 행에는 up 이, 맨 아래 행에는 down 이 없다', async () => {
        const html = await (await createApp().request('/admin/blog/tools')).text()
        expect(html).not.toContain('/admin/blog/tools/1/up')
        expect(html).toContain('/admin/blog/tools/1/down')
        expect(html).toContain('/admin/blog/tools/3/up')
        expect(html).not.toContain('/admin/blog/tools/3/down')
    })

    test('수정 링크와 삭제 확인 폼이 있다', async () => {
        const html = await (await createApp().request('/admin/blog/tools')).text()
        expect(html).toContain('href="/admin/blog/tools/1/edit"')
        expect(html).toContain('/admin/blog/tools/1/delete')
        expect(html).toContain('data-confirm')
    })

    test('빈 목록이면 빈 안내를 보여 준다', async () => {
        const html = await (await createApp({ listSiteTools: () => Promise.resolve([]) }).request('/admin/blog/tools')).text()
        expect(html).toContain('데이터가 없습니다.')
    })

    test('flash 쿼리를 배너로 보여 준다', async () => {
        const html = await (await createApp().request('/admin/blog/tools?flash=err&code=conflict')).text()
        expect(html).toContain('이미 존재하거나 충돌하는 값입니다.')
    })
})

describe('POST /admin/blog/tools (추가)', () => {
    test('유효한 입력은 insertSiteTool 을 호출하고 303 으로 돌아간다', async () => {
        const insertSiteTool = mock(() => Promise.resolve({ success: true as const }))
        const res = await post(createApp({ insertSiteTool }), '', { ...VALID_FORM, label: '  Drive  ' })
        expect(res.status).toBe(303)
        expect(res.headers.get('location')).toBe('/admin/blog/tools?flash=ok')
        expect(insertSiteTool).toHaveBeenCalledWith(VALID_FORM)
    })

    test('http 주소는 거부한다', async () => {
        const insertSiteTool = mock(() => Promise.resolve({ success: true as const }))
        const res = await post(createApp({ insertSiteTool }), '', { ...VALID_FORM, href: 'http://drive.example.com' })
        expect(res.headers.get('location')).toBe('/admin/blog/tools?flash=err&code=validation')
        expect(insertSiteTool).not.toHaveBeenCalled()
    })

    test('javascript: 와 상대 경로와 빈 주소는 거부한다', async () => {
        const insertSiteTool = mock(() => Promise.resolve({ success: true as const }))
        const app = createApp({ insertSiteTool })
        for (const href of ['javascript:alert(1)', '/relative', '', 'https://']) await post(app, '', { ...VALID_FORM, href })
        expect(insertSiteTool).not.toHaveBeenCalled()
    })

    test('허용 목록 밖 아이콘은 거부한다', async () => {
        const insertSiteTool = mock(() => Promise.resolve({ success: true as const }))
        const res = await post(createApp({ insertSiteTool }), '', { ...VALID_FORM, icon: 'rocket' })
        expect(res.headers.get('location')).toContain('code=validation')
        expect(insertSiteTool).not.toHaveBeenCalled()
    })

    test('slug 형식이 틀리거나 라벨이 비면 거부한다', async () => {
        const insertSiteTool = mock(() => Promise.resolve({ success: true as const }))
        const app = createApp({ insertSiteTool })
        await post(app, '', { ...VALID_FORM, slug: 'Bad Slug' })
        await post(app, '', { ...VALID_FORM, slug: 'a'.repeat(51) })
        await post(app, '', { ...VALID_FORM, label: '   ' })
        expect(insertSiteTool).not.toHaveBeenCalled()
    })

    test('slug 가 겹치면 conflict 오류 flash 로 돌려보낸다', async () => {
        const insertSiteTool = mock(() => Promise.resolve({ success: false as const, reason: 'conflict' as const }))
        const res = await post(createApp({ insertSiteTool }), '', VALID_FORM)
        expect(res.status).toBe(303)
        expect(res.headers.get('location')).toBe('/admin/blog/tools?flash=err&code=conflict')
    })
})

describe('Tools section(about · tools)', () => {
    const aboutRow = { ...sampleTools[0], id: 9, slug: 'github', section: 'about', label: 'GitHub', href: 'https://github.com/B-HS', icon: 'github' }

    test('section 선택과 열을 그리고, up · down 은 같은 section 안에서만 보인다', async () => {
        const html = await (await createApp({ listSiteTools: () => Promise.resolve([aboutRow, ...sampleTools]) }).request('/admin/blog/tools')).text()
        expect(html).toContain('name="section"')
        expect(html).toContain('value="about"')
        expect(html).not.toContain('/admin/blog/tools/9/up')
        expect(html).not.toContain('/admin/blog/tools/9/down')
        expect(html).not.toContain('/admin/blog/tools/1/up')
    })

    test('mailto 는 about 에서만 받는다', async () => {
        const insertSiteTool = mock(() => Promise.resolve({ success: true as const }))
        const app = createApp({ insertSiteTool })
        const email = { ...VALID_FORM, slug: 'email', href: 'mailto:hs@gumyo.net', icon: 'mail' }
        expect((await post(app, '', { ...email, section: 'tools' })).headers.get('location')).toContain('code=validation')
        expect((await post(app, '', { ...email, section: 'about', href: 'mailto:' })).headers.get('location')).toContain('code=validation')
        expect((await post(app, '', { ...email, section: 'about' })).headers.get('location')).toBe('/admin/blog/tools?flash=ok')
        expect(insertSiteTool.mock.calls).toEqual([[{ ...email, section: 'about' }]])
    })

    test('허용 목록 밖 section 은 거부한다', async () => {
        const insertSiteTool = mock(() => Promise.resolve({ success: true as const }))
        const res = await post(createApp({ insertSiteTool }), '', { ...VALID_FORM, section: 'footer' })
        expect(res.headers.get('location')).toContain('code=validation')
        expect(insertSiteTool).not.toHaveBeenCalled()
    })
})

describe('GET /admin/blog/tools/:id/edit', () => {
    test('현재 값이 채워진 수정 폼을 렌더링한다', async () => {
        const getSiteTool = mock(() => Promise.resolve(sampleTools[1]))
        const res = await createApp({ getSiteTool }).request('/admin/blog/tools/2/edit')
        expect(res.status).toBe(200)
        const html = await res.text()
        expect(getSiteTool).toHaveBeenCalledWith(2)
        expect(html).toContain('value="mail"')
        expect(html).toContain('value="https://mail.example.com"')
        expect(html).toMatch(/<option value="mail"[^>]*selected/)
        expect(html).toContain('action="/admin/blog/tools/2/update"')
    })

    test('없는 id 는 not_found flash 로 목록에 돌려보낸다', async () => {
        const res = await createApp().request('/admin/blog/tools/9/edit')
        expect(res.status).toBe(303)
        expect(res.headers.get('location')).toBe('/admin/blog/tools?flash=err&code=not_found')
    })
})

describe('POST /admin/blog/tools/:id/update (수정)', () => {
    test('유효한 입력은 updateSiteTool 을 호출하고 목록으로 돌아간다', async () => {
        const updateSiteTool = mock(() => Promise.resolve({ success: true as const }))
        const res = await post(createApp({ updateSiteTool }), '/2/update', VALID_FORM)
        expect(res.status).toBe(303)
        expect(res.headers.get('location')).toBe('/admin/blog/tools?flash=ok')
        expect(updateSiteTool).toHaveBeenCalledWith(2, VALID_FORM)
    })

    test('검증 실패는 수정 화면으로 돌려보낸다', async () => {
        const updateSiteTool = mock(() => Promise.resolve({ success: true as const }))
        const res = await post(createApp({ updateSiteTool }), '/2/update', { ...VALID_FORM, href: 'http://x.example.com' })
        expect(res.headers.get('location')).toBe('/admin/blog/tools/2/edit?flash=err&code=validation')
        expect(updateSiteTool).not.toHaveBeenCalled()
    })

    test('slug 충돌은 수정 화면으로, 없는 행은 목록으로 돌려보낸다', async () => {
        const conflict = await post(
            createApp({ updateSiteTool: () => Promise.resolve({ success: false as const, reason: 'conflict' as const }) }),
            '/2/update',
            VALID_FORM,
        )
        expect(conflict.headers.get('location')).toBe('/admin/blog/tools/2/edit?flash=err&code=conflict')
        const missing = await post(
            createApp({ updateSiteTool: () => Promise.resolve({ success: false as const, reason: 'not_found' as const }) }),
            '/2/update',
            VALID_FORM,
        )
        expect(missing.headers.get('location')).toBe('/admin/blog/tools?flash=err&code=not_found')
    })

    test('id 가 0 이면 호출하지 않는다', async () => {
        const updateSiteTool = mock(() => Promise.resolve({ success: true as const }))
        const res = await post(createApp({ updateSiteTool }), '/0/update', VALID_FORM)
        expect(res.headers.get('location')).toContain('code=not_found')
        expect(updateSiteTool).not.toHaveBeenCalled()
    })
})

describe('POST /admin/blog/tools/:id 액션', () => {
    test('hide 는 toggleSiteToolHide 를 호출한다', async () => {
        const toggleSiteToolHide = mock(() => Promise.resolve())
        const res = await post(createApp({ toggleSiteToolHide }), '/2/hide')
        expect(res.status).toBe(303)
        expect(res.headers.get('location')).toBe('/admin/blog/tools?flash=ok')
        expect(toggleSiteToolHide).toHaveBeenCalledWith(2)
    })

    test('delete 는 deleteSiteTool 을 호출한다', async () => {
        const deleteSiteTool = mock(() => Promise.resolve())
        const res = await post(createApp({ deleteSiteTool }), '/3/delete')
        expect(res.status).toBe(303)
        expect(deleteSiteTool).toHaveBeenCalledWith(3)
    })

    test('up · down 은 moveSiteTool 을 방향과 함께 호출한다', async () => {
        const moveSiteTool = mock(() => Promise.resolve())
        const app = createApp({ moveSiteTool })
        expect((await post(app, '/2/up')).status).toBe(303)
        expect((await post(app, '/2/down')).status).toBe(303)
        expect(moveSiteTool.mock.calls).toEqual([
            [2, 'up'],
            [2, 'down'],
        ])
    })

    test('id 가 0 이면 어떤 액션도 호출하지 않는다', async () => {
        const toggleSiteToolHide = mock(() => Promise.resolve())
        const deleteSiteTool = mock(() => Promise.resolve())
        const moveSiteTool = mock(() => Promise.resolve())
        const app = createApp({ toggleSiteToolHide, deleteSiteTool, moveSiteTool })
        for (const action of ['hide', 'delete', 'up', 'down']) await post(app, `/0/${action}`)
        expect(toggleSiteToolHide).not.toHaveBeenCalled()
        expect(deleteSiteTool).not.toHaveBeenCalled()
        expect(moveSiteTool).not.toHaveBeenCalled()
    })
})

describe('Tools 가드와 CSRF', () => {
    test('미인증은 로그인으로, 일반 사용자는 403 을 받는다', async () => {
        const anonymous = await createApp({}, null).request('/admin/blog/tools')
        expect(anonymous.status).toBe(303)
        expect(anonymous.headers.get('location')).toContain('/admin/login')
        expect((await createApp({}, mockUser).request('/admin/blog/tools')).status).toBe(403)
        expect((await post(createApp({}, mockUser), '', VALID_FORM)).status).toBe(403)
    })

    const createBundledApp = (overrides: Parameters<typeof stubAdminDb>[0] = {}) => {
        const app = new Hono()
        app.route('/admin', createAdminRoute({ getSession: sessionOf(mockAdmin), adminDb: stubAdminDb(overrides), csrfSecret: CSRF_SECRET }))
        return app
    }

    test('목록과 수정 폼의 모든 POST 폼에 _csrf 히든 토큰이 있다', async () => {
        const token = issueCsrfToken(mockAdmin.id, CSRF_SECRET)
        const app = createBundledApp({ listSiteTools: () => Promise.resolve(sampleTools), getSiteTool: () => Promise.resolve(sampleTools[0]) })
        for (const path of ['/admin/blog/tools', '/admin/blog/tools/1/edit']) {
            const html = await (await app.request(path)).text()
            const formCount = html.match(/<form method="post"/g)?.length ?? 0
            const tokenCount = html.split(`name="_csrf" value="${token}"`).length - 1
            expect(formCount).toBeGreaterThan(0)
            expect(tokenCount).toBe(formCount)
        }
    })

    test('토큰이 없거나 틀린 POST 는 어떤 변경도 하지 않고 403 이다', async () => {
        const insertSiteTool = mock(() => Promise.resolve({ success: true as const }))
        const deleteSiteTool = mock(() => Promise.resolve())
        const moveSiteTool = mock(() => Promise.resolve())
        const app = createBundledApp({ insertSiteTool, deleteSiteTool, moveSiteTool })
        const noToken = await app.request('/admin/blog/tools', { method: 'POST', body: new URLSearchParams(VALID_FORM) })
        const badToken = await app.request('/admin/blog/tools/1/delete', { method: 'POST', body: new URLSearchParams({ _csrf: 'deadbeef' }) })
        const moveNoToken = await app.request('/admin/blog/tools/1/up', { method: 'POST', body: new URLSearchParams() })
        expect([noToken.status, badToken.status, moveNoToken.status]).toEqual([403, 403, 403])
        expect(insertSiteTool).not.toHaveBeenCalled()
        expect(deleteSiteTool).not.toHaveBeenCalled()
        expect(moveSiteTool).not.toHaveBeenCalled()
    })

    test('유효한 토큰의 POST 는 303 으로 통과한다', async () => {
        const insertSiteTool = mock(() => Promise.resolve({ success: true as const }))
        const res = await createBundledApp({ insertSiteTool }).request('/admin/blog/tools', {
            method: 'POST',
            body: new URLSearchParams({ ...VALID_FORM, _csrf: issueCsrfToken(mockAdmin.id, CSRF_SECRET) }),
        })
        expect(res.status).toBe(303)
        expect(insertSiteTool).toHaveBeenCalledTimes(1)
    })
})
