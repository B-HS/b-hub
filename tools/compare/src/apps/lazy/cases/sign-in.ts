import type { CapturedResponse, CompareCase, CompareSuite, Normalizer, RequestSpec, Saved } from '../../../types'

type Case = CompareCase<string>
type HubRequest = RequestSpec<string>['rust']

const HUB_ORIGIN = 'https://api.gumyo.net'
const HUB_SIGN_IN = { status: 302, reason: 'hub 를 거쳐 GitHub 로 간다' }

const NORMALIZERS: Normalizer[] = [
    // The token holds the second in which it was made.
    { pattern: /(?<=#token=)[^&]+/g, label: 'token' },
    { pattern: /^(?:oauth_state|__Host-lazy\.sso)=; Max-Age=0; Path=\/.*$/g, label: 'forgotten' },
]

const readHeader = ({ headers }: CapturedResponse, name: string) => headers.find(([candidate]) => candidate === name)?.[1] ?? ''
const readCookies = ({ headers }: CapturedResponse) =>
    headers.filter(([name, value]) => name === 'set-cookie' && !value.includes('Max-Age=0')).map(([, value]) => value.split(';')[0] ?? '')

/** Remembers where to go next, and the cookies of the hub next to those of the site. */
const saveStep = (response: CapturedResponse): Saved => {
    const location = readHeader(response, 'location')
    const url = new URL(location)
    const hubCookies: Saved = url.origin === HUB_ORIGIN ? {} : { hubCookie: readCookies(response).join('; ') }
    return { location, state: url.searchParams.get('state') ?? '', ...hubCookies }
}

const start = (name: string): Case => ({
    name,
    intended: HUB_SIGN_IN,
    request: { path: '/auth/github' },
    save: (response) => ({ ...saveStep(response), siteState: saveStep(response).state ?? '', cookie: readCookies(response).join('; ') }),
})

/** The original has nothing to do while the new hub goes on. */
const hubStep = (name: string, toRequest: (saved: Saved) => HubRequest, save?: Case['save']): Case => ({
    name,
    intended: HUB_SIGN_IN,
    request: (saved) => ({ path: '/auth/github', rust: toRequest(saved) }),
    save,
})
const saveRust = (save: (response: CapturedResponse) => Saved) => (response: CapturedResponse) =>
    readHeader(response, 'location').startsWith('https://github.com/login/oauth/authorize?client_id=compare-github-id&redirect_uri=')
        ? {}
        : save(response)

const pathOf = (address = '') => address.replace(HUB_ORIGIN, '')

/** Everything that happens between the button and the way back. */
const throughHub = (code: string): Case[] => [
    hubStep(`${code}: hub 가 GitHub 로 보낸다`, ({ location }) => ({ path: pathOf(location) }), saveRust(saveStep)),
    hubStep(
        `${code}: GitHub 가 hub 로 돌려보낸다`,
        ({ state, hubCookie = '' }) => ({ path: `/api/auth/callback/github?code=${code}&state=${state}`, headers: { cookie: hubCookie } }),
        saveRust((response) => ({ location: readHeader(response, 'location'), hubCookie: readCookies(response).join('; ') })),
    ),
    hubStep(
        `${code}: hub 가 코드를 만든다`,
        ({ location, hubCookie = '' }) => ({ path: pathOf(location), headers: { cookie: hubCookie } }),
        saveRust((response) => ({ siteCode: new URL(readHeader(response, 'location')).searchParams.get('code') ?? '' })),
    ),
]

/** Compares the last address, which the application waits for. */
const callback = (name: string, toQuery: (saved: Saved) => string, toHubQuery = toQuery): Case => ({
    name,
    normalize: NORMALIZERS,
    additions: ['header referrer-policy'],
    ignoredRequests: /github\.com/,
    request: (saved) => {
        const path = (query: string) => `/auth/github/callback${query}`
        const { cookie = '' } = saved
        return { path: path(toQuery(saved)), headers: { cookie }, rust: { path: `/api/lazy${path(toHubQuery(saved))}` } }
    },
})

export const signInSuite: CompareSuite<string> = {
    name: 'sign-in',
    upstream: [
        { match: /github\.com\/login\/oauth\/access_token .*(?:"code":"new"|\bcode=new\b)/, body: JSON.stringify({ access_token: 'token-new' }) },
        {
            match: /github\.com\/login\/oauth\/access_token .*(?:"code":"rejected"|\bcode=rejected\b)/,
            body: JSON.stringify({ error: 'bad_verification_code' }),
        },
        { match: /api\.github\.com\/user#token-new$/, body: JSON.stringify({ id: 3003003, login: 'new-user' }) },
        {
            match: /api\.github\.com\/user\/emails#token-new$/,
            body: JSON.stringify([{ email: 'new-user@example.test', primary: true, verified: true }]),
        },
    ],
    cases: [
        start('거절될 로그인 시작'),
        hubStep('rejected: hub 가 GitHub 로 보낸다', ({ location }) => ({ path: pathOf(location) }), saveRust(saveStep)),
        hubStep('rejected: GitHub 가 hub 로 돌려보낸다', ({ state, hubCookie = '' }) => ({
            path: `/api/auth/callback/github?code=rejected&state=${state}`,
            headers: { cookie: hubCookie },
        })),
        callback(
            '거절된 코드',
            ({ siteState }) => `?code=rejected&state=${siteState}`,
            ({ siteState }) => `?error=invalid_code&state=${siteState}`,
        ),
        callback('모르는 코드', ({ siteState }) => `?code=rejected&state=${siteState}`),
        callback('사용자가 거절한 콜백', ({ siteState }) => `?error=access_denied&state=${siteState}`),
        start('로그인 시작'),
        ...throughHub('new'),
        callback(
            '로그인',
            ({ siteState }) => `?code=new&state=${siteState}`,
            ({ siteState, siteCode }) => `?code=${siteCode}&state=${siteState}`,
        ),
        callback('상태가 다른 콜백', () => '?code=new&state=other'),
        callback('상태가 없는 콜백', () => '?code=new'),
        callback('코드가 없는 콜백', () => ''),
        callback('코드가 빈 콜백', ({ siteState }) => `?code=&state=${siteState}`),
        { name: '개발용 로그인', request: { path: '/api/auth/dev', method: 'POST', json: { login: 'someone' } } },
        { name: '로그인 주소의 틀린 방식', request: { path: '/auth/github', method: 'POST' } },
    ],
}
