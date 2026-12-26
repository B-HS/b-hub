import type { CapturedResponse, CompareCase, CompareSuite, Normalizer } from '../../../types'

/** The token holds the second in which it was made. */
const TOKEN: Normalizer = { pattern: /(?<=#token=)[^&]+/g, label: 'token' }

const readHeader = ({ headers }: CapturedResponse, name: string) => headers.find(([candidate]) => candidate === name)?.[1] ?? ''

const callback = (name: string, code: string): CompareCase<string> => ({
    name,
    normalize: [TOKEN],
    request: ({ state = '', cookie = '' }) => ({ path: `/auth/github/callback?code=${code}&state=${state}`, headers: { cookie } }),
})

export const signInSuite: CompareSuite<string> = {
    name: 'sign-in',
    upstream: [
        { match: /github\.com\/login\/oauth\/access_token .*"code":"new"/, body: JSON.stringify({ access_token: 'token-new' }) },
        { match: /github\.com\/login\/oauth\/access_token .*"code":"rejected"/, body: JSON.stringify({ error: 'bad_verification_code' }) },
        { match: /api\.github\.com\/user#token-new$/, body: JSON.stringify({ id: 3003, login: 'new-user' }) },
    ],
    cases: [
        {
            name: '로그인 시작',
            request: { path: '/auth/github' },
            save: (response) => ({
                state: new URL(readHeader(response, 'location')).searchParams.get('state') ?? '',
                cookie: readHeader(response, 'set-cookie').split(';')[0] ?? '',
            }),
        },
        callback('로그인', 'new'),
        callback('거절된 코드', 'rejected'),
        { name: '상태가 없는 콜백', request: { path: '/auth/github/callback?code=new' } },
        { name: '코드가 없는 콜백', request: { path: '/auth/github/callback' } },
        { name: '개발용 로그인', request: { path: '/api/auth/dev', method: 'POST', json: { login: 'someone' } } },
    ],
}
