import type { CapturedResponse, CompareCase, CompareSuite, Saved, UpstreamFixture } from '../types'
import { RANDOM, createIdToken, get, post } from './auth'

const ADMIN = { actor: 'admin' } as const
const USER = { actor: 'user' } as const
const TOKENS = [...RANDOM, { pattern: /(?<=admin_session=|dont_remember=)[^;\s]+/g, label: 'cookie' }]
const PASSWORDS_DISABLED = { status: 400, reason: '비밀번호 로그인을 꺼 두었으므로 비밀번호를 저장하지 않는다' }
const KNOWN_ROLES = { status: 400, reason: '정의된 역할만 줄 수 있다' }
const COOKIES_ONCE = { status: 200, reason: '지웠다가 바로 다시 쓰는 쿠키는 한 번만 보낸다' }
const KEEPS_COOKIES = { status: 401, reason: '끝난 세션의 쿠키는 세션 조회 때 지운다' }
const LAST_ADMIN = { status: 409, reason: '관리자가 한 명은 남아야 한다' }
const NOT_FOUND_FIRST = { status: 200, reason: '없는 필드로 거른 결과는 비어 있다' }

const UPSTREAM: UpstreamFixture[] = [
    {
        match: /oauth2\.googleapis\.com\/token .*refresh_token=mail-expired-refresh/,
        body: JSON.stringify({
            access_token: 'renewed-token',
            expires_in: 3600,
            id_token: createIdToken({
                sub: '9',
                name: '구글 이름',
                email: 'google@example.test',
                email_verified: true,
                picture: 'https://example.test/g.png',
            }),
        }),
    },
    {
        match: /oauth2\.googleapis\.com\/token .*refresh_token=mail-valid-refresh/,
        body: JSON.stringify({ access_token: 'next-token', refresh_token: 'next-refresh' }),
    },
    { match: /oauth2\.googleapis\.com\/token/, status: 400, body: JSON.stringify({ error: 'invalid_grant' }) },
]

const admin = (path: string, body?: unknown, extra: Partial<CompareCase> = {}): CompareCase => ({
    ...(body === undefined
        ? get(`관리자 ${path}`, `/admin${path}`, ADMIN)
        : post(`관리자 ${path} ${JSON.stringify(body)}`, `/admin${path}`, body, ADMIN)),
    normalize: TOKENS,
    ...extra,
})
const readCookies = ({ headers }: CapturedResponse) =>
    headers
        .filter(([name, value]) => name === 'set-cookie' && !value.includes('Max-Age=0'))
        .map(([, value]) => value.split(';')[0])
        .join('; ')
const withCookies = ({ request, ...rest }: CompareCase): CompareCase => ({
    ...rest,
    normalize: TOKENS,
    request: (saved: Saved) => {
        const { actor: _, ...spec } = typeof request === 'function' ? request(saved) : request
        return { ...spec, headers: { ...spec.headers, cookie: saved.impersonation ?? '' } }
    },
})

const ENDPOINTS = [
    ['/set-role', { userId: 'compare-user-other', role: 'user' }],
    ['/create-user', { email: 'x@example.test', name: 'x' }],
    ['/update-user', { userId: 'compare-user-other', data: { name: 'x' } }],
    ['/list-user-sessions', { userId: 'compare-user-other' }],
    ['/ban-user', { userId: 'compare-user-other' }],
    ['/unban-user', { userId: 'compare-user-other' }],
    ['/impersonate-user', { userId: 'compare-user-other' }],
    ['/stop-impersonating', {}],
    ['/revoke-user-session', { sessionToken: 'x' }],
    ['/revoke-user-sessions', { userId: 'compare-user-other' }],
    ['/remove-user', { userId: 'compare-user-other' }],
    ['/set-user-password', { userId: 'compare-user-other', newPassword: 'password' }],
    ['/has-permission', { permissions: { user: ['list'] } }],
] as const

export const authAdminSuite: CompareSuite = {
    name: 'auth-admin',
    upstream: UPSTREAM,
    cases: [
        ...ENDPOINTS.flatMap(([path, body]) => [
            post(`비로그인 ${path}`, `/admin${path}`, body),
            post(`권한 없음 ${path}`, `/admin${path}`, body, USER),
        ]),
        ...['/get-user?id=compare-user-other', '/list-users'].flatMap((path) => [
            get(`비로그인 ${path}`, `/admin${path}`),
            get(`권한 없음 ${path}`, `/admin${path}`, USER),
        ]),
        admin('/get-user?id=compare-user-banned'),
        admin('/get-user?id=nobody'),
        admin('/get-user'),
        admin('/list-users'),
        admin('/list-users?limit=2&offset=1&sortBy=createdAt&sortDirection=desc'),
        admin('/list-users?searchValue=user&searchField=email&searchOperator=starts_with'),
        admin('/list-users?searchValue=.test&searchOperator=ends_with&sortBy=email'),
        admin('/list-users?searchValue=%EC%82%AC%EC%9A%A9%EC%9E%90&searchField=name'),
        admin('/list-users?filterField=role&filterValue=admin'),
        admin('/list-users?filterField=banned&filterValue=true&sortBy=id'),
        admin('/list-users?filterField=role&filterOperator=ne&filterValue=admin'),
        admin('/list-users?filterField=role&filterOperator=in&filterValue=admin&filterValue=user&sortBy=id'),
        admin('/list-users?sortBy=nothing', undefined, { intended: NOT_FOUND_FIRST }),
        admin('/list-users?searchField=role&searchValue=a'),
        admin('/has-permission', { permissions: { user: ['list', 'ban'], session: ['revoke'] } }),
        admin('/has-permission', { permissions: { user: ['impersonate-admins'] } }),
        admin('/has-permission', { permissions: { nothing: ['list'] } }),
        admin('/has-permission', {}),
        admin('/create-user', { email: 'Made@Example.test', name: '만든 사용자' }),
        admin('/create-user', {
            email: 'editor@example.test',
            name: '편집자',
            role: ['editor', 'operator'],
            data: { image: 'https://example.test/e.png' },
        }),
        admin('/create-user', { email: 'made@example.test', name: '중복' }),
        admin('/create-user', { email: 'not an address', name: '이름' }),
        admin('/create-user', { email: 'pw@example.test', name: '이름', password: 'password' }, { intended: PASSWORDS_DISABLED }),
        admin('/create-user', { name: '이름' }),
        admin('/set-role', { userId: 'compare-user-other', role: 'editor' }),
        admin('/set-role', { userId: 'compare-user-other', role: ['user', 'operator'] }),
        admin('/set-role', { userId: 'nobody', role: 'king' }, { intended: KNOWN_ROLES }),
        admin('/set-role', { userId: 'nobody', role: 'user' }),
        admin('/set-role', { userId: 'compare-user-other' }),
        admin('/update-user', { userId: 'compare-user-other', data: { name: '고친 이름', image: null, unknown: 1 } }),
        admin('/update-user', { userId: 'compare-user-other', data: { email: 'NEW@example.test', emailVerified: true } }),
        admin('/update-user', { userId: 'compare-user-other', data: { email: 'user@example.test' } }),
        admin('/update-user', { userId: 'compare-user-other', data: { email: 'nothing' } }),
        admin('/update-user', { userId: 'compare-user-other', data: { role: 'user' } }),
        admin('/update-user', { userId: 'compare-user-other', data: { role: 1 } }),
        admin('/update-user', { userId: 'compare-user-other', data: {} }),
        admin('/update-user', { userId: 'compare-user-other', data: { password: 'x' } }),
        admin('/update-user', { userId: 'compare-user-other', data: { id: 'x' } }),
        admin('/update-user', { userId: 'compare-user-admin', data: { banned: true } }),
        admin('/update-user', { userId: 'nobody', data: { name: 'x' } }),
        admin('/set-user-password', { userId: 'compare-user-other', newPassword: 'password1' }, { intended: PASSWORDS_DISABLED }),
        admin('/list-user-sessions', { userId: 'compare-user-normal' }),
        admin('/list-user-sessions', { userId: 'nobody' }),
        admin('/revoke-user-session', { sessionToken: 'compare-session-token-stale-0001' }),
        admin('/revoke-user-session', {}),
        admin('/impersonate-user', { userId: 'compare-user-admin' }),
        admin('/impersonate-user', { userId: 'nobody' }),
        admin('/impersonate-user', { userId: 'compare-user-banned' }),
        admin(
            '/impersonate-user',
            { userId: 'compare-user-normal' },
            { intended: COOKIES_ONCE, save: (response) => ({ impersonation: readCookies(response) }) },
        ),
        withCookies(get('대신 보는 중 세션', '/get-session')),
        withCookies(get('대신 보는 중 세션 목록', '/list-sessions')),
        withCookies(post('대신 보는 중 관리 기능', '/admin/ban-user', { userId: 'compare-user-other' })),
        withCookies(post('대신 보기 끝내기', '/admin/stop-impersonating', {})),
        { ...withCookies(post('대신 보기 두 번 끝내기', '/admin/stop-impersonating', {})), intended: KEEPS_COOKIES },
        admin('/stop-impersonating', {}),
        admin('/ban-user', { userId: 'compare-user-admin' }),
        admin('/ban-user', { userId: 'nobody' }),
        admin('/ban-user', { userId: 'compare-user-other', banReason: '도배', banExpiresIn: 3600 }),
        admin('/ban-user', { userId: 'compare-user-released' }),
        admin('/unban-user', { userId: 'compare-user-other' }),
        admin('/unban-user', { userId: 'nobody' }),
        admin('/revoke-user-sessions', { userId: 'compare-user-banned' }),
        admin('/remove-user', { userId: 'compare-user-admin' }),
        admin('/remove-user', { userId: 'nobody' }),
        admin('/remove-user', { userId: 'compare-user-released' }),
        ...['/get-access-token', '/refresh-token'].flatMap((path) => [
            post(`비로그인 ${path}`, path, { accountId: 'compare-mail-valid' }),
            post(`없는 계정 ${path}`, path, { accountId: 'nothing' }, USER),
            post(`남의 계정 ${path}`, path, { accountId: 'compare-mail-valid' }, ADMIN),
            post(`모르는 제공자 ${path}`, path, { accountId: 'compare-account-github' }, USER),
            post(`아직 쓸 수 있는 토큰 ${path}`, path, { accountId: 'compare-mail-valid' }, USER),
            post(`끝난 토큰 ${path}`, path, { accountId: 'compare-mail-expired' }, USER),
            post(`거절된 토큰 ${path}`, path, { accountId: 'compare-mail-revoked' }, USER),
            post(`토큰 없는 계정 ${path}`, path, { accountId: 'compare-account-github' }, ADMIN),
        ]),
        get('계정 정보 비로그인', '/account-info?accountId=compare-mail-expired'),
        get('계정 정보', '/account-info?accountId=compare-mail-expired', USER),
        get('계정 정보 신원 토큰 없음', '/account-info?accountId=compare-mail-valid', USER),
        get('계정 정보 토큰 없음', '/account-info?accountId=compare-account-github', ADMIN),
        post('세션 수정', '/update-session', { nothing: 1 }, USER),
        post('세션 수정 비로그인', '/update-session', {}),
        // The original has no administrator from here on.
        admin('/set-role', { userId: 'compare-user-admin', role: 'user' }, { intended: LAST_ADMIN }),
    ],
}
