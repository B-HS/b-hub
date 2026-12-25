import { expect, test } from 'bun:test'
import { createSessionCookie } from '../session'
import { BLOG_ORIGIN, FOREIGN_ORIGIN } from './request'
import { useHub } from './server'

/** The addresses of the applications while developing, when no domain is shared. */
const [BLOG, RESUME] = ['http://localhost:4101', 'http://localhost:4104']
/** The names of cookies only say that they are secure when the server uses HTTPS. */
const COOKIE = createSessionCookie('admin').replace('__Secure-', '')

const getHub = useHub({ environment: { BASE_URL: 'http://localhost:9999', COOKIE_DOMAIN: '', TRUSTED_ORIGINS: `${BLOG},${RESUME}` } })

const ask = async (origin: string, path: string, method = 'GET') =>
    (await getHub().request(path, { method, origin, headers: { cookie: COOKIE }, ...(method === 'GET' ? {} : { json: {} }) })).status

test('TRUSTED_ORIGINS 에 적은 사이트가 맡은 관리 기능을 쓴다', async () => {
    for (const path of ['posts/counts', 'posts/1', 'site-settings']) expect([path, await ask(BLOG, `/api/blog/admin/${path}`)]).toEqual([path, 200])
    expect(await ask(BLOG, '/api/blog/posts', 'POST')).toBe(200)
    expect(await ask(RESUME, '/api/resume/web', 'PATCH')).toBe(400)
})

test('나머지 관리 기능과 적지 않은 출처는 막는다', async () => {
    for (const path of ['/api/logs', '/api/auth/admin/list-users']) expect([path, await ask(BLOG, path)]).toEqual([path, 403])
    expect(await ask(BLOG, '/api/weather/keys/1/limit', 'PATCH')).toBe(403)
    for (const origin of ['http://localhost:4999', 'https://localhost:4101', BLOG_ORIGIN, FOREIGN_ORIGIN]) {
        expect([origin, await ask(origin, '/api/blog/admin/posts/counts')]).toEqual([origin, 403])
        expect([origin, await ask(origin, '/api/resume/web', 'PATCH')]).toEqual([origin, 403])
    }
})
