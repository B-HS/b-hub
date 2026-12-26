import { describe, expect, test } from 'bun:test'
import { ACTOR_SESSION_TOKEN, createSessionCookie, createSignedCookieValue, type Actor } from '../session'
import { CONSOLE_ORIGIN } from './request'
import { useHub } from './server'

const ALL = ['read', 'write', 'delete']
const EDITOR = { comment: ALL, dashboard: ['read'], image: ALL, message: ALL, post: ALL, site: ALL, taxonomy: ALL }
const OPERATOR = { dashboard: ['read'], 'device-key': ALL, log: ALL, metrics: ALL, trender: ['read'], weather: ALL }
const USER_ACTIONS = ['get', 'list', 'create', 'update', 'delete', 'set-role', 'set-email', 'ban', 'impersonate']
const GET_SESSION = '/api/auth/get-session'

type SessionBody = {
    session: Record<string, unknown>
    user: Record<string, unknown>
    permissions: Record<string, string[]>
    timezone: string
}

const getHub = useHub()

const readSession = async (actor: Actor) => (await getHub().request(GET_SESSION, { actor })).json as SessionBody
const setRole = async (role: string | null) => {
    await getHub().sql`UPDATE user SET role = ${role} WHERE id = 'compare-user-other'`
}
const readExpiry = async (actor: Actor) => {
    const [row]: { expires_at: Date }[] = await getHub().sql`SELECT expires_at FROM session WHERE token = ${ACTOR_SESSION_TOKEN[actor]}`
    return row?.expires_at.getTime() ?? 0
}

describe('권한', () => {
    test('역할마다 할 수 있는 일만 나온다', async () => {
        expect((await readSession('user')).permissions).toEqual({})
        expect((await readSession('editor')).permissions).toEqual(EDITOR)
        expect((await readSession('operator')).permissions).toEqual(OPERATOR)
        const admin = (await readSession('admin')).permissions
        expect(admin.user).toEqual(USER_ACTIONS)
        expect(admin.session).toEqual(['list', 'revoke', 'delete'])
        expect(admin).toMatchObject({ ...EDITOR, ...OPERATOR, 'api-token': ALL })
    })

    test.each([
        ['editor,operator', { ...EDITOR, ...OPERATOR }],
        ['user,editor', EDITOR],
        ['king', {}],
        ['', {}],
        [null, {}],
    ])('역할이 %p 인 사용자', async (role, expected) => {
        await setRole(role)
        expect((await readSession('other')).permissions).toEqual(expected)
    })

    test('관리자이면서 편집자면 관리자의 권한이다', async () => {
        await setRole('admin,editor')
        expect((await readSession('other')).permissions).toEqual((await readSession('admin')).permissions)
    })
})

test('사용자의 시간대를 준다', async () => {
    expect((await readSession('admin')).timezone).toBe('America/New_York')
    expect((await readSession('user')).timezone).toBe('Asia/Seoul')
})

test('있던 필드는 그대로다', async () => {
    const { session, user, ...added } = await readSession('user')
    expect(Object.keys(added).toSorted()).toEqual(['permissions', 'timezone'])
    expect(session).toMatchObject({ userId: 'compare-user-normal', impersonatedBy: null })
    expect(Object.keys(user)).not.toContain('timezone')
    expect(Object.keys(user)).not.toContain('permissions')
})

test('로그인하지 않았으면 null 이다', async () => {
    const response = await getHub().request(GET_SESSION)
    expect([response.status, response.json]).toEqual([200, null])
    const expired = await getHub().request(GET_SESSION, { actor: 'expired' })
    expect(expired.json).toBeNull()
    expect(expired.cookies.some((cookie) => cookie.includes('session_token=;') && cookie.includes('Max-Age=0'))).toBe(true)
})

test('서명이 다르거나 없는 쿠키는 로그인하지 않은 것과 같다', async () => {
    const cookie = createSessionCookie('admin')
    const forged = createSignedCookieValue(ACTOR_SESSION_TOKEN.admin, 'another secret')
    for (const value of [cookie.replace(/=.*/, `=${forged}`), cookie.replace(/=.*/, `=${ACTOR_SESSION_TOKEN.admin}`), cookie.replace(/=.*/, '=')]) {
        const response = await getHub().request(GET_SESSION, { headers: { cookie: value } })
        expect([response.status, response.json]).toEqual([200, null])
    }
})

test('잘못된 입력은 거절하고 세션을 연장하지 않는다', async () => {
    const before = await readExpiry('stale')
    for (const query of ['disableRefresh=1', 'disableRefresh=', 'disableRefresh=true&disableRefresh=false']) {
        const response = await getHub().request(`${GET_SESSION}?${query}`, { actor: 'stale' })
        expect([response.status, response.cookies]).toEqual([400, []])
    }
    expect(await readExpiry('stale')).toBe(before)
})

test('대리 로그인의 응답에는 더하지 않는다', async () => {
    const response = await getHub().request('/api/auth/admin/impersonate-user', {
        method: 'POST',
        actor: 'admin',
        origin: CONSOLE_ORIGIN,
        json: { userId: 'compare-user-normal' },
    })
    expect(response.status).toBe(200)
    expect(Object.keys(response.json as object).toSorted()).toEqual(['session', 'user'])
})

describe('세션 연장', () => {
    test('남은 시간이 6일이 되면 연장하고, 지난 세션은 지운다', async () => {
        const sevenDays = 7 * 24 * 60 * 60 * 1000
        const ask = async (seconds: number) => {
            const expiresAt = Date.now() + seconds * 1000
            // The hub writes both at once. Only a site that extended the session leaves the older time of the change.
            await getHub().sql`
                UPDATE session SET expires_at = ${new Date(expiresAt)}, updated_at = ${new Date(expiresAt - sevenDays)}
                WHERE token = ${ACTOR_SESSION_TOKEN.other}`
            const { json, cookies } = await getHub().request(GET_SESSION, { actor: 'other' })
            return [json !== null, cookies.some((cookie) => cookie.includes('session_token=') && !cookie.includes('Max-Age=0'))]
        }
        const sixDays = 6 * 24 * 60 * 60
        expect(await ask(sixDays + 60)).toEqual([true, false])
        expect(await ask(sixDays - 60)).toEqual([true, true])
        expect(await ask(60)).toEqual([true, true])
        expect(await ask(-60)).toEqual([false, false])
        expect(await readExpiry('other')).toBe(0)
    })

    test('다른 API 는 연장하지 않아 세션 조회가 쿠키를 다시 준다', async () => {
        const before = await readExpiry('stale')
        const other = await getHub().request('/api/calendar/groups', { actor: 'stale' })
        expect([other.status, other.cookies]).toEqual([200, []])
        expect(await readExpiry('stale')).toBe(before)

        const looking = await getHub().request(`${GET_SESSION}?disableRefresh=true`, { actor: 'stale' })
        expect(looking.cookies).toEqual([])
        expect(await readExpiry('stale')).toBe(before)

        const temporary = await getHub().request(GET_SESSION, {
            headers: { cookie: `${createSessionCookie('stale')}; __Secure-better-auth.dont_remember=${createSignedCookieValue('true')}` },
        })
        expect(temporary.cookies).toEqual([])
        expect(await readExpiry('stale')).toBe(before)

        const session = await getHub().request(GET_SESSION, { actor: 'stale' })
        expect(session.cookies.some((cookie) => cookie.startsWith('__Secure-better-auth.session_token='))).toBe(true)
        expect(await readExpiry('stale')).toBeGreaterThan(before)
    })
})
