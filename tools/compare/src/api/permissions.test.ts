import { describe, expect, test } from 'bun:test'
import { HUB_ENDPOINTS, toSamplePath } from '../endpoints'
import type { HubEndpoint } from '../endpoints/types'
import { ROLE_SESSIONS, VISITORS, expectOutcome, type Outcome, type Visitor } from '../roles'
import { ANY_METHOD, countRouteCalls, readDocumentedEndpoints, readRustRoutes, toRoutePattern } from '../rust-routes'
import { ACTOR_SESSION_TOKEN } from '../session'
import { CONSOLE_ORIGIN, FOREIGN_ORIGIN, type ApiResponse } from './request'
import { useHub } from './server'
import { findOwnOrigin, identify, usesCookies } from './visitors'

/** Endpoints that have been there before. They show that the test can tell the roles apart. */
const KNOWN_ENDPOINTS: HubEndpoint[] = [
    { method: 'GET', path: '/api/blog/categories', access: 'public' },
    { method: 'GET', path: '/api/calendar/groups', access: 'login' },
    { method: 'POST', path: '/api/calendar/groups', access: 'login' },
    { method: 'GET', path: '/api/logs/purge', access: 'key' },
    { method: 'GET', path: '/api/blog/admin/users', access: ['admin'] },
    { method: 'DELETE', path: '/api/blog/admin/users/:id', access: ['admin'] },
    { method: 'DELETE', path: '/api/blog/admin/posts/:id', access: ['admin', 'editor'], sites: ['blog'] },
    { method: 'POST', path: '/api/blog/posts', access: ['admin', 'editor'], sites: ['blog'] },
    { method: 'GET', path: '/api/blog/images', access: ['admin', 'editor'], sites: ['blog'] },
    { method: 'PATCH', path: '/api/resume/web', access: ['admin'], sites: ['resume'] },
    { method: 'GET', path: '/api/logs', access: ['admin', 'operator'] },
    { method: 'PATCH', path: '/api/logs/:id/resolve', access: ['admin', 'operator'] },
    { method: 'PATCH', path: '/api/weather/keys/:id/limit', access: ['admin', 'operator'] },
    { method: 'GET', path: '/api/auth/admin/list-users', access: ['admin'] },
    { method: 'POST', path: '/api/auth/admin/set-role', access: ['admin'] },
]
const ENDPOINTS = [...KNOWN_ENDPOINTS, ...HUB_ENDPOINTS].map((endpoint) => [`${endpoint.method} ${endpoint.path}`, endpoint] as const)
/** The sites that manage the hub have no part in an application with visitors of its own. */
const STAFF_ENDPOINTS = ENDPOINTS.filter(([, { access, visitors }]) => Array.isArray(access) && !visitors)
/** A list that has been there before. It shows that the test about pages finds lists. */
const KNOWN_LIST: HubEndpoint = { method: 'GET', path: '/api/blog/posts', access: 'public' }
const READING_ENDPOINTS = [KNOWN_LIST, ...HUB_ENDPOINTS]
    .filter(({ method, access }) => method === 'GET' && access !== 'key')
    .map((endpoint) => [`GET ${endpoint.path}`, endpoint] as const)
/** No list shows as many at once. */
const TOO_MANY = 1_000_000
const WRITING_ENDPOINTS = ENDPOINTS.filter(([, endpoint]) => endpoint.method !== 'GET' && endpoint.access !== 'key' && usesCookies(endpoint))

/** Routes that the original hides behind a wildcard or a file server, so that the document does not have them. All of them are public. */
const UNDOCUMENTED = new Set(['GET /api/auth/callback/:', 'GET /api/image', 'GET /icon/:', 'POST /manage/login/logout'])
const FIRST_SERVER_ERROR = 500
const METHOD_NOT_ALLOWED = 405

/** Endpoints that nobody can use must not pass for open ones. */
const describeOutcome = ({ status }: ApiResponse, { needsMongo = false }: HubEndpoint): Outcome | `broken ${number}` => {
    if (status === 401) return 'login'
    if (status === 403) return 'denied'
    return status === METHOD_NOT_ALLOWED || (status >= FIRST_SERVER_ERROR && !needsMongo) ? `broken ${status}` : 'open'
}

const getHub = useHub()

/** Endpoints may end sessions, so every request starts with fresh ones. */
const restoreSessions = async () => {
    const { sql } = getHub()
    for (const [name, userId, expiresAt] of ROLE_SESSIONS)
        await sql`
            REPLACE INTO session (id, token, user_id, expires_at, created_at, updated_at)
            VALUES (${`permission-${name}`}, ${ACTOR_SESSION_TOKEN[name]}, ${userId}, ${expiresAt}, NOW(), NOW())`
}

const ask = async (endpoint: HubEndpoint, visitor: Visitor, origin?: string) => {
    const { method, path, visitors } = endpoint
    await restoreSessions()
    await visitors?.restoreSessions?.(getHub().sql)
    return getHub().request(toSamplePath(path), {
        method,
        ...identify(endpoint, visitor),
        ...(origin ? { origin } : {}),
        ...(method === 'GET' ? {} : { json: {} }),
    })
}

describe('역할', () => {
    test.each(ENDPOINTS)('%s', async (_, endpoint) => {
        const outcomes: Record<string, ReturnType<typeof describeOutcome>> = {}
        for (const visitor of VISITORS) outcomes[visitor] = describeOutcome(await ask(endpoint, visitor, findOwnOrigin(endpoint)), endpoint)
        expect(outcomes).toEqual(Object.fromEntries(VISITORS.map((visitor) => [visitor, expectOutcome(endpoint, visitor)])))
    })

    test('코드에 있는 경로는 모두 권한 표나 새 경로의 목록에 있다', async () => {
        const routes = await readRustRoutes()
        expect(new Set(routes.map(({ place }) => place)).size).toBe(await countRouteCalls())
        const known = [...(await readDocumentedEndpoints()), ...HUB_ENDPOINTS].map(({ method, path }) => [method, toRoutePattern(path)] as const)
        const names = new Set(known.flatMap(([method, path]) => [`${method} ${path}`, `${ANY_METHOD} ${path}`]))
        const found = routes.map(({ method, path }) => `${method} ${toRoutePattern(path)}`)
        expect(found.filter((name) => !names.has(name) && !UNDOCUMENTED.has(name))).toEqual([])
    })

    test('목록에 적은 경로가 모두 코드에 있다', async () => {
        const names = new Set((await readRustRoutes()).map(({ method, path }) => `${method} ${toRoutePattern(path)}`))
        const listed = ENDPOINTS.map(([, { method, path }]) => `${method} ${toRoutePattern(path)}`)
        expect(listed.filter((name) => !names.has(name))).toEqual([])
    })

    test('같은 엔드포인트를 두 번 적지 않았다', () => {
        const names = HUB_ENDPOINTS.map(({ method, path }) => `${method} ${path}`)
        expect(new Set(names).size).toBe(names.length)
    })
})

describe('관리 기능의 출처', () => {
    test.each(STAFF_ENDPOINTS)('%s', async (_, endpoint) => {
        const sites = endpoint.sites ?? []
        for (const site of ['blog', 'resume', 'mail']) {
            const outcome = describeOutcome(await ask(endpoint, 'admin', `https://${site}.gumyo.net`), endpoint)
            expect([site, outcome]).toEqual([site, sites.includes(site) ? 'open' : 'denied'])
        }
        for (const origin of [FOREIGN_ORIGIN, 'http://gumyo.net', 'null']) {
            expect([origin, describeOutcome(await ask(endpoint, 'admin', origin), endpoint)]).toEqual([origin, 'denied'])
        }
    })

    test('역할로 여는 경로는 모두 관리하지 않는 사이트에서 막는다', async () => {
        const isForStaff = ({ path, access }: { path: string; access: string }) => path.startsWith('/api/') && access.startsWith('admin')
        const endpoints = (await readDocumentedEndpoints()).filter(isForStaff)
        const answers = await Promise.all(
            endpoints.map(async ({ method, path }) => {
                const request = { method, actor: 'admin', origin: 'https://mail.gumyo.net', ...(method === 'GET' ? {} : { json: {} }) } as const
                return [`${method} ${path}`, (await getHub().request(toSamplePath(path), request)).status] as const
            }),
        )
        expect(answers.length).toBeGreaterThan(0)
        expect(answers.filter(([, status]) => status !== 403)).toEqual([])
    })
})

test.each(WRITING_ENDPOINTS)('다른 사이트가 쿠키로 바꿀 수 없다: %s', async (_, endpoint) => {
    expect((await ask(endpoint, 'admin', FOREIGN_ORIGIN)).status).toBe(403)
})

test.each(ENDPOINTS)('로그인한 응답을 공용 캐시에 남기지 않는다: %s', async (_, endpoint) => {
    const response = await ask(endpoint, 'admin', findOwnOrigin(endpoint))
    expect(response.headers.get('cache-control')).not.toContain('public')
})

/** Reads as the administrator, where nothing depends on whose it is. Says so if the server does not answer at all. */
const read = async (address: string, endpoint: HubEndpoint) => {
    try {
        return await getHub().request(address, { ...identify(endpoint, 'admin'), origin: findOwnOrigin(endpoint) })
    } catch (error) {
        return { status: `응답이 없다: ${String(error)}`, json: undefined }
    }
}
const isList = (json: unknown) => typeof json === 'object' && json !== null && 'pagination' in json

test.each(READING_ENDPOINTS)('목록이면 없는 쪽과 너무 많은 개수를 거절한다: %s', async (_, endpoint) => {
    const { path, foreign } = endpoint
    const address = typeof foreign === 'object' ? foreign.path : toSamplePath(path)
    const isPaged = isList((await read(address, endpoint)).json)
    if (path === KNOWN_LIST.path) expect(isPaged).toBe(true)
    if (!isPaged) return
    for (const query of ['page=0', 'limit=0', `limit=${TOO_MANY}`]) {
        const { status } = await read(`${address}${address.includes('?') ? '&' : '?'}${query}`, endpoint)
        expect([query, status]).toEqual([query, 400])
    }
})
