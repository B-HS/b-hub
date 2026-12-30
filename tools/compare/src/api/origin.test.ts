import { describe, expect, test } from 'bun:test'
import { createSessionCookie } from '../session'
import { BLOG_ORIGIN, CONSOLE_ORIGIN, FOREIGN_ORIGIN, type ApiRequest } from './request'
import { useHub } from './server'

const FORBIDDEN = { success: false, error: { code: 'FORBIDDEN', message: '접근 권한이 없습니다' } }
const DEVICE = { 'x-device-key': 'device-key-named' }

const getHub = useHub()

const createGroup = async (options: { origin?: string; headers?: Record<string, string> }) =>
    getHub().request('/api/calendar/groups', { method: 'POST', actor: 'user', json: { name: '그룹', color: 'bg-red-500' }, ...options })

describe('쿠키로 바꾸는 요청', () => {
    test.each([CONSOLE_ORIGIN, BLOG_ORIGIN, 'https://calendar.gumyo.net', 'https://a.hyns.dev', 'https://seok.dev'])(
        '%s 에서 받는다',
        async (origin) => {
            expect((await createGroup({ origin })).status).toBeLessThan(300)
        },
    )

    test('출처가 없는 앱 서버의 요청을 받는다', async () => {
        expect((await createGroup({})).status).toBeLessThan(300)
    })

    test.each([FOREIGN_ORIGIN, 'https://evilgumyo.net', 'https://gumyo.net.evil.example', 'null', 'http://localhost:3000'])(
        '%s 에서는 거절하고 아무것도 바꾸지 않는다',
        async (origin) => {
            const before = await getHub().readTables()
            const response = await createGroup({ origin })
            expect([response.status, response.json]).toEqual([403, FORBIDDEN])
            expect(await getHub().readTables()).toEqual(before)
        },
    )

    test('거절해도 허용된 사이트는 이유를 읽을 수 있다', async () => {
        const response = await getHub().request('/api/logs', { actor: 'admin', origin: BLOG_ORIGIN })
        expect(response.status).toBe(403)
        expect(response.headers.get('access-control-allow-origin')).toBe(BLOG_ORIGIN)
        expect(response.headers.get('access-control-allow-credentials')).toBe('true')
    })
})

test('읽기는 관리 기능이 아니면 출처를 보지 않는다', async () => {
    const response = await getHub().request('/api/calendar/groups', { actor: 'user', origin: FOREIGN_ORIGIN })
    expect(response.status).toBe(200)
    expect(response.headers.has('access-control-allow-origin')).toBe(false)
})

describe('블로그가 직접 부르는 관리 기능', () => {
    const post = { title: '출처', description: '본문', categoryId: 1, isPublished: true }
    const REQUESTS = [
        ['POST', '/api/blog/posts', post],
        ['PUT', '/api/blog/posts/1', { title: '출처' }],
        ['POST', '/api/blog/tags', { tag: '출처' }],
        ['POST', '/api/blog/categories', { category: '출처' }],
        ['POST', '/api/blog/messages', { body: '출처' }],
        ['GET', '/api/blog/images', undefined],
        ['POST', '/api/blog/images/prepare', {}],
    ] as const

    test.each(REQUESTS)('%s %s 는 블로그와 관리 화면에서만 받는다', async (method, path, json) => {
        const ask = async (origin: string) => getHub().request(path, { method, actor: 'admin', origin, json })
        const before = await getHub().readTables()
        for (const origin of ['https://mail.gumyo.net', 'https://a.hyns.dev', 'https://seok.dev', 'http://blog.gumyo.net']) {
            const response = await ask(origin)
            expect([origin, response.status, response.json]).toEqual([origin, 403, FORBIDDEN])
        }
        expect(await getHub().readTables()).toEqual(before)
        for (const origin of [BLOG_ORIGIN, CONSOLE_ORIGIN]) expect([origin, (await ask(origin)).status]).toEqual([origin, 200])
    })

    test('그림을 지우는 것도 같다', async () => {
        await getHub().sql`
            INSERT INTO image_assets (id, r2_key, bucket, mime_type, size_bytes, created_at, updated_at)
            VALUES ('origin-image', 'origin-image.webp', 'compare-bucket', 'image/webp', 1, NOW(), NOW())`
        const remove = async (origin: string) =>
            getHub().request('/api/blog/admin/images/origin-image', { method: 'DELETE', actor: 'editor', origin })
        expect((await remove('https://mail.gumyo.net')).status).toBe(403)
        expect((await remove(BLOG_ORIGIN)).status).toBe(200)
    })

    test('공개된 것을 읽는 것과 본인의 댓글은 막지 않는다', async () => {
        const origin = 'https://mail.gumyo.net'
        for (const path of ['posts', 'posts/1', 'categories', 'tags', 'messages/user/compare-user-admin'])
            expect([path, (await getHub().request(`/api/blog/${path}`, { actor: 'user', origin })).status]).toEqual([path, 200])
        const comment = { postId: 1, comment: '댓글' }
        expect((await getHub().request('/api/blog/comments', { method: 'POST', actor: 'user', origin, json: comment })).status).toBe(200)
    })
})

describe('역할이 더 보여 주는 것', () => {
    const MAIL_ORIGIN = 'https://mail.gumyo.net'
    const read = async (path: string, origin?: string, actor: 'editor' | 'other' = 'editor') => {
        const { status, json } = await getHub().request(`/api/blog/${path}`, { actor, ...(origin ? { origin } : {}) })
        return { status, data: (json as { data?: unknown }).data }
    }
    const readIds = async (path: string, origin?: string) => ((await read(path, origin)).data as { postId: number }[]).map(({ postId }) => postId)
    const readComments = async (origin?: string, actor?: 'other') => {
        const { comments } = (await read('comments?postId=1', origin, actor)).data as { comments: { commentId: number; comment: string }[] }
        return new Map(comments.map(({ commentId, comment }) => [commentId, comment]))
    }
    const readTags = async (origin?: string) => ((await read('tags', origin)).data as { tags: { tag: string }[] }).tags.map(({ tag }) => tag)

    test.each([MAIL_ORIGIN, 'https://a.hyns.dev', FOREIGN_ORIGIN, 'null'])('%s 에서는 편집자도 방문자와 같은 것을 본다', async (origin) => {
        for (const id of [3, 4, 5]) expect([id, (await read(`posts/${id}`, origin)).status]).toEqual([id, 404])
        const published = await readIds('posts', origin)
        expect(published).toContain(1)
        for (const status of ['draft', 'scheduled', 'hidden']) expect(await readIds(`posts?status=${status}`, origin)).toEqual(published)
        expect((await read('comments?postId=4', origin)).status).toBe(404)
        expect((await readComments(origin)).get(2)).toBe('')
        expect(await readTags(origin)).not.toContain('글 없음')
    })

    test.each([BLOG_ORIGIN, CONSOLE_ORIGIN, undefined])('%s 에서는 편집자에게 모두 보인다', async (origin) => {
        for (const id of [3, 4, 5]) expect([id, (await read(`posts/${id}`, origin)).status]).toEqual([id, 200])
        expect(await readIds('posts?status=draft', origin)).toContain(4)
        expect((await readComments(origin)).get(2)).toBe('비밀 댓글')
        expect(await readTags(origin)).toContain('글 없음')
    })

    test('본인의 비밀 댓글은 어디서나 보인다', async () => {
        expect((await readComments(MAIL_ORIGIN, 'other')).get(2)).toBe('비밀 댓글')
    })
})

describe('블로그 주소에 있는 사용자 관리', () => {
    test('블로그에서는 읽지도 지우지도 못한다', async () => {
        const before = await getHub().readTables()
        for (const [method, path] of [
            ['GET', '/api/blog/admin/users'],
            ['DELETE', '/api/blog/admin/users/compare-user-other'],
        ] as const) {
            const response = await getHub().request(path, { method, actor: 'admin', origin: BLOG_ORIGIN })
            expect([path, response.status, response.json]).toEqual([path, 403, FORBIDDEN])
        }
        expect(await getHub().readTables()).toEqual(before)
    })

    test('관리 화면과 앱 서버에서는 읽는다', async () => {
        for (const options of [{ origin: CONSOLE_ORIGIN }, {}])
            expect((await getHub().request('/api/blog/admin/users', { actor: 'admin', ...options })).status).toBe(200)
    })
})

describe('쿠키 없이 부르는 기기', () => {
    const event = { service: 'firmware', errorCode: 'BOOT' }

    test('어느 출처든, 본문의 형식을 적지 않아도 기록을 받는다', async () => {
        for (const headers of [DEVICE, { ...DEVICE, 'content-type': 'text/plain' }]) {
            const response = await getHub().request('/api/logs', {
                method: 'POST',
                origin: 'https://device.example',
                headers,
                body: JSON.stringify(event),
            })
            expect(response.status).toBe(200)
        }
    })

    test('쿠키가 있으면 기기 키가 있어도 다른 출처를 거절한다', async () => {
        const headers = { ...DEVICE, cookie: createSessionCookie('admin') }
        const response = await getHub().request('/api/logs', { method: 'POST', origin: FOREIGN_ORIGIN, headers, json: event })
        expect(response.status).toBe(403)
    })
})

describe('로그인 경로', () => {
    test('루트 도메인에서 사용자를 관리하고 로그아웃한다', async () => {
        const manage = async (path: string, json: unknown) =>
            getHub().request(`/api/auth${path}`, { method: 'POST', actor: 'admin', origin: CONSOLE_ORIGIN, json })
        const role = await manage('/admin/set-role', { userId: 'compare-user-other', role: 'editor' })
        expect([role.status, role.json]).toMatchObject([200, { user: { role: 'editor' } }])
        const ban = await manage('/admin/ban-user', { userId: 'compare-user-other' })
        expect([ban.status, ban.json]).toMatchObject([200, { user: { banned: true } }])
        expect((await manage('/admin/unban-user', { userId: 'compare-user-other' })).status).toBe(200)
        const signedOut = await getHub().request('/api/auth/sign-out', { method: 'POST', actor: 'other', origin: CONSOLE_ORIGIN, json: {} })
        expect([signedOut.status, signedOut.json]).toEqual([200, { success: true }])
    })

    test.each([BLOG_ORIGIN, FOREIGN_ORIGIN, 'null'])('%s 에서는 사용자 관리를 읽지도 못한다', async (origin) => {
        const response = await getHub().request('/api/auth/admin/list-users', { actor: 'admin', origin })
        expect([response.status, response.json]).toEqual([403, { message: 'Invalid origin', code: 'INVALID_ORIGIN' }])
    })

    test('쿠키가 있는 쓰기에 출처가 없으면 지금처럼 거절한다', async () => {
        const response = await getHub().request('/api/auth/sign-out', { method: 'POST', actor: 'user', json: {} })
        expect([response.status, response.json]).toMatchObject([403, { code: 'MISSING_OR_NULL_ORIGIN' }])
    })
})

describe('본문의 형식', () => {
    const send = async (contentType: string | undefined) =>
        getHub().request('/api/blog/tags', {
            method: 'POST',
            actor: 'admin',
            origin: BLOG_ORIGIN,
            body: JSON.stringify({ tag: `형식 ${contentType}` }),
            headers: contentType ? { 'content-type': contentType } : {},
        })

    test('쿠키가 있으면 JSON 이라고 적은 것만 받는다', async () => {
        for (const contentType of ['application/json', 'application/json; charset=utf-8']) expect((await send(contentType)).status).toBe(200)
        for (const contentType of ['text/plain', 'application/x-www-form-urlencoded', undefined]) {
            const response = await send(contentType)
            expect([response.status, response.json]).toMatchObject([400, { error: { code: 'VALIDATION_ERROR' } }])
        }
    })

    test.each([
        ['/api/auth/update-user', { name: '형식' }],
        ['/api/auth/admin/set-role', { userId: 'compare-user-other', role: 'editor' }],
        ['/api/auth/admin/ban-user', { userId: 'compare-user-other' }],
    ])('로그인 경로도 쿠키가 있으면 JSON 이라고 적은 것만 받는다: %s', async (path, json) => {
        const send = async (headers: Record<string, string>) =>
            getHub().request(path, { method: 'POST', actor: 'admin', origin: CONSOLE_ORIGIN, body: JSON.stringify(json), headers })
        const before = await getHub().readTables()
        for (const contentType of ['text/plain', 'application/x-www-form-urlencoded', 'multipart/form-data; boundary=a']) {
            const response = await send({ 'content-type': contentType })
            expect([response.status, response.json]).toMatchObject([415, { code: 'UNSUPPORTED_MEDIA_TYPE' }])
        }
        expect((await send({})).status).toBe(415)
        expect(await getHub().readTables()).toEqual(before)
        expect((await send({ 'content-type': 'application/json; charset=utf-8' })).status).toBe(200)
    })

    test('본문이 없는 로그아웃과, 쿠키가 없는 로그인은 형식을 적지 않아도 된다', async () => {
        const signIn = { method: 'POST', body: JSON.stringify({ provider: 'github' }), headers: { 'content-type': 'text/plain' } }
        expect((await getHub().request('/api/auth/sign-in/social', signIn)).status).toBe(200)
        expect((await getHub().request('/api/auth/sign-out', { method: 'POST', actor: 'operator', origin: CONSOLE_ORIGIN })).status).toBe(200)
    })

    test('구독은 본문이 있을 때만 형식을 본다', async () => {
        const subscribe = async (options: ApiRequest) =>
            (await getHub().request('/api/calendar/subscription', { method: 'POST', actor: 'admin', ...options })).status
        const body = JSON.stringify({ name: '형식' })
        const before = await getHub().readTables()
        const types: Record<string, string>[] = [{}, { 'content-type': 'text/plain' }, { 'content-type': 'application/x-www-form-urlencoded' }]
        for (const headers of types) expect(await subscribe({ body, headers })).toBe(400)
        expect(await getHub().readTables()).toEqual(before)
        expect(await subscribe({ json: { name: '형식' } })).toBe(200)
        expect(await subscribe({})).toBe(200)
    })

    test('파일 업로드는 막지 않는다', async () => {
        const boundary = 'compare'
        const body = `--${boundary}\r\ncontent-disposition: form-data; name="file"; filename="a.txt"\r\ncontent-type: text/plain\r\n\r\n내용\r\n--${boundary}--\r\n`
        const response = await getHub().request('/api/drive/assets', {
            method: 'POST',
            actor: 'user',
            origin: 'https://storage.gumyo.net',
            headers: { 'content-type': `multipart/form-data; boundary=${boundary}` },
            body,
        })
        expect(response.status).toBe(200)
    })
})
