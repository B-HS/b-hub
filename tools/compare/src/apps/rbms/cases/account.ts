import type { CapturedResponse, CompareCase, CompareSuite } from '../../../types'

const PUBLIC_URL = 'https://rbms.example.test'
/** The game never uses the cookie that the original also gives it. */
const WITHOUT_COOKIE: Partial<CompareCase<string>> = { omissions: ['header set-cookie'] }
/** The accounts are in a table of another shape, so only what the answers say about them is compared. */
const WITHOUT_ACCOUNT: Partial<CompareCase<string>> = { ignoredTables: ['rbms_account'] }
const SESSION_REASON = '세션과 계정의 답은 모든 사이트가 같은 모양이다'

const PASSWORD = 'compare-password-한글'
const NEW_PLAYER = { api_version: 1, id: 'new-player', password: PASSWORD, email: 'new@example.test', name: '새 플레이어' }

const get = (name: string, path: string, actor?: string): CompareCase<string> => ({ name, request: { path, actor } })
const post = (name: string, path: string, json: unknown, actor?: string): CompareCase<string> => ({
    name,
    request: { method: 'POST', path, json, actor },
})

const readToken = ({ body }: CapturedResponse) => {
    const { token = '' }: { token?: string } = JSON.parse(body)
    return { token }
}

export const accountSuite: CompareSuite<string> = {
    name: 'account',
    cases: [
        get('상태', '/api/health'),
        get('버전', '/api/version'),
        get('나 비로그인', '/api/auth/me'),
        get('나', '/api/auth/me', 'owner'),
        get('게임의 나', '/api/auth/me', 'game'),
        { ...get('세션', '/api/auth/get-session', 'owner'), intended: { status: 200, reason: SESSION_REASON } },
        { ...post('게임의 가입', '/api/auth/register', NEW_PLAYER), ...WITHOUT_COOKIE, ...WITHOUT_ACCOUNT, save: readToken },
        { name: '가입한 토큰', request: ({ token }) => ({ path: '/api/auth/me', headers: { authorization: `Bearer ${token}` } }) },
        post('겹치는 가입', '/api/auth/register', NEW_PLAYER),
        post('짧은 비밀번호', '/api/auth/register', { ...NEW_PLAYER, id: 'short', password: '1234567' }),
        { ...post('게임의 로그인', '/api/auth/login', { id: 'new-player', password: PASSWORD }), ...WITHOUT_COOKIE },
        post('틀린 비밀번호', '/api/auth/login', { id: 'new-player', password: 'wrong-password' }),
        {
            name: '웹의 로그인',
            request: {
                method: 'POST',
                path: '/api/fe/auth/login',
                json: { id: 'new-player', password: PASSWORD },
                rustHeaders: { origin: PUBLIC_URL },
            },
            intended: { status: 200, reason: SESSION_REASON },
        },
        get('토큰 목록', '/api/fe/tokens', 'owner'),
        get('플레이어', '/api/players/owner'),
        get('없는 플레이어', '/api/players/nobody'),
        get('관리자가 아닌 사용자', '/api/admin/builds', 'owner'),
        get('관리자', '/api/admin/builds', 'admin'),
        get('없는 주소', '/api/auth/sign-in/email'),
    ],
}
