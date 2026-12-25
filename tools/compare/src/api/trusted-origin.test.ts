import { expect, test } from 'bun:test'
import { BLOG_ORIGIN } from './request'
import { useHub } from './server'

const TRUSTED = ['https://mail.gumyo.net', 'https://login-only.example']

/** As in production, where the cookies are shared and more sites may sign users in. */
const getHub = useHub({ environment: { TRUSTED_ORIGINS: TRUSTED.join(',') } })

test.each(TRUSTED)('쿠키를 나누는 도메인이 있으면 TRUSTED_ORIGINS 의 %s 는 관리하지 못한다', async (origin) => {
    const ask = async (method: string, path: string, json?: unknown) =>
        (await getHub().request(path, { method, actor: 'admin', origin, json })).status
    const before = await getHub().readTables()
    const post = { title: '출처', description: '본문', categoryId: 1, isPublished: true }
    expect(await ask('POST', '/api/blog/posts', post)).toBe(403)
    expect(await ask('GET', '/api/blog/images')).toBe(403)
    expect(await ask('GET', '/api/blog/admin/posts/4')).toBe(403)
    expect(await ask('DELETE', '/api/blog/admin/users/compare-user-other')).toBe(403)
    expect(await ask('PATCH', '/api/resume/web', {})).toBe(403)
    expect(await ask('GET', '/api/blog/posts/4')).toBe(404)
    expect(await getHub().readTables()).toEqual(before)
    const signIn = { method: 'POST', origin, json: { provider: 'github', callbackURL: `${origin}/done` } }
    expect((await getHub().request('/api/auth/sign-in/social', signIn)).status).toBe(200)
    const group = { method: 'POST', actor: 'user', origin, json: { name: '그룹', color: 'bg-red-500' } } as const
    expect((await getHub().request('/api/calendar/groups', group)).status).toBeLessThan(300)
})

test('블로그는 그대로 관리한다', async () => {
    expect((await getHub().request('/api/blog/images', { actor: 'editor', origin: BLOG_ORIGIN })).status).toBe(200)
})
