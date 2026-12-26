import { describe, expect, test } from 'bun:test'
import { AUTH_UPSTREAM } from '../cases/auth'
import type { Actor } from '../session'
import type { UpstreamFixture } from '../types'
import { BLOG_ORIGIN, CONSOLE_ORIGIN, FOREIGN_ORIGIN, type ApiResponse } from './request'
import { HOOK_TIMEOUT_MS, startHub, useHub, type Hub } from './server'

const MAIL_SITE = 'https://mail.gumyo.net/settings'
const MAIL_PAGE = `${CONSOLE_ORIGIN}/manage/mail/accounts`
const SPOTIFY_PAGE = `${CONSOLE_ORIGIN}/manage/connections/spotify`
const START_PAGE = 'https://api.gumyo.net'
const EMAIL = 'new+box@gmail.test'

const json = (value: unknown) => JSON.stringify(value)
const UPSTREAM: UpstreamFixture[] = [
    ...AUTH_UPSTREAM,
    {
        match: /oauth2\.googleapis\.com\/token .*code=good/,
        body: json({ access_token: 'google-good', refresh_token: 'r', expires_in: 3600, scope: 'email' }),
    },
    { match: /oauth2\.googleapis\.com\/token .*code=bad/, status: 400, body: json({ error: 'invalid_grant' }) },
    { match: /userinfo#google-good$/, body: json({ sub: 'google-new', email: EMAIL }) },
    {
        match: /accounts\.spotify\.com\/api\/token .*code=good/,
        body: json({ access_token: 'spotify-good', refresh_token: 'r', expires_in: 3600, scope: 'a' }),
    },
    { match: /accounts\.spotify\.com\/api\/token .*code=bad/, status: 400, body: json({ error: 'invalid_grant' }) },
    { match: /v1\/me#spotify-good$/, body: json({ id: 'spotify-new', display_name: '이름', email: EMAIL }) },
]

const CONNECTIONS = [
    ['메일', '/api/mail/accounts/connect/google', MAIL_PAGE, 'MAIL_OAUTH_EXCHANGE_FAILED', 'MAIL_OAUTH_STATE_INVALID', 'MAIL_OAUTH_ACCOUNT_TAKEN'],
    [
        'Spotify',
        '/api/spotify/accounts/connect',
        SPOTIFY_PAGE,
        'SPOTIFY_OAUTH_EXCHANGE_FAILED',
        'SPOTIFY_OAUTH_STATE_INVALID',
        'SPOTIFY_OAUTH_ACCOUNT_TAKEN',
    ],
] as const

const findSession = ({ cookies }: ApiResponse) => cookies.find((cookie) => cookie.includes('better-auth.session_token='))?.split(';')[0]

/** What a browser does to sign in or to connect an account. */
const createVisits = (getHub: () => Hub) => {
    const open = async (path: string, actor?: Actor) => {
        const response = await getHub().request(path, actor ? { actor } : {})
        return { status: response.status, location: response.headers.get('location'), json: response.json }
    }
    /** Starts to connect an account and returns the state that the provider would send back. */
    const startConnecting = async (path: string, redirect?: string, actor: Actor = 'user') => {
        const { status, location } = await open(`${path}${redirect ? `?redirect=${encodeURIComponent(redirect)}` : ''}`, actor)
        expect(status).toBe(302)
        return encodeURIComponent(new URL(location ?? '').searchParams.get('state') ?? '')
    }
    const startSigningIn = async (body: Record<string, unknown>) => {
        const response = await getHub().request('/api/auth/sign-in/social', {
            method: 'POST',
            origin: CONSOLE_ORIGIN,
            json: { provider: 'github', ...body },
        })
        const url = (response.json as { url?: string }).url
        const cookie = response.cookies.find((value) => value.includes('better-auth.state='))?.split(';')[0] ?? ''
        return { response, cookie, state: url ? (new URL(url).searchParams.get('state') ?? '') : '' }
    }
    const finishSigningIn = async ({ cookie, state }: { cookie: string; state: string }, query: string) =>
        getHub().request(`/api/auth/callback/github?${query}&state=${state}`, { headers: { cookie } })
    /** Follows the way from a failure without a page of its own to the page that explains it. */
    const explain = async ({ headers }: ApiResponse) => {
        const { pathname, search } = new URL(headers.get('location') ?? '')
        expect(pathname).toBe('/api/auth/error')
        return (await open(`${pathname}${search}`)).location
    }
    return { open, startConnecting, startSigningIn, finishSigningIn, explain }
}

describe('CONSOLE_URL 이 있을 때', () => {
    const getHub = useHub({ environment: { CONSOLE_URL: CONSOLE_ORIGIN }, upstream: UPSTREAM })
    const { open, startConnecting, startSigningIn, finishSigningIn, explain } = createVisits(getHub)

    test('돌아갈 주소로 루트 도메인을 받는다', async () => {
        const { response } = await startSigningIn({
            callbackURL: `${CONSOLE_ORIGIN}/admin/users`,
            errorCallbackURL: `${CONSOLE_ORIGIN}/admin/login`,
        })
        expect(response.status).toBe(200)
    })

    test.each(['callbackURL', 'errorCallbackURL', 'newUserCallbackURL'])('다른 사이트로 보내는 %s 는 거절한다', async (field) => {
        for (const address of [`${FOREIGN_ORIGIN}/x`, 'https://evilgumyo.net/', '//evil.example']) {
            expect((await startSigningIn({ [field]: address })).response.status).toBe(403)
        }
    })

    test('돌아갈 주소가 없으면 /manage 로 간다', async () => {
        const { state: value } = await startSigningIn({})
        const [row]: { value: string }[] = await getHub().sql`SELECT value FROM verification WHERE identifier = ${`auth-state:${value}`}`
        expect(JSON.parse(row?.value ?? '{}')).toMatchObject({ callbackURL: `${CONSOLE_ORIGIN}/manage` })
    })

    test('로그인하면 온 화면으로 가고 그 세션에 권한이 있다', async () => {
        const callbackURL = `${CONSOLE_ORIGIN}/admin/users?role=editor`
        const arrived = await finishSigningIn(await startSigningIn({ callbackURL }), 'code=admin')
        expect([arrived.status, arrived.headers.get('location')]).toEqual([302, callbackURL])
        const session = await getHub().request('/api/auth/get-session', { headers: { cookie: findSession(arrived) ?? '' } })
        expect(session.json).toMatchObject({ user: { id: 'compare-user-admin' }, permissions: { user: expect.arrayContaining(['set-role']) } })
    })

    test('로그인하며 준 쿠키를 공용 캐시에 남기지 않는다', async () => {
        const started = await startSigningIn({})
        const arrived = await finishSigningIn(started, 'code=admin')
        expect(findSession(arrived)).toBeDefined()
        for (const { headers, cookies } of [started.response, arrived]) {
            expect(cookies.length).toBeGreaterThan(0)
            expect(headers.get('cache-control')).toBe('private, no-store')
        }
    })

    test('처음 온 사용자는 정해 둔 화면으로 가고 권한이 없다', async () => {
        const newUserCallbackURL = `${CONSOLE_ORIGIN}/manage?welcome=1`
        const arrived = await finishSigningIn(await startSigningIn({ callbackURL: CONSOLE_ORIGIN, newUserCallbackURL }), 'code=new')
        expect(arrived.headers.get('location')).toBe(newUserCallbackURL)
        const session = await getHub().request('/api/auth/get-session', { headers: { cookie: findSession(arrived) ?? '' } })
        expect(session.json).toMatchObject({ user: { role: 'user' }, permissions: {}, timezone: 'Asia/Seoul' })
    })

    test('로그인을 취소하면 이유와 함께 로그인 화면으로 간다', async () => {
        const cancelled = await finishSigningIn(await startSigningIn({}), 'error=access_denied')
        expect(await explain(cancelled)).toBe(`${CONSOLE_ORIGIN}/manage/login?error=access_denied`)
        expect((await open('/api/auth/error')).location).toBe(`${CONSOLE_ORIGIN}/manage/login?error=UNKNOWN`)
    })

    test('차단된 사용자와 실패한 로그인은 정해 둔 화면으로 가고 세션이 없다', async () => {
        const errorCallbackURL = `${CONSOLE_ORIGIN}/admin/login?next=%2Fadmin`
        for (const [query, reason] of [
            ['code=banned', 'BANNED_USER'],
            ['code=rejected', 'invalid_code'],
            ['code=unverified', 'account_not_linked'],
            ['x=1', 'no_code'],
        ] as const) {
            const failed = await finishSigningIn(await startSigningIn({ errorCallbackURL }), query)
            expect(failed.headers.get('location')).toStartWith(`${errorCallbackURL}&error=${reason}`)
            expect(findSession(failed)).toBeUndefined()
        }
        const banned = await finishSigningIn(await startSigningIn({}), 'code=banned')
        expect(await explain(banned)).toStartWith(`${CONSOLE_ORIGIN}/manage/login?error=BANNED_USER&error_description=`)
    })

    test('다른 브라우저에서 시작했거나 이미 쓴 상태로는 로그인되지 않는다', async () => {
        const started = await startSigningIn({ callbackURL: `${CONSOLE_ORIGIN}/admin` })
        const refuse = async (attempt: { cookie: string; state: string }) => {
            const refused = await finishSigningIn(attempt, 'code=admin')
            expect(findSession(refused)).toBeUndefined()
            expect(await explain(refused)).toBe(`${CONSOLE_ORIGIN}/manage/login?error=state_mismatch`)
        }
        const other = await startSigningIn({})
        await refuse({ ...started, cookie: '' })
        await refuse({ ...started, cookie: other.cookie })
        expect(findSession(await finishSigningIn(started, 'code=admin'))).toBeDefined()
        await refuse(started)
    })

    test('오래된 상태로는 로그인되지 않는다', async () => {
        const started = await startSigningIn({})
        await getHub().sql`
            UPDATE verification SET value = JSON_SET(value, '$.expiresAt', ${Date.now() - 1000})
            WHERE identifier = ${`auth-state:${started.state}`}`
        const refused = await finishSigningIn(started, 'code=admin')
        expect(findSession(refused)).toBeUndefined()
        expect(await explain(refused)).toBe(`${CONSOLE_ORIGIN}/manage/login?error=state_mismatch`)
    })

    test('한글이 든 주소로도 돌아간다', async () => {
        const callbackURL = `${CONSOLE_ORIGIN}/admin/users?q=한글`
        const arrived = await finishSigningIn(await startSigningIn({ callbackURL }), 'code=admin')
        expect([arrived.status, arrived.headers.get('location')]).toEqual([302, encodeURI(callbackURL)])
        expect(findSession(arrived)).toBeDefined()
        const cancelled = await finishSigningIn(await startSigningIn({ errorCallbackURL: callbackURL }), 'error=access_denied')
        expect(cancelled.headers.get('location')).toBe(`${encodeURI(callbackURL)}&error=access_denied`)
    })

    describe.each(CONNECTIONS)('%s 연결', (_, path, page, exchangeFailed, invalidState, accountTaken) => {
        test('성공하면 관리 화면으로 가고 주소에 개인정보가 없다', async () => {
            const value = await startConnecting(path)
            const connected = await open(`${path}/callback?code=good&state=${value}`, 'user')
            expect(connected).toMatchObject({ status: 302, location: `${page}?success=true` })
        })

        test('한글이 든 주소로도 돌아간다', async () => {
            for (const redirect of [`${page}?q=한글`, `${MAIL_SITE}/한글`]) {
                const value = await startConnecting(path, redirect)
                const { status, location } = await open(`${path}/callback?error=access_denied&state=${value}`, 'user')
                expect([status, location]).toEqual([302, `${encodeURI(redirect)}${redirect.includes('?') ? '&' : '?'}error=oauth_denied`])
            }
            expect((await open(`${path}?redirect=${encodeURIComponent(`${MAIL_SITE}/한글`)}`)).location).toBe(
                `${encodeURI(`${MAIL_SITE}/한글`)}?error=UNAUTHORIZED`,
            )
        })

        test('다른 사람이 시작한 연결은 마치지 않는다', async () => {
            const value = await startConnecting(path)
            const before = await getHub().readTables()
            getHub().takeUpstreamRequests()
            expect((await open(`${path}/callback?code=good&state=${value}`, 'other')).location).toBe(`${page}?error=${invalidState}`)
            expect(await getHub().readTables()).toEqual(before)
            expect(getHub().takeUpstreamRequests()).toEqual([])
        })

        test('이미 다른 사람이 연결한 계정은 연결하지 않는다', async () => {
            const connect = async (actor: Actor) =>
                (await open(`${path}/callback?code=good&state=${await startConnecting(path, undefined, actor)}`, actor)).location
            expect(await connect('user')).toBe(`${page}?success=true`)
            const before = await getHub().readTables()
            expect(await connect('other')).toBe(`${page}?error=${accountTaken}`)
            expect(await getHub().readTables()).toEqual(before)
        })

        test('로그인 화면에는 관리 화면의 주소만 알려 준다', async () => {
            const login = `${CONSOLE_ORIGIN}/manage/login`
            const signInFor = async (address: string) => (await open(`${path}?redirect=${encodeURIComponent(address)}`)).location
            expect(await signInFor(`${CONSOLE_ORIGIN}/admin?tab=1`)).toBe(`${login}?next=%2Fadmin%3Ftab%3D1`)
            for (const rest of ['//evil.example', '/manage/..//evil.example', '/\\evil.example', '/manager', '/policy']) {
                expect([rest, await signInFor(`${CONSOLE_ORIGIN}${rest}`)]).toEqual([rest, login])
            }
        })

        test('취소, 교환 실패, 잘못된 상태를 알린다', async () => {
            const value = await startConnecting(path)
            expect((await open(`${path}/callback?error=access_denied&state=${value}`, 'user')).location).toBe(`${page}?error=oauth_denied`)
            expect((await open(`${path}/callback?code=bad&state=${value}`, 'user')).location).toBe(`${page}?error=${exchangeFailed}`)
            expect((await open(`${path}/callback?code=good&state=${value}x`, 'user')).location).toBe(`${page}?error=${invalidState}`)
        })

        test('로그인이 끊겼으면 로그인한 뒤 돌아올 화면을 정해 보낸다', async () => {
            const next = encodeURIComponent(new URL(page).pathname)
            const login = `${CONSOLE_ORIGIN}/manage/login?next=${next}`
            const value = await startConnecting(path)
            for (const actor of [undefined, 'expired'] as const) {
                expect(await open(path, actor)).toMatchObject({ status: 302, location: login })
                expect(await open(`${path}/callback?code=good&state=${value}`, actor)).toMatchObject({ status: 302, location: login })
            }
        })

        test('다른 사이트에서 왔으면 그 사이트로 돌려보낸다', async () => {
            const redirect = `?redirect=${encodeURIComponent(MAIL_SITE)}`
            expect((await open(`${path}${redirect}`)).location).toBe(`${MAIL_SITE}?error=UNAUTHORIZED`)
            const value = await startConnecting(path, MAIL_SITE)
            expect((await open(`${path}/callback?code=good&state=${value}`)).location).toBe(`${MAIL_SITE}?error=UNAUTHORIZED`)
        })

        test('허용되지 않은 주소로는 보내지 않는다', async () => {
            const redirect = `?redirect=${encodeURIComponent(FOREIGN_ORIGIN)}`
            expect((await open(`${path}${redirect}`)).location).toStartWith(`${CONSOLE_ORIGIN}/manage/login?next=`)
            const forged = Buffer.from(json({ userId: 'compare-user-normal', redirect: FOREIGN_ORIGIN, exp: Date.now() + 60_000 })).toString(
                'base64url',
            )
            expect((await open(`${path}/callback?code=good&state=${forged}.x`)).location).toStartWith(`${CONSOLE_ORIGIN}/manage/login?next=`)
            expect((await open(`${path}/callback?code=good&state=${forged}.x`, 'user')).location).toBe(`${page}?error=${invalidState}`)
        })
    })

    test('메일 앱으로 돌아갈 때는 지금처럼 이메일이 있다', async () => {
        const path = '/api/mail/accounts/connect/google'
        const value = await startConnecting(path, MAIL_SITE)
        const { location } = await open(`${path}/callback?code=good&state=${value}`, 'user')
        expect(location).toBe(`${MAIL_SITE}?success=true&email=${encodeURIComponent(EMAIL)}`)
    })
})

describe('CONSOLE_URL 이 없으면 전과 같다', () => {
    const getHub = useHub({ upstream: UPSTREAM })
    const { open, startConnecting, startSigningIn, finishSigningIn, explain } = createVisits(getHub)

    test('로그인하면 온 사이트로 간다', async () => {
        const arrived = await finishSigningIn(await startSigningIn({ callbackURL: `${BLOG_ORIGIN}/done` }), 'code=admin')
        expect(arrived.headers.get('location')).toBe(`${BLOG_ORIGIN}/done`)
        const failed = await finishSigningIn(await startSigningIn({}), 'code=rejected')
        expect(await explain(failed)).toBe('/?error=invalid_code')
    })

    test('돌아갈 주소가 없는 로그인', async () => {
        const { state: value } = await startSigningIn({})
        const [row]: { value: string }[] = await getHub().sql`SELECT value FROM verification WHERE identifier = ${`auth-state:${value}`}`
        expect(JSON.parse(row?.value ?? '{}')).toMatchObject({ callbackURL: `${START_PAGE}/` })
        expect((await open('/api/auth/error?error=access_denied')).location).toBe('/?error=access_denied')
    })

    test.each(CONNECTIONS)('%s 연결', async (_, path) => {
        const value = await startConnecting(path)
        expect((await open(`${path}/callback?error=access_denied&state=${value}`, 'user')).location).toBe(`${START_PAGE}?error=oauth_denied`)
        expect((await open(`${path}/callback?code=good&state=${value}`, 'user')).location).toStartWith(`${START_PAGE}?success=true&`)
        for (const address of [path, `${path}?redirect=${encodeURIComponent(MAIL_SITE)}`, `${path}/callback?code=good&state=${value}`]) {
            expect(await open(address)).toMatchObject({ status: 401, location: null, json: { error: { code: 'UNAUTHORIZED' } } })
        }
    })
})

test(
    '다른 주소에 있는 관리 화면도 응답을 읽고, 그 화면으로 돌아간다',
    async () => {
        const elsewhere = 'http://localhost:3400'
        const hub = await startHub({ environment: { CONSOLE_URL: elsewhere } })
        try {
            for (const origin of [elsewhere, 'http://localhost:3000', FOREIGN_ORIGIN]) {
                const allowed = origin === elsewhere ? elsewhere : null
                const read = await hub.request('/api/auth/get-session', { actor: 'user', origin })
                const asked = await hub.request('/api/auth/admin/set-role', {
                    method: 'OPTIONS',
                    origin,
                    headers: { 'access-control-request-method': 'POST', 'access-control-request-headers': 'content-type' },
                })
                for (const { headers } of [read, asked]) expect(headers.get('access-control-allow-origin')).toBe(allowed)
            }
            for (const [, path, page] of CONNECTIONS) {
                const address = `${elsewhere}${new URL(page).pathname}?tab=1`
                const started = await hub.request(`${path}?redirect=${encodeURIComponent(address)}`, { actor: 'user' })
                const value = new URL(started.headers.get('location') ?? '').searchParams.get('state') ?? ''
                const denied = await hub.request(`${path}/callback?error=access_denied&state=${encodeURIComponent(value)}`, { actor: 'user' })
                expect(denied.headers.get('location')).toBe(`${address}&error=oauth_denied`)
            }
        } finally {
            await hub.stop()
        }
    },
    HOOK_TIMEOUT_MS,
)

test(
    '다른 주소에 있는 관리 화면도 관리 기능을 쓴다',
    async () => {
        const elsewhere = 'https://preview.example'
        const hub = await startHub({ environment: { CONSOLE_URL: `${elsewhere}/`, CALDAV_PUBLIC_URL: 'https://caldav.example/' } })
        try {
            const list = async (origin: string) => (await hub.request('/api/auth/admin/list-users', { actor: 'admin', origin })).status
            expect(await Promise.all([elsewhere, CONSOLE_ORIGIN, 'https://other.example'].map(list))).toEqual([200, 200, 403])
            const subscription = await hub.request('/api/calendar/subscription', { actor: 'user' })
            const { data } = subscription.json as { data: { caldavUrl: string; icsUrl: string } }
            expect(data.caldavUrl).toStartWith('https://caldav.example/caldav/')
            expect(data.icsUrl).toStartWith(`${START_PAGE}/api/calendar/`)
            const page = await hub.request('/manage/calendar/subscription', { actor: 'user' })
            for (const address of [data.caldavUrl, data.icsUrl]) expect(page.text).toContain(address)
        } finally {
            await hub.stop()
        }
    },
    HOOK_TIMEOUT_MS,
)
