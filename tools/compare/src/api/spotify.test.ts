import { describe, expect, test } from 'bun:test'
import { SPOTIFY_UPSTREAM } from '../cases/spotify'
import type { Actor } from '../session'
import type { UpstreamFixture } from '../types'
import { collide } from './deadlock'
import { createGate } from './gate'
import { useHub, type Hub } from './server'

const SPOTIFY = '/api/spotify'
const ACCOUNTS = `${SPOTIFY}/accounts`
const KEYS = `${SPOTIFY}/keys`
const WIDGET_TOKENS = `${SPOTIFY}/widget-tokens`
const ADMIN = `${SPOTIFY}/admin`
const PUBLIC_URL = 'https://api.gumyo.net'
const DAY_MS = 24 * 60 * 60 * 1000
const MAX_PER_KIND = 20

type Answer = { data: Record<string, unknown>; error: { code: string; fields?: unknown[] }; pagination: { total: number } }
type Account = {
    id: number
    displayName: string | null
    email: string | null
    isActive: boolean
    isLinked: boolean
    keyCount: number
    widgetTokenCount: number
}

const createCalls = (getHub: () => Hub) => {
    const call = async (method: string, path: string, actor?: Actor, json?: unknown) => {
        const response = await getHub().request(path, { method, ...(actor ? { actor } : {}), json })
        return { status: response.status, headers: response.headers, text: response.text, ...(response.json as Answer) }
    }
    /** Sends a request and tells how it went, and why if it went wrong. */
    const attempt = async (...request: Parameters<typeof call>): Promise<unknown[]> => {
        const { status, data, error } = await call(...request)
        return [status, error?.code ?? data]
    }
    const list = async <T = Record<string, unknown>>(path: string, actor: Actor = 'admin') => {
        const { status, data } = await call('GET', path, actor)
        expect([path, status]).toEqual([path, 200])
        return data as unknown as T[]
    }
    const findAccount = async (id: number, actor: Actor = 'user') => (await list<Account>(ACCOUNTS, actor)).find((account) => account.id === id)
    /** Goes through what a browser does to connect an account. */
    const connect = async (code: string, actor: Actor = 'user') => {
        const { headers } = await call('GET', `${ACCOUNTS}/connect`, actor)
        const state = new URL(headers.get('location') ?? '').searchParams.get('state') ?? ''
        const { headers: finished } = await call('GET', `${ACCOUNTS}/connect/callback?code=${code}&state=${encodeURIComponent(state)}`, actor)
        expect(finished.get('location')).toContain('success=true')
    }
    return { call, attempt, list, findAccount, connect }
}

describe('끊긴 연결', () => {
    const gate = createGate()
    const refuse = (refreshToken: string, status: number, body: string): UpstreamFixture => ({
        match: new RegExp(`api/token .*refresh_token=${refreshToken}#`),
        status,
        body,
    })
    const getHub = useHub({
        upstream: [
            { ...refuse('held', 400, '{"error":"invalid_grant"}'), hold: gate.hold },
            refuse('busy', 503, 'busy'),
            refuse('unclear', 400, 'no JSON'),
            refuse('misconfigured', 400, '{"error":"invalid_client"}'),
            { match: /api\/token .*code=again/, body: '{"access_token":"again-token","refresh_token":"again-refresh","expires_in":3600}' },
            { match: /v1\/me#again-token$/, body: '{"id":"spotify-revoked","display_name":"돌아온 사람"}' },
            { match: /currently-playing#again-token$/, body: '{"is_playing":true,"item":{"name":"다시 듣는 곡"}}' },
            ...SPOTIFY_UPSTREAM,
        ],
    })
    const { call, attempt, list, connect } = createCalls(getHub)
    const ID = 6
    const play = async () =>
        (await attempt('GET', `${SPOTIFY}/now-playing?accountId=${ID}`, 'user')).map((part) => (typeof part === 'object' ? '재생' : part))
    /** Whether an account is linked, as its owner and administrators see it. */
    const readLinks = async (id = ID) => {
        const { data } = await call('GET', `${ACCOUNTS}/${id}`, 'user')
        return [data, ...(await list(ACCOUNTS, 'user')), ...(await list(`${ADMIN}/accounts`))]
            .filter((account) => account.id === id)
            .map(({ isLinked }) => isLinked)
    }
    const setTokens = async (accessToken: string | null, refreshToken: string | null, expiresAt: string | null) =>
        getHub().sql`
            UPDATE account SET access_token = ${accessToken}, refresh_token = ${refreshToken}, access_token_expires_at = ${expiresAt}
            WHERE id = 'compare-spotify-revoked'`
    const LINKED = [true, true, true]
    const UNLINKED = [false, false, false]

    test('Spotify 가 거절하면 끊긴 것이고, 다시 연결하면 이어진다', async () => {
        expect(await readLinks()).toEqual(LINKED)
        expect(await play()).toEqual([502, 'SPOTIFY_API_ERROR'])
        expect(await readLinks()).toEqual(UNLINKED)
        expect(await readLinks(1)).toEqual(LINKED)
        getHub().takeUpstreamRequests()
        expect([await play(), getHub().takeUpstreamRequests()]).toEqual([[502, 'SPOTIFY_API_ERROR'], []])
        await connect('again')
        expect(await readLinks()).toEqual(LINKED)
        expect(await play()).toEqual([200, '재생'])
    })

    test('갱신을 거절당해도 남은 토큰은 끝날 때까지 쓴다', async () => {
        await setTokens('spotify-valid-token', 'spotify-revoked-refresh', null)
        await getHub().sql`UPDATE account SET access_token_expires_at = NOW() + INTERVAL 2 MINUTE WHERE id = 'compare-spotify-revoked'`
        for (let times = 0; times < 2; times += 1) {
            expect(await play()).toEqual([200, '재생'])
            expect(await readLinks()).toEqual(LINKED)
        }
        await setTokens('spotify-revoked-token', 'spotify-revoked-refresh', '2026-01-01')
        expect(await play()).toEqual([502, 'SPOTIFY_API_ERROR'])
        expect(await readLinks()).toEqual(UNLINKED)
    })

    test.each(['busy', 'unclear', 'misconfigured'])('다시 될 수 있는 실패로는 끊지 않는다: %s', async (refreshToken) => {
        await setTokens('spotify-revoked-token', refreshToken, '2036-01-01')
        expect(await play()).toEqual([502, 'SPOTIFY_API_ERROR'])
        expect(await readLinks()).toEqual(LINKED)
    })

    test('거절당하는 사이에 다시 연결한 토큰은 남는다', async () => {
        await setTokens('spotify-revoked-token', 'held', '2036-01-01')
        expect(await gate.whileHeld(play, async () => connect('again'))).toEqual([502, 'SPOTIFY_API_ERROR'])
        expect(await readLinks()).toEqual(LINKED)
        expect(await play()).toEqual([200, '재생'])
    })

    test('갱신할 수 없는 토큰은 만료되면 끊긴 것이다', async () => {
        for (const [refreshToken, expiresAt, expected] of [
            [null, '2026-01-01', UNLINKED],
            [null, '2036-01-01', LINKED],
            [null, null, LINKED],
            ['refresh', '2026-01-01', LINKED],
        ] as const) {
            await setTokens('token', refreshToken, expiresAt)
            expect([refreshToken, expiresAt, await readLinks()]).toEqual([refreshToken, expiresAt, expected])
        }
    })
})

describe('계정 목록', () => {
    const getHub = useHub({ upstream: SPOTIFY_UPSTREAM })
    const { call, attempt, list, findAccount, connect } = createCalls(getHub)
    const rename = async (id: number, json: unknown) => {
        expect(await attempt('PATCH', `${ACCOUNTS}/${id}`, 'user', json)).toEqual([200, { updated: true }])
        return findAccount(id)
    }

    test('연결이 살아 있는지와 딸린 키와 위젯의 수를 준다', async () => {
        const accounts = await list<Account>(ACCOUNTS, 'user')
        expect(
            accounts
                .toSorted((a, b) => a.id - b.id)
                .map(({ id, isLinked, keyCount, widgetTokenCount }) => [id, isLinked, keyCount, widgetTokenCount]),
        ).toEqual([
            [1, true, 2, 2],
            [2, true, 0, 0],
            [3, true, 0, 1],
            [4, false, 0, 0],
            [6, true, 0, 0],
        ])
        const { data } = await call('GET', `${ACCOUNTS}/1`, 'user')
        expect([data]).toEqual(accounts.filter(({ id }) => id === 1))
    })

    test('토큰이 지워졌거나 로그인 정보가 없으면 끊긴 것이다', async () => {
        await getHub().sql`UPDATE account SET access_token = NULL WHERE id = 'compare-spotify-expired'`
        await getHub().sql`DELETE FROM account WHERE id = 'compare-spotify-revoked'`
        expect([(await findAccount(2))?.isLinked, (await findAccount(6))?.isLinked, (await findAccount(1))?.isLinked]).toEqual([false, false, true])
    })

    test('이름을 비우면 null 이고, 보내지 않으면 그대로다', async () => {
        expect(await rename(1, { displayName: '내 이름' })).toMatchObject({ displayName: '내 이름', isActive: true })
        expect(await rename(1, { isActive: false })).toMatchObject({ displayName: '내 이름', isActive: false })
        expect(await rename(1, {})).toMatchObject({ displayName: '내 이름', isActive: false })
        for (const displayName of [null, '', '  ']) {
            await rename(1, { displayName: '내 이름' })
            expect(await rename(1, { displayName, isActive: true })).toMatchObject({ displayName: null, isActive: true })
        }
        expect(await attempt('PATCH', `${ACCOUNTS}/1`, 'user', { displayName: '가'.repeat(101) })).toEqual([400, 'VALIDATION_ERROR'])
        expect(await attempt('PATCH', `${ACCOUNTS}/5`, 'user', { displayName: null })).toEqual([404, 'SPOTIFY_ACCOUNT_NOT_FOUND'])
    })

    test('다시 연결해도 정한 이름이 남고, 비운 이름은 Spotify 의 이름이 된다', async () => {
        await rename(1, { displayName: '내 이름' })
        await connect('known')
        expect(await findAccount(1)).toMatchObject({ displayName: '내 이름', email: null, isLinked: true, keyCount: 2 })
        await rename(1, { displayName: null })
        await connect('known')
        expect(await findAccount(1)).toMatchObject({ displayName: '바뀐 이름' })
    })

    test('DB 가 교착을 풀려고 거래를 되돌려도 연결된다', async () => {
        getHub().takeUpstreamRequests()
        await collide(getHub(), {
            table: 'spotify_accounts',
            first: (transaction) => transaction`UPDATE spotify_accounts SET display_name = NULL WHERE id = 1`,
            second: (transaction) => transaction`UPDATE account SET scope = NULL WHERE id = 'compare-spotify-valid'`,
            send: async () => connect('known'),
        })
        expect(await findAccount(1)).toMatchObject({ displayName: '바뀐 이름', isLinked: true })
        expect(
            getHub()
                .takeUpstreamRequests()
                .filter((request) => request.includes('/api/token')),
        ).toHaveLength(1)
    })

    test('처음 연결하면 Spotify 의 이름이다', async () => {
        await connect('good', 'editor')
        expect(await list(ACCOUNTS, 'editor')).toMatchObject([
            { spotifyUserId: 'spotify new&user', displayName: '새 사람', isLinked: true, keyCount: 0, widgetTokenCount: 0 },
        ])
    })
})

describe('계정 삭제', () => {
    const getHub = useHub({ upstream: SPOTIFY_UPSTREAM })
    const { attempt, connect, list } = createCalls(getHub)
    const remove = async (id: number, actor: Actor = 'user') => attempt('DELETE', `${ACCOUNTS}/${id}`, actor)
    const readLogins = async (): Promise<string[]> => {
        const rows: { id: string }[] = await getHub().sql`SELECT id FROM account WHERE provider_id = 'spotify' ORDER BY id`
        return rows.map(({ id }) => id)
    }

    test('남의 계정은 그대로다', async () => {
        const before = await getHub().readTables()
        for (const id of [5, 999]) expect(await remove(id)).toEqual([404, 'SPOTIFY_ACCOUNT_NOT_FOUND'])
        expect(await getHub().readTables()).toEqual(before)
    })

    test('키와 위젯, 로그인 정보도 지운다. 다른 계정이 함께 쓰는 로그인 정보는 남긴다', async () => {
        expect(await remove(1)).toEqual([200, { deleted: true }])
        expect(await list(KEYS, 'user')).toEqual([])
        expect((await list(WIDGET_TOKENS, 'user')).map(({ id }) => id)).toEqual([4])
        expect(await readLogins()).toContain('compare-spotify-valid')
        expect(await remove(3)).toEqual([200, { deleted: true }])
        expect(await readLogins()).toEqual(['compare-spotify-expired', 'compare-spotify-idle', 'compare-spotify-revoked'])
        expect(await remove(1)).toEqual([404, 'SPOTIFY_ACCOUNT_NOT_FOUND'])
    })

    test('로그인 정보가 없는 계정과 남의 로그인 정보를 가리키는 계정도 지운다', async () => {
        await getHub().sql`UPDATE spotify_accounts SET better_auth_account_id = 'compare-account-github' WHERE id = 2`
        await getHub().sql`UPDATE spotify_accounts SET better_auth_account_id = 'compare-spotify-idle' WHERE id = 6`
        await getHub().sql`UPDATE account SET user_id = 'compare-user-normal' WHERE id = 'compare-account-github'`
        const before = await getHub().sql`SELECT id FROM account ORDER BY id`
        for (const id of [2, 4, 6]) expect(await remove(id)).toEqual([200, { deleted: true }])
        expect(await getHub().sql`SELECT id FROM account ORDER BY id`).toEqual(before)
    })

    test('함께 쓰는 계정을 동시에 지워도 로그인 정보가 남지 않는다', async () => {
        for (let round = 0; round < 5; round += 1) {
            await connect('good', 'operator')
            await getHub().sql`
                INSERT INTO spotify_accounts (user_id, spotify_user_id, better_auth_account_id)
                SELECT user_id, CONCAT('copy-', seq.n), better_auth_account_id
                FROM spotify_accounts JOIN (SELECT 1 AS n UNION SELECT 2 UNION SELECT 3) AS seq
                WHERE user_id = 'compare-user-operator'`
            const ids = (await list<Account>(ACCOUNTS, 'operator')).map(({ id }) => id)
            const answers = await Promise.all(ids.map((id) => remove(id, 'operator')))
            expect(answers).toEqual(ids.map(() => [200, { deleted: true }]))
            const left: unknown[] = await getHub().sql`SELECT id FROM account WHERE user_id = 'compare-user-operator'`
            expect(left).toEqual([])
        }
    })

    test('한 계정을 동시에 연결해도 로그인 정보는 하나다', async () => {
        await Promise.all([connect('good', 'editor'), connect('good', 'editor'), connect('good', 'editor')])
        const logins: unknown[] = await getHub().sql`SELECT id FROM account WHERE user_id = 'compare-user-editor'`
        expect(logins).toHaveLength(1)
        const [account] = await list<Account>(ACCOUNTS, 'editor')
        expect(await remove(account?.id ?? 0, 'editor')).toEqual([200, { deleted: true }])
        expect(await getHub().sql`SELECT id FROM account WHERE user_id = 'compare-user-editor'`).toHaveLength(0)
    })
})

describe('키와 위젯 발급', () => {
    const getHub = useHub({ upstream: SPOTIFY_UPSTREAM })
    const { call, attempt, list } = createCalls(getHub)
    const play = async (key: string): Promise<unknown[]> => {
        const { status, json } = await getHub().request(`${SPOTIFY}/now-playing`, { headers: { 'x-spotify-key': key } })
        return [status, (json as Answer).error?.code]
    }

    test('키는 만료를 정할 수 있고 목록의 값과 같다', async () => {
        for (const [expiresInDays, lifetime] of [
            [undefined, null],
            [1, DAY_MS],
            [365, 365 * DAY_MS],
        ] as const) {
            const { status, data } = await call('POST', KEYS, 'user', { spotifyAccountId: 1, name: '새 키', expiresInDays })
            const { key, ...rest } = data
            expect([status, key]).toEqual([200, expect.stringMatching(/^[0-9a-f]{64}$/)])
            expect(rest).toEqual({
                id: expect.any(Number),
                name: '새 키',
                expiresAt: lifetime === null ? null : expect.any(String),
                createdAt: expect.any(String),
            })
            if (lifetime !== null) expect(Date.parse(String(rest.expiresAt)) - Date.parse(String(rest.createdAt))).toBe(lifetime)
            const listed = (await list(KEYS, 'user')).find(({ id }) => id === rest.id)
            expect(listed).toEqual({ ...rest, spotifyAccountId: 1, lastUsedAt: null })
            expect(await play(String(key))).toEqual([200, undefined])
        }
    })

    test('만료일이 지난 키는 거절한다', async () => {
        const { data } = await call('POST', KEYS, 'user', { spotifyAccountId: 1, expiresInDays: 1 })
        await getHub().sql`UPDATE spotify_api_keys SET expires_at = expires_at - INTERVAL 25 HOUR WHERE id = ${Number(data.id)}`
        expect(await play(String(data.key))).toEqual([401, 'SPOTIFY_KEY_INVALID'])
    })

    test('위젯은 만료 대신 주소 세 개를 주고, 모두 열린다', async () => {
        const { status, headers, data } = await call('POST', WIDGET_TOKENS, 'user', { spotifyAccountId: 1, name: '새 위젯' })
        expect([status, headers.get('cache-control')]).toEqual([200, 'private, no-store'])
        const { token, urls, ...rest } = data as { token: string; urls: Record<string, string> }
        expect(token).toMatch(/^[0-9a-f]{32}$/)
        expect(rest).toEqual({ id: expect.any(Number), name: '새 위젯', createdAt: expect.any(String) })
        expect(Object.keys(urls)).toEqual(['image', 'widget', 'data'])
        const kinds: unknown[] = []
        for (const url of Object.values(urls)) {
            expect(url).toStartWith(`${PUBLIC_URL}/api/spotify/playing/${token}`)
            const opened = await getHub().request(url.slice(PUBLIC_URL.length))
            kinds.push([opened.status, opened.headers.get('content-type')?.split(';')[0]])
        }
        expect(kinds).toEqual([
            [200, 'image/svg+xml'],
            [200, 'text/html'],
            [200, 'application/json'],
        ])
    })

    test('잘못된 값과 남의 계정을 거절한다', async () => {
        const before = await getHub().readTables()
        for (const expiresInDays of [0, 366, -1, '1'])
            expect(await attempt('POST', KEYS, 'user', { spotifyAccountId: 1, expiresInDays })).toEqual([400, 'VALIDATION_ERROR'])
        for (const path of [KEYS, WIDGET_TOKENS]) {
            expect(await attempt('POST', path, 'user', { spotifyAccountId: 5 })).toEqual([404, 'SPOTIFY_ACCOUNT_NOT_FOUND'])
            expect(await attempt('POST', path, 'user', { spotifyAccountId: 1, name: '가'.repeat(101) })).toEqual([400, 'VALIDATION_ERROR'])
            expect(await attempt('POST', path, 'user', {})).toEqual([400, 'VALIDATION_ERROR'])
        }
        expect(await getHub().readTables()).toEqual(before)
    })

    test.each([KEYS, WIDGET_TOKENS])('동시에 요청해도 정해진 개수까지만 만들고 종류마다 따로 센다: %s', async (path) => {
        const create = async () => attempt('POST', path, 'admin', { spotifyAccountId: 5 })
        const answers = await Promise.all(Array.from({ length: MAX_PER_KIND + 2 }, create))
        expect(answers.filter(([status]) => status !== 200)).toEqual(Array(3).fill([400, 'CREDENTIAL_LIMIT_EXCEEDED']))
        const items = await list(path)
        expect(items).toHaveLength(MAX_PER_KIND)
        expect((await attempt('DELETE', `${path}/${items.at(-1)?.id}`, 'admin'))[0]).toBe(200)
        expect([(await create())[0], (await create())[0]]).toEqual([200, 400])
        expect((await attempt('POST', path, 'user', { spotifyAccountId: 1 }))[0]).toBe(200)
    })
})

describe('키와 위젯 폐기', () => {
    const getHub = useHub()
    const { attempt, list } = createCalls(getHub)

    test('남의 것과 없는 것은 404 이고 그대로 남는다', async () => {
        const before = await getHub().readTables()
        for (const [method, path, code] of [
            ['DELETE', `${KEYS}/3`, 'NOT_FOUND'],
            ['DELETE', `${KEYS}/999`, 'NOT_FOUND'],
            ['DELETE', `${WIDGET_TOKENS}/2`, 'SPOTIFY_WIDGET_TOKEN_NOT_FOUND'],
            ['DELETE', `${WIDGET_TOKENS}/999`, 'SPOTIFY_WIDGET_TOKEN_NOT_FOUND'],
            ['PATCH', `${WIDGET_TOKENS}/2/active`, 'SPOTIFY_WIDGET_TOKEN_NOT_FOUND'],
            ['PATCH', `${WIDGET_TOKENS}/999/active`, 'SPOTIFY_WIDGET_TOKEN_NOT_FOUND'],
        ] as const) {
            expect([path, await attempt(method, path, 'user', { isActive: false })]).toEqual([path, [404, code]])
        }
        expect(await getHub().readTables()).toEqual(before)
    })

    test('두 번째 폐기는 404 다', async () => {
        for (const [path, code] of [
            [`${KEYS}/1`, 'NOT_FOUND'],
            [`${WIDGET_TOKENS}/1`, 'SPOTIFY_WIDGET_TOKEN_NOT_FOUND'],
        ] as const) {
            expect(await attempt('DELETE', path, 'user')).toEqual([200, { deleted: true }])
            expect(await attempt('DELETE', path, 'user')).toEqual([404, code])
        }
    })

    test('위젯을 같은 값으로 다시 바꿔도 된다', async () => {
        for (const isActive of [false, false, true]) {
            expect(await attempt('PATCH', `${WIDGET_TOKENS}/3/active`, 'user', { isActive })).toEqual([200, { id: 3, isActive }])
            expect(await list(WIDGET_TOKENS, 'user')).toContainEqual(expect.objectContaining({ id: 3, isActive }))
        }
    })
})

describe('관리자가 보는 Spotify', () => {
    const getHub = useHub({ upstream: SPOTIFY_UPSTREAM })
    const { call, attempt, list } = createCalls(getHub)
    const owner = { userId: 'compare-user-normal', userEmail: 'user@example.test' }

    test('본인용에 주인을 더한 모양이다', async () => {
        const accountNames: Record<number, string> = { 1: '듣는 사람', 3: '꺼짐' }
        const byId = (items: Record<string, unknown>[]) => items.toSorted((a, b) => Number(a.id) - Number(b.id))
        for (const [name, additions, count] of [
            ['accounts', () => ({}), 5],
            ['keys', (account: number) => ({ accountName: accountNames[account] }), 2],
            ['widget-tokens', (account: number) => ({ accountName: accountNames[account], updatedAt: '2026-06-01T00:00:00.000Z' }), 3],
        ] as const) {
            const mine = await list(`${SPOTIFY}/${name}`, 'user')
            const seen = await list(`${ADMIN}/${name}?userId=${owner.userId}`)
            expect(seen).toHaveLength(count)
            expect(byId(seen)).toEqual(byId(mine).map((item) => ({ ...item, ...owner, ...additions(Number(item.spotifyAccountId)) })))
            for (const secret of ['token"', 'access', new Bun.CryptoHasher('sha256').update('spotify-key').digest('hex')])
                expect((await call('GET', `${ADMIN}/${name}`, 'admin')).text).not.toContain(secret)
        }
    })

    test('이름이 없는 계정은 Spotify 의 사용자 ID 로 부른다', async () => {
        await getHub().sql`UPDATE spotify_accounts SET display_name = NULL WHERE id = 5`
        for (const name of ['keys', 'widget-tokens'])
            expect(await list(`${ADMIN}/${name}?accountId=5`)).toMatchObject([{ accountName: 'spotify-idle' }])
    })

    test('조건으로 거른다', async () => {
        for (const [path, expected] of [
            ['accounts', [6, 5, 4, 3, 2, 1]],
            ['accounts?q=listener', [1]],
            ['accounts?q=admin@', [5]],
            [`accounts?q=${encodeURIComponent('끊김')}`, [4]],
            ['accounts?q=_', []],
            ['accounts?isActive=false', [3]],
            ['accounts?userId=compare-user-normal&isActive=true&limit=2&page=2', [2, 1]],
            ['keys', [3, 2, 1]],
            [`keys?q=${encodeURIComponent('스크립트')}`, [1]],
            ['keys?accountId=5', [3]],
            ['keys?userId=compare-user-normal', [2, 1]],
            ['widget-tokens', [4, 3, 2, 1]],
            [`widget-tokens?q=${encodeURIComponent('블로그')}`, [1]],
            ['widget-tokens?isActive=false', [3]],
            ['widget-tokens?accountId=1&isActive=true', [1]],
            ['widget-tokens?q=admin@', [2]],
        ] as const)
            expect([path, (await list(`${ADMIN}/${path}`)).map(({ id }) => id)]).toEqual([path, [...expected]])
        for (const path of ['accounts?isActive=yes', 'keys?accountId=a', 'widget-tokens?limit=101'])
            expect([path, (await call('GET', `${ADMIN}/${path}`, 'admin')).status]).toEqual([path, 400])
    })

    test('위젯을 끄면 그림이 나오지 않는다', async () => {
        const draw = async () => (await getHub().request(`${SPOTIFY}/playing/widget-playing`)).status
        const activate = async (id: number, json: unknown) => attempt('PATCH', `${ADMIN}/widget-tokens/${id}`, 'admin', json)
        expect(await draw()).toBe(200)
        for (const isActive of [false, false]) expect(await activate(1, { isActive })).toEqual([200, { id: 1, isActive }])
        expect(await draw()).toBe(403)
        expect(await activate(1, { isActive: true })).toEqual([200, { id: 1, isActive: true }])
        expect(await draw()).toBe(200)
        expect(await activate(999, { isActive: true })).toEqual([404, 'SPOTIFY_WIDGET_TOKEN_NOT_FOUND'])
        for (const json of [{}, { isActive: 'no' }, { isActive: null }]) expect(await activate(1, json)).toEqual([400, 'VALIDATION_ERROR'])
    })

    test('폐기한 키로는 부를 수 없다', async () => {
        const play = async () => (await getHub().request(`${SPOTIFY}/now-playing`, { headers: { 'x-spotify-key': 'spotify-key' } })).status
        expect(await play()).toBe(200)
        expect(await attempt('DELETE', `${ADMIN}/keys/1`, 'admin')).toEqual([200, { id: 1 }])
        expect(await attempt('DELETE', `${ADMIN}/keys/1`, 'admin')).toEqual([404, 'NOT_FOUND'])
        expect(await play()).toBe(401)
    })
})
