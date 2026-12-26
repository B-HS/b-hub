import { createSessionCookie, createSignedCookieValue, type Actor } from '../session'
import type { CapturedResponse, CompareCase, CompareSuite, Normalizer, RequestSpec, Saved, UpstreamFixture } from '../types'

const BLOG = 'https://blog.gumyo.net'
const HOSTS_PER_SUBNET = 250

const createClientHeaders = () => {
    const state = { requests: 0 }
    return () => {
        state.requests += 1
        const { requests } = state
        return {
            origin: BLOG,
            'x-forwarded-for': `198.51.${Math.floor(requests / HOSTS_PER_SUBNET)}.${(requests % HOSTS_PER_SUBNET) + 1}`,
            'user-agent': 'browser',
        }
    }
}
const createBrowser = createClientHeaders()

export const RANDOM: Normalizer[] = [
    { pattern: /^[A-Za-z0-9]{32}$/g, label: 'random-id' },
    { pattern: /(?<=[?&]state=)[A-Za-z0-9_-]{32}/g, label: 'state' },
    { pattern: /(?<=[?&]code_challenge=)[A-Za-z0-9_-]{43}/g, label: 'challenge' },
    { pattern: /(?<=code_verifier=)[A-Za-z0-9_-]{128}/g, label: 'verifier' },
    { pattern: /(?<=session_token=|better-auth\.state=)[^;\s]+/g, label: 'cookie' },
    { pattern: /(?<=auth-state:)[A-Za-z0-9_-]{32}/g, label: 'state' },
    { pattern: /(?<="value":").*?\}(?=")/g, label: 'state-data' },
    { pattern: /(?<="(?:id|token|user_id|userId)":")[A-Za-z0-9]{32}(?=")/g, label: 'random-id' },
]

export const createIdToken = (claims: Record<string, unknown>) =>
    [JSON.stringify({ alg: 'RS256' }), JSON.stringify(claims), 'signature'].map((part) => Buffer.from(part).toString('base64url')).join('.')

const githubUser = (id: number, email: string | null, extra: Record<string, unknown> = {}) =>
    JSON.stringify({ id, login: `login-${id}`, name: `이름 ${id}`, email, avatar_url: `https://example.test/${id}.png`, ...extra })
const tokenFor = (accessToken: string, extra: Record<string, unknown> = {}) =>
    JSON.stringify({ access_token: accessToken, token_type: 'bearer', scope: 'read:user,user:email', ...extra })

const createGithubFixtures = (code: string, profile: string, emails: string): UpstreamFixture[] => [
    { match: new RegExp(`github\\.com/login/oauth/access_token .*code=${code}&`), body: tokenFor(`token-${code}`) },
    { match: new RegExp(`api\\.github\\.com/user/emails#token-${code}$`), body: emails },
    { match: new RegExp(`api\\.github\\.com/user#token-${code}$`), body: profile },
]
const verified = (email: string) => JSON.stringify([{ email, primary: true, verified: true }])
const unverified = (email: string) => JSON.stringify([{ email, primary: true, verified: false }])

export const AUTH_UPSTREAM: UpstreamFixture[] = [
    ...createGithubFixtures('admin', githubUser(1001, 'admin@example.test'), verified('admin@example.test')),
    ...createGithubFixtures('new', githubUser(5005, null, { name: null }), verified('New@Example.test')),
    ...createGithubFixtures('link', githubUser(6006, 'user@example.test'), verified('user@example.test')),
    ...createGithubFixtures('unverified', githubUser(7007, 'user@example.test'), unverified('user@example.test')),
    ...createGithubFixtures('localunverified', githubUser(8008, 'other@example.test'), verified('other@example.test')),
    ...createGithubFixtures('noemail', githubUser(9009, null), '[]'),
    ...createGithubFixtures('banned', githubUser(3003, 'banned@example.test'), verified('banned@example.test')),
    ...createGithubFixtures('released', githubUser(4004, 'released@example.test'), verified('released@example.test')),
    { match: /github\.com\/login\/oauth\/access_token .*code=rejected&/, body: JSON.stringify({ error: 'bad_verification_code' }) },
    { match: /github\.com\/login\/oauth\/access_token .*code=broken&/, status: 500, body: 'oops' },
    {
        match: /oauth2\.googleapis\.com\/token .*code=google&/,
        body: tokenFor('google-access', {
            refresh_token: 'google-refresh',
            expires_in: 3600,
            scope: 'openid email https://www.googleapis.com/auth/drive.file',
            id_token: createIdToken({
                sub: '2002',
                name: '구글 이름',
                email: 'admin@example.test',
                email_verified: true,
                picture: 'https://example.test/g.png',
            }),
        }),
    },
    {
        match: /oauth2\.googleapis\.com\/token .*grant_type=refresh_token/,
        body: tokenFor('refreshed-access', { expires_in: 3600, scope: 'openid email' }),
    },
    {
        match: /oauth2\.googleapis\.com\/token .*code=googlenew&/,
        body: tokenFor('google-access-2', {
            expires_in: 3600,
            id_token: createIdToken({ sub: '2100', name: '새 구글', email: 'fresh@example.test', email_verified: false }),
        }),
    },
]

/** Only the site with the pages for managing users may do that. The original only knows the sites below that domain. */
const fromConsole = (path: string) => (path.startsWith('/admin/') ? { rustHeaders: { origin: 'https://gumyo.net' } } : {})
/** What the new hub adds to a session. */
const addedTo = (path: string) => (path.startsWith('/get-session') ? { additions: ['body.permissions', 'body.timezone'] } : {})

export const post = (name: string, path: string, json: unknown, extra: Omit<RequestSpec, 'path'> = {}): CompareCase => ({
    name,
    request: { method: 'POST', path: `/api/auth${path}`, json, headers: createBrowser(), ...fromConsole(path), ...extra },
    normalize: RANDOM,
})
export const get = (name: string, path: string, extra: Omit<RequestSpec, 'path'> = {}): CompareCase => ({
    name,
    request: { path: `/api/auth${path}`, headers: createBrowser(), ...fromConsole(path), ...extra },
    normalize: RANDOM,
    ...addedTo(path),
})

const readStateCookie = ({ headers }: CapturedResponse) =>
    headers.find(([name, value]) => name === 'set-cookie' && value.includes('better-auth.state='))?.[1].split(';')[0] ?? ''
const readState = ({ body }: CapturedResponse) => {
    const { url } = JSON.parse(body) as { url?: string }
    return url ? (new URL(url).searchParams.get('state') ?? '') : ''
}

const signIn = (key: string, json: Record<string, unknown>, actor?: Actor): CompareCase => ({
    ...post(`로그인 시작 ${key}`, '/sign-in/social', json, actor ? { actor } : {}),
    save: (response) => ({ [`${key}-state`]: readState(response), [`${key}-cookie`]: readStateCookie(response) }),
})
const callback = (key: string, provider: string, query: string, cookie = (saved: Saved) => saved[`${key}-cookie`] ?? ''): CompareCase => {
    const headers = createBrowser()
    return {
        name: `콜백 ${key}`,
        request: (saved) => ({
            path: `/api/auth/callback/${provider}?${query}&state=${saved[`${key}-state`]}`,
            headers: { ...headers, cookie: cookie(saved) },
        }),
        normalize: RANDOM,
    }
}
const saveSessionCookie = (key: string) => ({
    save: ({ headers }: CapturedResponse) => ({
        [`${key}-session`]: headers.find(([name, value]) => name === 'set-cookie' && value.includes('session_token='))?.[1].split(';')[0] ?? '',
    }),
})
const withSignedIn = (key: string, { name, normalize }: CompareCase, createRequest: (saved: Saved) => RequestSpec): CompareCase => {
    const headers = createBrowser()
    return {
        name,
        normalize,
        request: (saved) => {
            const spec = createRequest(saved)
            return { ...spec, headers: { ...headers, cookie: saved[`${key}-session`] ?? '' } }
        },
    }
}
const NOT_LINKED = { status: 302, reason: '로그인 수단은 로그인한 사용자가 직접 더한다' }
const UNSUPPORTED = { status: 404, reason: '설정에서 꺼 둔 비밀번호·이메일 기능' }

const flow = (key: string, provider = 'github', extra: Record<string, unknown> = {}) => [
    signIn(key, { provider, callbackURL: `${BLOG}/done`, ...extra }),
    callback(key, provider, `code=${key}`),
]

export const authSuite: CompareSuite = {
    name: 'auth',
    upstream: AUTH_UPSTREAM,
    cases: [
        get('세션 없음', '/get-session'),
        ...(['admin', 'user', 'other', 'expired', 'stale', 'banned'] as const).map((actor) => get(`세션 ${actor}`, '/get-session', { actor })),
        get('세션 갱신 끄기', '/get-session?disableRefresh=true', { actor: 'stale' }),
        get('연장하지 않는 세션', '/get-session', {
            headers: {
                ...createBrowser(),
                cookie: `${createSessionCookie('user')}; __Secure-better-auth.dont_remember=${createSignedCookieValue('true')}`,
            },
        }),
        { ...post('POST 세션 조회', '/get-session', {}, { actor: 'admin' }), intended: { status: 405, reason: '지원하지 않는 메서드' } },
        ...flow('admin'),
        ...flow('new', 'github', { newUserCallbackURL: `${BLOG}/welcome` }),
        ...flow('unverified'),
        ...flow('localunverified'),
        ...flow('noemail'),
        ...flow('banned'),
        ...flow('released'),
        ...flow('rejected', 'github', { errorCallbackURL: `${BLOG}/oops?from=login` }),
        ...flow('broken'),
        ...flow('google', 'google'),
        signIn('googlenew', { provider: 'google', callbackURL: BLOG }),
        { ...callback('googlenew', 'google', 'code=googlenew'), ...saveSessionCookie('googlenew') },
        withSignedIn('googlenew', get('갓 로그인한 세션 목록', ''), () => ({ path: '/api/auth/list-sessions' })),
        signIn('fresh', { provider: 'google', callbackURL: BLOG }),
        { ...callback('fresh', 'google', 'code=google'), ...saveSessionCookie('fresh') },
        withSignedIn('fresh', post('없는 계정 연결 해제', '', {}), () => ({
            method: 'POST',
            path: '/api/auth/unlink-account',
            json: { accountId: 'unknown' },
        })),
        withSignedIn('fresh', post('계정 하나 연결 해제', '', {}), () => ({
            method: 'POST',
            path: '/api/auth/unlink-account',
            json: { accountId: 'compare-account-google' },
        })),
        { ...callback('admin', 'github', 'code=admin'), name: '이미 쓴 상태로 콜백' },
        signIn('cookie', { provider: 'github', callbackURL: '/admin' }),
        { ...callback('cookie', 'github', 'code=admin', () => ''), name: '콜백 상태 쿠키 없음' },
        signIn('denied', { provider: 'github', callbackURL: BLOG }),
        callback('denied', 'github', 'error=access_denied&error_description=no'),
        signIn('nocode', { provider: 'github', callbackURL: BLOG }),
        callback('nocode', 'github', 'x=1'),
        get('콜백 상태 없음', '/callback/github?code=admin'),
        get('콜백 모르는 상태', '/callback/github?code=admin&state=unknown'),
        get('콜백 모르는 제공자', '/callback/gitlab?code=a&state=b'),
        post('이동 없이 주소만', '/sign-in/social', {
            provider: 'google',
            callbackURL: BLOG,
            disableRedirect: true,
            scopes: ['extra'],
            loginHint: 'a@b.c',
        }),
        post('콜백 주소 생략', '/sign-in/social', { provider: 'github' }),
        post('모르는 제공자', '/sign-in/social', { provider: 'gitlab' }),
        post('제공자 누락', '/sign-in/social', {}),
        post('허용되지 않은 콜백', '/sign-in/social', { provider: 'github', callbackURL: 'https://evil.example/x' }),
        post('이중 슬래시 콜백', '/sign-in/social', { provider: 'github', callbackURL: '//evil.example' }),
        post('허용되지 않은 출처', '/sign-in/social', { provider: 'github', callbackURL: BLOG }, { headers: { origin: 'https://evil.example' } }),
        post('쿠키와 허용되지 않은 출처', '/sign-out', {}, { headers: { origin: 'https://evil.example' }, actor: 'user' }),
        post('쿠키가 있고 출처 없음', '/sign-out', {}, { headers: {}, actor: 'user' }),
        post(
            'seok.dev 출처',
            '/sign-in/social',
            { provider: 'github', callbackURL: 'https://a.seok.dev/x' },
            { headers: { origin: 'https://a.seok.dev' } },
        ),
        get('연결된 계정 비로그인', '/list-accounts'),
        get('연결된 계정', '/list-accounts', { actor: 'admin' }),
        post('이름 수정', '/update-user', { name: '새 이름' }, { actor: 'user' }),
        post('이미지 수정', '/update-user', { image: 'https://example.test/new.png' }, { actor: 'user' }),
        post('이메일은 수정 불가', '/update-user', { email: 'x@example.test' }, { actor: 'user' }),
        post('역할은 수정 불가', '/update-user', { role: 'admin' }, { actor: 'user' }),
        post('빈 수정', '/update-user', {}, { actor: 'user' }),
        post('수정 비로그인', '/update-user', { name: 'x' }),
        get('세션 목록', '/list-sessions', { actor: 'user' }),
        post('세션 하나 끊기', '/revoke-session', { token: 'compare-session-token-stale-0001' }, { actor: 'user' }),
        post('다른 세션 끊기', '/revoke-other-sessions', {}, { actor: 'user' }),
        // This comes after the requests that show or end sessions, so that both servers have the same ones until then.
        ...flow('link').map((compareCase) => (compareCase.name === '콜백 link' ? { ...compareCase, intended: NOT_LINKED } : compareCase)),
        get('Google 액세스 토큰', '/account-info', { actor: 'admin' }),
        post('액세스 토큰', '/get-access-token', { providerId: 'google' }, { actor: 'admin' }),
        post('토큰 갱신', '/refresh-token', { providerId: 'google' }, { actor: 'admin' }),
        post('계정 연결 시작', '/link-social', { provider: 'google', callbackURL: BLOG }, { actor: 'user' }),
        post('오래된 세션으로 연결 해제', '/unlink-account', { accountId: 'compare-account-google' }, { actor: 'admin' }),
        {
            ...withSignedIn('fresh', post('하나 남은 로그인 수단 연결 해제', '', {}), () => ({
                method: 'POST',
                path: '/api/auth/unlink-account',
                json: { accountId: 'compare-account-github' },
            })),
            intended: { status: 400, reason: '마지막 로그인 수단은 끊지 못한다' },
        },
        ...[
            post('이메일 로그인', '/sign-in/email', { email: 'a@example.test', password: 'password' }),
            post('이메일 가입', '/sign-up/email', { email: 'a@example.test', password: 'password', name: 'a' }),
            post('비밀번호 재설정 요청', '/request-password-reset', { email: 'a@example.test' }),
            post('비밀번호 변경', '/change-password', { newPassword: 'newpassword', currentPassword: 'password' }, { actor: 'user' }),
            post('이메일 변경', '/change-email', { newEmail: 'b@example.test' }, { actor: 'user' }),
            post('탈퇴', '/delete-user', {}, { actor: 'user' }),
        ].map((compareCase) => ({ ...compareCase, intended: UNSUPPORTED })),
        get('상태 확인', '/ok'),
        get('오류 화면', '/error?error=state_mismatch'),
        get('없는 경로', '/nope'),
        { ...get('GET 로그아웃', '/sign-out', { actor: 'user' }), intended: { status: 405, reason: '지원하지 않는 메서드' } },
        post('모든 세션 끊기', '/revoke-sessions', {}, { actor: 'other' }),
        post('로그아웃', '/sign-out', {}, { actor: 'admin' }),
        post('로그인하지 않은 로그아웃', '/sign-out', {}),
        ...Array.from({ length: 4 }, (_, index) =>
            post(
                `같은 IP 로그인 ${index + 1}번째`,
                '/sign-in/social',
                { provider: 'github', callbackURL: BLOG },
                { headers: { origin: BLOG, 'x-forwarded-for': '203.0.113.99' } },
            ),
        ),
        get('로그아웃 뒤 세션', '/get-session', { actor: 'admin' }),
    ],
}
