import { describe, expect, test } from 'bun:test'
import { AI_UPSTREAM } from '../cases/ai'
import { createSessionCookie, type Actor } from '../session'
import type { UpstreamFixture } from '../types'
import { collide } from './deadlock'
import { createGate } from './gate'
import { useHub, type Hub } from './server'

const PROVIDERS = '/api/ai/providers'
const ADMIN_PROVIDERS = '/api/ai/admin/providers'
const LIMIT = 30
const LONG_ID = 'l'.repeat(101)

type Connection = { id: number; provider: string; status: string; statusDetail: string | null; displayName: string; modelsFetchedAt: string | null }
type Answer = { data: Record<string, unknown>; error: { code: string; fields?: unknown[] }; pagination: { total: number } }

const tags = (key: string, models: unknown[]): UpstreamFixture => ({
    match: new RegExp(`ollama\\.com/api/tags#${key}$`),
    body: JSON.stringify({ models }),
})
/** A token that tells when it expires. */
const createToken = (name: string, seconds: number) =>
    ['h', Buffer.from(JSON.stringify({ name, exp: Math.floor(Date.now() / 1000) + seconds })).toString('base64url'), 's'].join('.')
const EXPIRING_TOKEN = createToken('expiring', 60)
const RENEWED_TOKEN = createToken('renewed', 3600)
const OTHER_TOKEN = createToken('other', 3600)
const codexModels = (token: string, slug: string): UpstreamFixture => ({
    match: new RegExp(`codex/models\\?.*#${token}$`),
    body: JSON.stringify({ models: [{ slug }] }),
})
const gate = createGate()
const UPSTREAM: UpstreamFixture[] = [
    { ...tags('slow-key', [{ name: 'slow' }]), hold: gate.hold },
    tags('other-key', [{ name: 'other' }]),
    tags('empty-key', []),
    tags('strange-key', [{ name: 'Same' }, { name: 'same' }, { name: LONG_ID }, { name: 'named', model: 'n'.repeat(256) }]),
    { match: /ollama\.com\/api\/tags#broken-key$/, body: 'no JSON' },
    codexModels(EXPIRING_TOKEN, 'expiring'),
    codexModels(RENEWED_TOKEN, 'renewed'),
    codexModels(OTHER_TOKEN, 'other'),
    {
        match: /oauth\/token .*"held-refresh"/,
        hold: gate.hold,
        body: JSON.stringify({ access_token: RENEWED_TOKEN, refresh_token: 'renewed-refresh' }),
    },
    { match: /oauth\/token .*"held-revoked"/, hold: gate.hold, status: 400, body: '{"error":"invalid_grant"}' },
    { match: /ollama\.com\/api\/tags#failing-key$/, status: 500, body: 'oops' },
    ...AI_UPSTREAM,
]

const createCalls = (getHub: () => Hub) => {
    const call = async (method: string, path: string, actor?: Actor, json?: unknown) => {
        const response = await getHub().request(path, { method, ...(actor ? { actor } : {}), json })
        return { status: response.status, headers: response.headers, text: response.text, ...(response.json as Answer) }
    }
    const connect = async (actor: Actor, apiKey: string, provider = 'ollama') => call('POST', PROVIDERS, actor, { provider, credentials: { apiKey } })
    const readModels = async (actor: Actor, provider = 'ollama') => {
        const { data } = await call('GET', `/api/ai/${provider}/models`, actor)
        return (data as unknown as { modelId: string }[]).map(({ modelId }) => modelId)
    }
    const list = async <T = Record<string, unknown>>(path: string, actor: Actor = 'admin') => {
        const { status, data, pagination } = await call('GET', path, actor)
        expect([path, status]).toEqual([path, 200])
        return { items: data as unknown as T[], total: pagination.total }
    }
    return { call, connect, readModels, list }
}

describe('연결 직후의 모델', () => {
    const getHub = useHub({ upstream: UPSTREAM })
    const { call, connect, readModels } = createCalls(getHub)

    test('새로 연결한 직후에 목록이 있다', async () => {
        const { status, data } = await connect('editor', 'good-key')
        expect([status, typeof data.modelsFetchedAt]).toEqual([200, 'string'])
        expect(await readModels('editor')).toEqual(['gemma', 'llama:8b'])
        const { text } = await call('GET', PROVIDERS, 'editor')
        expect(JSON.parse(text)).toEqual({ success: true, data: [data] })
    })

    test('여러 쪽으로 나뉜 목록도 모두 저장한다', async () => {
        expect((await connect('editor', 'good-key', 'anthropic')).status).toBe(200)
        expect(await readModels('editor', 'anthropic')).toEqual(['claude-1', 'claude-2'])
    })

    test('다른 자격증명으로 다시 연결하면 목록이 바뀐다', async () => {
        const first = await connect('operator', 'good-key')
        const second = await connect('operator', 'other-key')
        expect(second.data.id).toBe(first.data.id)
        expect(await readModels('operator')).toEqual(['other'])
    })

    test('모델이 없어도 연결된다', async () => {
        await connect('operator', 'good-key')
        const { status, data } = await connect('operator', 'empty-key')
        expect([status, data.status, typeof data.modelsFetchedAt]).toEqual([200, 'active', 'string'])
        expect(await readModels('operator')).toEqual([])
    })

    test('저장할 수 없는 모델이 있어도 연결된다', async () => {
        expect((await connect('operator', 'strange-key')).status).toBe(200)
        const { data } = await call('GET', '/api/ai/ollama/models', 'operator')
        expect((data as unknown as { modelId: string; displayName: string }[]).map(({ modelId, displayName }) => [modelId, displayName])).toEqual([
            ['named', 'named'],
            ['Same', 'Same'],
        ])
    })

    test.each(['bad-key', 'broken-key', 'failing-key'])('확인하지 못한 자격증명은 아무것도 바꾸지 않는다: %s', async (key) => {
        await connect('other', 'good-key')
        const before = await getHub().readTables()
        for (const actor of ['other', 'admin'] as const) {
            const { status, error } = await connect(actor, key)
            expect([status, error.code]).toEqual([401, 'AI_CREDENTIALS_INVALID'])
        }
        expect(await getHub().readTables()).toEqual(before)
    })

    test('다시 불러와도 목록을 바꾼다', async () => {
        await connect('operator', 'other-key')
        await getHub().sql`UPDATE ai_models SET model_id = 'gone' WHERE model_id = 'other'`
        const { status, data } = await call('POST', '/api/ai/ollama/models/refresh', 'operator')
        expect([status, (data as unknown as unknown[]).length]).toEqual([200, 1])
        expect(await readModels('operator')).toEqual(['other'])
    })
})

describe('모델을 불러오는 사이에 바뀐 연결', () => {
    const getHub = useHub({ upstream: UPSTREAM })
    const { call, connect, readModels } = createCalls(getHub)
    const refresh = async () => call('POST', '/api/ai/ollama/models/refresh', 'operator')
    const readConnections = async () => (await call('GET', PROVIDERS, 'operator')).data as unknown as Connection[]
    const names = (data: unknown) => (data as { modelId: string }[]).map(({ modelId }) => modelId)

    test('늦게 온 옛 목록이 다시 연결한 것을 덮지 않는다', async () => {
        await connect('operator', 'slow-key')
        const { status, data } = await gate.whileHeld(refresh, async () => {
            expect((await connect('operator', 'other-key')).status).toBe(200)
        })
        expect([status, names(data)]).toEqual([200, ['other']])
        expect(await readModels('operator')).toEqual(['other'])
    })

    test('먼저 끝난 갱신의 목록을 남긴다', async () => {
        await connect('operator', 'slow-key')
        const seen: { connections?: Connection[] } = {}
        const { status, data } = await gate.whileHeld(refresh, async () => {
            expect((await refresh()).status).toBe(200)
            seen.connections = await readConnections()
        })
        expect([status, names(data)]).toEqual([200, ['slow']])
        expect(await readConnections()).toEqual(seen.connections ?? [])
    })

    test('그사이 이름만 바꿨으면 받은 목록을 저장한다', async () => {
        const { data: connected } = await connect('operator', 'slow-key')
        await getHub().sql`DELETE FROM ai_models WHERE provider_id = ${Number(connected.id)}`
        const { status, data } = await gate.whileHeld(refresh, async () => {
            expect((await call('PATCH', `${PROVIDERS}/${connected.id}`, 'operator', { displayName: '새 이름' })).status).toBe(200)
        })
        expect([status, names(data)]).toEqual([200, ['slow']])
    })

    test('그사이 지운 연결은 404 이고 모델도 남지 않는다', async () => {
        const { data } = await connect('operator', 'slow-key')
        const refused = await gate.whileHeld(refresh, async () => {
            expect((await call('DELETE', `${PROVIDERS}/${data.id}`, 'operator')).status).toBe(200)
        })
        expect([refused.status, refused.error.code]).toEqual([404, 'AI_PROVIDER_NOT_FOUND'])
        expect(await getHub().sql`SELECT id FROM ai_models WHERE provider_id = ${Number(data.id)}`).toHaveLength(0)
    })
})

describe('codex 토큰의 갱신', () => {
    const getHub = useHub({ upstream: UPSTREAM })
    const { call, readModels } = createCalls(getHub)
    const REFRESH = '/api/ai/codex/models/refresh'
    const LEAVING_MS = 300
    const connect = async (accessToken: string, refreshToken: string) => {
        const credentials = { accountId: refreshToken, idToken: accessToken, accessToken, refreshToken }
        expect((await call('POST', PROVIDERS, 'operator', { provider: 'codex', credentials })).status).toBe(200)
    }
    const refresh = async (): Promise<unknown[]> => {
        const { status, data, error } = await call('POST', REFRESH, 'operator')
        return [status, error?.code ?? (data as unknown as { modelId: string }[]).map(({ modelId }) => modelId)]
    }
    const read = async () => {
        const [connection] = (await call('GET', PROVIDERS, 'operator')).data as unknown as (Connection & { lastRefreshedAt: string | null })[]
        return connection
    }

    test('갱신한 토큰을 저장해 다시 쓴다', async () => {
        await connect(EXPIRING_TOKEN, 'held-refresh')
        expect(await readModels('operator', 'codex')).toEqual(['expiring'])
        expect(await refresh()).toEqual([200, ['renewed']])
        expect(await read()).toMatchObject({ status: 'active', lastRefreshedAt: expect.any(String) })
        getHub().takeUpstreamRequests()
        expect(await refresh()).toEqual([200, ['renewed']])
        expect(getHub().takeUpstreamRequests()).toEqual([expect.stringContaining('/codex/models')])
    })

    test('갱신을 거절당하면 다시 연결해야 한다', async () => {
        await connect(EXPIRING_TOKEN, 'held-revoked')
        expect(await refresh()).toEqual([401, 'AI_REAUTH_REQUIRED'])
        expect(await read()).toMatchObject({ status: 'reauth_required', statusDetail: expect.any(String) })
    })

    test('늦게 온 옛 계정의 토큰이 다시 연결한 것을 덮지 않는다', async () => {
        await connect(EXPIRING_TOKEN, 'held-refresh')
        expect(await gate.whileHeld(refresh, async () => connect(OTHER_TOKEN, 'other-refresh'))).toEqual([200, ['other']])
        expect(await refresh()).toEqual([200, ['other']])
    })

    test('옛 계정의 갱신이 거절되어도 다시 연결한 것은 그대로다', async () => {
        await connect(EXPIRING_TOKEN, 'held-revoked')
        expect(await gate.whileHeld(refresh, async () => connect(OTHER_TOKEN, 'other-refresh'))).toEqual([401, 'AI_REAUTH_REQUIRED'])
        expect(await read()).toMatchObject({ status: 'active', statusDetail: null })
        expect(await refresh()).toEqual([200, ['other']])
    })

    test('기다리던 사람이 떠나도 갱신한 토큰을 저장한다', async () => {
        await connect(EXPIRING_TOKEN, 'held-refresh')
        await getHub().sql`UPDATE ai_providers SET last_refreshed_at = NULL`
        const visit = new AbortController()
        const send = async () =>
            fetch(`${getHub().baseUrl}${REFRESH}`, { method: 'POST', headers: { cookie: createSessionCookie('operator') }, signal: visit.signal })
        const leave = async () => {
            visit.abort()
            await Bun.sleep(LEAVING_MS)
        }
        await expect(gate.whileHeld(send, leave)).rejects.toThrow()
        await getHub().waitFor(async () => ((await read())?.lastRefreshedAt ? true : undefined))
        getHub().takeUpstreamRequests()
        expect(await refresh()).toEqual([200, ['renewed']])
        expect(getHub().takeUpstreamRequests()).toEqual([expect.stringContaining('/codex/models')])
    })
})

describe('동시에 연결하기', () => {
    const getHub = useHub({ upstream: UPSTREAM })
    const { call, connect, readModels } = createCalls(getHub)

    test('여러 사람이 처음 연결해도 모두 된다', async () => {
        const actors = ['admin', 'user', 'other', 'editor', 'operator'] as const
        for (let round = 0; round < 5; round += 1) {
            await getHub().sql`DELETE FROM ai_providers`
            const answers = await Promise.all(actors.map(async (actor) => (await connect(actor, 'good-key')).status))
            expect(answers).toEqual(actors.map(() => 200))
            for (const actor of actors) expect(await readModels(actor)).toEqual(['gemma', 'llama:8b'])
        }
    }, 30_000)

    test.each([
        ['연결', async () => connect('editor', 'other-key')],
        ['모델 갱신', async () => call('POST', '/api/ai/ollama/models/refresh', 'editor')],
    ] as const)('DB 가 교착을 풀려고 거래를 되돌려도 된다: %s', async (_, send) => {
        const { data } = await connect('editor', 'other-key')
        const id = Number(data.id)
        const { status } = await collide(getHub(), {
            table: 'ai_models',
            first: (transaction) => transaction`UPDATE ai_models SET display_name = 'locked' WHERE provider_id = ${id}`,
            second: (transaction) => transaction`UPDATE ai_providers SET display_name = '먼저' WHERE id = ${id}`,
            send,
        })
        expect(status).toBe(200)
        expect(await readModels('editor')).toEqual(['other'])
    })

    test('한 사람이 여러 번 연결해도 연결은 하나이고 목록이 섞이지 않는다', async () => {
        await getHub().sql`DELETE FROM ai_providers`
        const answers = await Promise.all(['good-key', 'other-key', 'good-key', 'other-key'].map((key) => connect('editor', key)))
        expect(answers.map(({ status }) => status)).toEqual([200, 200, 200, 200])
        const connections: unknown[] = await getHub().sql`SELECT id FROM ai_providers`
        expect(connections.length).toBe(1)
        expect([['gemma', 'llama:8b'], ['other']]).toContainEqual(await readModels('editor'))
    })
})

describe('연결과 모델 갱신의 한도', () => {
    const getHub = useHub({ upstream: UPSTREAM })
    const { call } = createCalls(getHub)
    const repeat = async (method: string, path: string, times: number) => {
        const statuses: number[] = []
        for (let index = 0; index < times; index += 1) statuses.push((await call(method, path, 'user', {})).status)
        return statuses
    }

    test('외부 서버를 부르는 두 요청을 사람마다 따로 센다', async () => {
        expect(new Set(await repeat('POST', PROVIDERS, LIMIT))).toEqual(new Set([400]))
        const refused = await call('POST', PROVIDERS, 'user', {})
        expect([refused.status, refused.error.code]).toEqual([429, 'RATE_LIMIT_EXCEEDED'])
        expect(Number(refused.headers.get('retry-after'))).toBeGreaterThan(0)
        expect(refused.headers.get('x-ratelimit-limit')).toBe(String(LIMIT))

        expect((await call('POST', PROVIDERS, 'editor', {})).status).toBe(400)
        const listed = await call('GET', PROVIDERS, 'user')
        expect([listed.status, listed.headers.get('x-ratelimit-limit')]).toEqual([200, null])

        const refresh = '/api/ai/nothing/models/refresh'
        expect(new Set(await repeat('POST', refresh, LIMIT))).toEqual(new Set([404]))
        expect((await call('POST', refresh, 'user')).status).toBe(429)
        expect(getHub().takeUpstreamRequests()).toEqual([])
    })

    test('로그인과 메서드를 먼저 본다', async () => {
        expect((await call('POST', PROVIDERS, undefined, {})).status).toBe(401)
        expect((await call('PUT', PROVIDERS, 'user', {})).status).toBe(405)
        expect((await call('GET', '/api/ai/ollama/models/refresh', 'user')).status).toBe(405)
    })
})

describe('관리자가 보는 AI', () => {
    const getHub = useHub({ upstream: UPSTREAM })
    const { call, list } = createCalls(getHub)
    const ids = async (path: string) => (await list<{ id: number | string }>(path)).items.map(({ id }) => id)

    test('연결의 모양이 본인용에 주인을 더한 것이다', async () => {
        await getHub().sql`UPDATE ai_providers SET last_refreshed_at = '2026-07-06', models_fetched_at = '2026-07-07' WHERE id = 1`
        for (const [actor, userId, userEmail] of [
            ['user', 'compare-user-normal', 'user@example.test'],
            ['admin', 'compare-user-admin', 'admin@example.test'],
        ] as const) {
            const { data } = await call('GET', PROVIDERS, actor)
            const mine = (data as unknown as Connection[]).map((connection) => ({ ...connection, userId, userEmail }))
            expect(await list(`${ADMIN_PROVIDERS}?userId=${userId}`)).toEqual({ items: mine, total: 3 })
        }
        const { items } = await list(ADMIN_PROVIDERS)
        expect(items.find(({ id }) => id === 1)).toMatchObject({
            displayName: '내 클로드',
            lastUsedAt: '2026-07-05T00:00:00.000Z',
            lastRefreshedAt: '2026-07-06T00:00:00.000Z',
            modelsFetchedAt: '2026-07-07T00:00:00.000Z',
        })
        expect(items.find(({ id }) => id === 5)).toMatchObject({
            status: 'reauth_required',
            statusDetail: '다시 등록 필요',
            displayName: 'anthropic',
        })
    })

    test('연결을 최근 것부터 보여 주고 조건으로 거른다', async () => {
        expect(await ids(ADMIN_PROVIDERS)).toEqual([6, 3, 5, 2, 7, 4, 1])
        for (const [query, expected] of [
            ['q=user@example', [3, 2, 1]],
            [`q=${encodeURIComponent('클로드')}`, [1]],
            ['q=%25', []],
            ['provider=codex', [3, 7, 4]],
            ['status=disabled', [6]],
            ['status=reauth_required', [5]],
            ['userId=compare-user-other', [7]],
            ['userId=nobody', []],
            ['provider=codex&status=active&q=admin', [4]],
            ['limit=2&page=2', [5, 2]],
        ] as const) {
            expect([query, await ids(`${ADMIN_PROVIDERS}?${query}`)]).toEqual([query, [...expected]])
        }
    })

    test('대화는 제목까지만 보여 준다', async () => {
        const path = '/api/ai/admin/sessions'
        expect((await list(`${path}?provider=anthropic&featureKey=mail`)).items).toEqual([
            {
                id: 'compare-ai-anthropic',
                userId: 'compare-user-normal',
                userEmail: 'user@example.test',
                provider: 'anthropic',
                modelId: 'claude-a',
                title: '클로드 대화',
                featureKey: 'mail',
                messageCount: 2,
                lastMessageAt: '2026-07-10T00:00:00.000Z',
                createdAt: '2026-07-01T00:00:00.000Z',
            },
        ])
        expect(await ids(path)).toEqual(
            ['revoked', 'disabled', 'reauth', 'admin', 'codex', 'ollama', 'anthropic'].map((name) => `compare-ai-${name}`),
        )
        expect(await ids(`${path}?q=other@`)).toEqual(['compare-ai-revoked'])
        expect(await ids(`${path}?q=${encodeURIComponent('클로드')}`)).toEqual(['compare-ai-anthropic'])
        expect(await ids(`${path}?userId=compare-user-admin&provider=ollama`)).toEqual(['compare-ai-disabled'])
    })

    test('프롬프트는 내용을 싣지 않는다', async () => {
        const path = '/api/ai/admin/prompts'
        const { items } = await list<Record<string, unknown>>(`${path}?q=${encodeURIComponent('기본')}`)
        expect(items).toEqual([
            {
                id: 1,
                userId: 'compare-user-normal',
                userEmail: 'user@example.test',
                name: '기본',
                description: '설명',
                stage: 'system',
                featureKey: 'mail',
                sortOrder: 2,
                isActive: true,
                createdAt: '2026-07-01T00:00:00.000Z',
                updatedAt: '2026-07-01T00:00:00.000Z',
            },
        ])
        expect(await ids(`${path}?stage=system`)).toEqual([6, 5, 1])
        expect(await ids(`${path}?stage=system&isActive=false`)).toEqual([5])
        expect(await ids(`${path}?featureKey=mail&isActive=true`)).toEqual([4, 3, 1])
        expect(await ids(`${path}?userId=compare-user-admin`)).toEqual([6])
    })

    test('자격증명과 사람이 쓴 글이 없다', async () => {
        for (const [path, secrets] of [
            ['providers', ['v2:', 'credentials']],
            ['sessions', ['지난 질문', '지난 답']],
            ['prompts', ['지시', 'content']],
        ] as const) {
            const { text } = await getHub().request(`/api/ai/admin/${path}?limit=100`, { actor: 'admin' })
            expect(secrets.filter((secret) => text.includes(secret))).toEqual([])
        }
    })

    test('모르는 조건은 거절한다', async () => {
        for (const [path, field] of [
            ['providers?provider=openai', 'provider'],
            ['providers?status=broken', 'status'],
            ['sessions?provider=', 'provider'],
            ['prompts?stage=other', 'stage'],
            ['prompts?isActive=1', 'isActive'],
            ['prompts?limit=101', 'limit'],
        ]) {
            const { status, json } = await getHub().request(`/api/ai/admin/${path}`, { actor: 'admin' })
            expect([path, status, (json as Answer).error.fields]).toEqual([path, 400, [expect.objectContaining({ path: field })]])
        }
    })
})

describe('관리자가 바꾸는 AI 연결', () => {
    const getHub = useHub({ upstream: UPSTREAM })
    const { call, connect, list } = createCalls(getHub)
    const setStatus = async (id: number, status: unknown) => {
        const answer = await call('PATCH', `${ADMIN_PROVIDERS}/${id}`, 'admin', { status })
        return [answer.status, answer.error?.code ?? answer.data.status, answer.data?.statusDetail] as const
    }

    test('끈 연결로는 대화할 수 없고, 다시 켜면 된다', async () => {
        const ask = async () => call('POST', '/api/ai/sessions/compare-ai-anthropic/messages', 'user', { content: '질문' })
        const { data } = await call('PATCH', `${ADMIN_PROVIDERS}/1`, 'admin', { status: 'disabled' })
        expect((await list(`${ADMIN_PROVIDERS}?status=disabled&provider=anthropic`)).items).toEqual([data])
        expect(data).toMatchObject({ id: 1, userEmail: 'user@example.test', status: 'disabled', displayName: '내 클로드' })
        expect(await setStatus(1, 'disabled')).toEqual([200, 'disabled', null])
        getHub().takeUpstreamRequests()
        const refused = await ask()
        expect([refused.status, refused.error.code, getHub().takeUpstreamRequests()]).toEqual([404, 'AI_PROVIDER_NOT_FOUND', []])
        expect(await setStatus(1, 'active')).toEqual([200, 'active', null])
        expect(await setStatus(1, 'active')).toEqual([200, 'active', null])
        expect((await ask()).status).toBe(200)
    })

    test('다시 인증해야 하는 연결은 켤 수 없다', async () => {
        const before = await getHub().readTables()
        expect(await setStatus(5, 'active')).toEqual([409, 'AI_PROVIDER_NEEDS_REAUTH', undefined])
        expect(await getHub().readTables()).toEqual(before)
    })

    test('껐다 켜는 것으로도 다시 인증한 것이 되지 않는다', async () => {
        expect(await setStatus(5, 'disabled')).toEqual([200, 'disabled', '다시 등록 필요'])
        expect(await setStatus(5, 'disabled')).toEqual([200, 'disabled', '다시 등록 필요'])
        expect(await setStatus(5, 'active')).toEqual([409, 'AI_PROVIDER_NEEDS_REAUTH', undefined])
        expect((await connect('admin', 'good-key', 'anthropic')).data).toMatchObject({ id: 5, status: 'active', statusDetail: null })
        expect(await setStatus(5, 'disabled')).toEqual([200, 'disabled', null])
        expect(await setStatus(5, 'active')).toEqual([200, 'active', null])
    })

    test('이유가 없어도 다시 인증해야 하는 연결인 것을 잊지 않는다', async () => {
        await getHub().sql`UPDATE ai_providers SET status = 'reauth_required', status_detail = NULL WHERE id = 4`
        expect(await setStatus(4, 'disabled')).toEqual([200, 'disabled', 're-register required'])
        expect(await setStatus(4, 'active')).toEqual([409, 'AI_PROVIDER_NEEDS_REAUTH', undefined])
    })

    test('본인이 끄면 전처럼 이유가 지워지고, 그 뒤에는 관리자도 켤 수 있다', async () => {
        await getHub().sql`UPDATE ai_providers SET status = 'reauth_required', status_detail = '거절됨' WHERE id = 2`
        const { status, data } = await call('PATCH', `${PROVIDERS}/2`, 'user', { status: 'disabled' })
        expect([status, data.status, data.statusDetail]).toEqual([200, 'disabled', null])
        expect(await setStatus(2, 'active')).toEqual([200, 'active', null])
    })

    test('없는 연결과 잘못된 상태를 거절한다', async () => {
        const before = await getHub().readTables()
        expect(await setStatus(999, 'active')).toEqual([404, 'AI_PROVIDER_NOT_FOUND', undefined])
        for (const status of ['reauth_required', 'ACTIVE', null, undefined]) expect((await setStatus(1, status))[0]).toBe(400)
        expect((await call('PATCH', `${ADMIN_PROVIDERS}/abc`, 'admin', { status: 'active' })).status).toBe(400)
        expect((await call('PATCH', `${PROVIDERS}/1`, 'user', { status: 'reauth_required' })).error).toMatchObject({
            code: 'VALIDATION_ERROR',
            fields: [{ path: 'status', reason: 'invalid_value' }],
        })
        expect(await getHub().readTables()).toEqual(before)
    })

    test('연결을 지워도 대화는 남는다', async () => {
        const remove = async () => call('DELETE', `${ADMIN_PROVIDERS}/1`, 'admin')
        expect(await remove()).toMatchObject({ status: 200, data: { deleted: true } })
        expect(await remove()).toMatchObject({ status: 404, error: { code: 'AI_PROVIDER_NOT_FOUND' } })
        const { items } = await list<{ id: string; messageCount: number }>('/api/ai/admin/sessions?provider=anthropic&userId=compare-user-normal')
        expect(items).toMatchObject([{ id: 'compare-ai-anthropic', title: '클로드 대화', messageCount: 4 }])
    })
})
