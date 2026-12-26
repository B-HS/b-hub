import { resolve } from 'node:path'
import { SQL } from 'bun'
import { CACHE_DIR, MYSQL_PORT, MYSQL_ROOT_PASSWORD, REPOSITORY_DIR, SIDES, SIDE_CONFIG, type Side } from './config'
import { resetDatabases, runMysql } from './database'
import { HUB_ENDPOINTS, readEndpoints, toSamplePath, type Endpoint } from './endpoints'
import { APP_ENVIRONMENT } from './endpoints/app-visitors'
import type { HubEndpoint } from './endpoints/types'
import { createCsrfToken } from './page-requests'
import { ADD_ROLES, ROLE_SESSIONS, VISITORS, expectOutcome, type Outcome, type Visitor } from './roles'
import { buildOrigin, startServer } from './servers'
import { ACTOR_SESSION_TOKEN, createSessionCookie } from './session'
import { createUpstreamServer } from './upstream'

const WRITE_DOCS_FLAG = '--write-docs'
const DOCS_PATH = 'docs/memory/endpoint-permissions.md'
/** Each hub lets another site manage it. The original does not know the console, and the new hub only lets the console do that. */
const ORIGINS = { origin: 'https://blog.gumyo.net', rust: 'https://gumyo.net' } as const satisfies Record<Side, string>
/** The original does not know the other roles. */
const SHARED_ACTORS = ['nobody', 'expired', 'user', 'admin'] as const satisfies Visitor[]
type Answer = { status: number; outcome: Outcome }

const EDITOR_ENDPOINTS = [/^\/api\/blog\/(?!admin\/users)/, /^\/admin\/blog\//, /^\/admin\/messages/, /^\/admin$/]
const OPERATOR_ENDPOINTS = [/^\/api\/logs/, /^\/api\/weather\/keys/, /^\/admin\/(?:logs|metrics|weather|api\/logs)/, /^\/admin$/]

const LOGIN_PATTERN = /\/login\?next=/
const BAD_REQUEST = 400
const PAGE_PATTERN = /^\/(?:admin|manage)(?:\/|$)/
const HOSTS_PER_SUBNET = 250
const LEFT_OUT = new Set(['GET /docs', 'GET /swagger'])
/** The original meant to serve these, but better-auth answered first. */
const REVIVED = new Set(['GET /api/auth/token', 'POST /api/auth/token'])

const addressOf = (index: number) => `203.0.${Math.floor(index / HOSTS_PER_SUBNET)}.${(index % HOSTS_PER_SUBNET) + 1}`

await resetDatabases()
await Promise.all(SIDES.map((side) => runMysql(ADD_ROLES, SIDE_CONFIG[side].database)))
/** The applications are off in the beginning. */
await runMysql("UPDATE domain_switch SET mode = 'on'", SIDE_CONFIG.rust.database)
await buildOrigin()
const upstreams = SIDES.map((side) => createUpstreamServer(side, []))
const [origin, rust] = await Promise.all([startServer('origin'), startServer('rust', 'rust', { environment: APP_ENVIRONMENT })])
const servers = { origin, rust }
const databases = {
    origin: new SQL(`mysql://root:${MYSQL_ROOT_PASSWORD}@127.0.0.1:${MYSQL_PORT}/${SIDE_CONFIG.origin.database}`, { max: 1 }),
    rust: new SQL(`mysql://root:${MYSQL_ROOT_PASSWORD}@127.0.0.1:${MYSQL_PORT}/${SIDE_CONFIG.rust.database}`, { max: 1 }),
}

/** Endpoints may end sessions, so every request starts with fresh ones. */
const restoreSession = async (side: Side, actor: Visitor) => {
    const session = ROLE_SESSIONS.find(([name]) => name === actor)
    if (!session) return
    const [name, userId, expiresAt] = session
    await databases[side]`
        REPLACE INTO session (id, token, user_id, expires_at, created_at, updated_at)
        VALUES (${`permission-${name}`}, ${ACTOR_SESSION_TOKEN[name]}, ${userId}, ${expiresAt}, NOW(), NOW())`
}

/** What a request has that shows who sends it. Applications have visitors of their own, whom the original does not know. */
const identify = (side: Side, visitors: HubEndpoint['visitors'], actor: Visitor) => ({
    origin: visitors?.origin ?? ORIGINS[side],
    ...(actor === 'nobody' ? {} : (visitors?.createHeaders(actor) ?? { cookie: createSessionCookie(actor) })),
})

const createBody = ({ method, path }: Endpoint, actor: Visitor) => {
    if (method === 'GET' || method === 'HEAD') return {}
    if (!PAGE_PATTERN.test(path)) return { body: '{}', type: 'application/json' }
    const isKnown = actor !== 'nobody' && actor !== 'expired'
    return { body: new URLSearchParams(isKnown ? { _csrf: createCsrfToken(actor) } : {}).toString(), type: 'application/x-www-form-urlencoded' }
}

const ask = async (side: Side, endpoint: Endpoint & Pick<HubEndpoint, 'visitors'>, actor: Visitor, index: number): Promise<Answer> => {
    await restoreSession(side, actor)
    await endpoint.visitors?.restoreSessions?.(databases[side])
    const { body, type } = createBody(endpoint, actor)
    const headers = {
        ...identify(side, endpoint.visitors, actor),
        'x-forwarded-for': addressOf(index),
        ...(type ? { 'content-type': type } : {}),
    }
    const response = await fetch(`${servers[side].baseUrl}${toSamplePath(endpoint.path)}`, {
        method: endpoint.method,
        headers,
        body,
        redirect: 'manual',
    })
    await response.body?.cancel()
    const { status } = response
    if (status === 401 || LOGIN_PATTERN.test(response.headers.get('location') ?? '')) return { status, outcome: 'login' }
    return { status, outcome: status === 403 ? 'denied' : 'open' }
}

const matches = (patterns: RegExp[], path: string) => patterns.some((pattern) => pattern.test(path))
const expectRole = (actor: 'editor' | 'operator', { path }: Endpoint, answers: Record<Visitor, Answer>): Outcome => {
    const isRestricted = answers.user.outcome === 'denied' && answers.admin.outcome === 'open'
    if (!isRestricted) return answers.user.outcome
    return matches(actor === 'editor' ? EDITOR_ENDPOINTS : OPERATOR_ENDPOINTS, path) ? 'open' : 'denied'
}

const describe = (answers: Record<Visitor, Answer>) => {
    if (answers.nobody.outcome === 'open') return '공개'
    if (answers.admin.outcome === 'login') return '키·토큰'
    if (answers.user.outcome === 'open') return '로그인'
    // Endpoints that name somebody in their address only answer that one.
    return ['admin', 'editor', 'operator'].filter((actor) => answers[actor as Visitor].outcome === 'open').join(', ') || '본인'
}

const problems: string[] = []
const rows: { name: string; access: string }[] = []
const counts = { checked: 0, guardedEarlier: 0 }
try {
    // What the new hub has given another purpose is in the list of its own endpoints.
    const redefined = new Set(HUB_ENDPOINTS.map(({ method, path }) => `${method} ${path}`))
    const shared = (await readEndpoints(origin.baseUrl)).filter(
        ({ method, path }) => !LEFT_OUT.has(`${method} ${path}`) && !redefined.has(`${method} ${path}`),
    )
    const askRust = async (endpoint: Endpoint, index: number) => {
        const entries: [Visitor, Answer][] = []
        for (const [offset, actor] of VISITORS.entries()) entries.push([actor, await ask('rust', endpoint, actor, index * VISITORS.length + offset)])
        counts.checked += VISITORS.length
        return Object.fromEntries(entries) as Record<Visitor, Answer>
    }
    for (const [index, endpoint] of shared.entries()) {
        const name = `${endpoint.method} ${endpoint.path}`
        const answers = await askRust(endpoint, index)

        for (const [offset, actor] of SHARED_ACTORS.entries()) {
            const expected = await ask('origin', endpoint, actor, index * VISITORS.length + offset)
            const actual = answers[actor]
            if (expected.outcome === actual.outcome || REVIVED.has(name)) continue
            if (expected.status === BAD_REQUEST && actual.outcome !== 'open') counts.guardedEarlier += 1
            else problems.push(`${name} [${actor}] 원본 ${expected.outcome}(${expected.status}) / Rust ${actual.outcome}(${actual.status})`)
        }
        for (const actor of ['editor', 'operator'] as const) {
            const expected = expectRole(actor, endpoint, answers)
            if (expected !== answers[actor].outcome)
                problems.push(`${name} [${actor}] 권한표 ${expected} / Rust ${answers[actor].outcome}(${answers[actor].status})`)
        }
        rows.push({ name, access: describe(answers) })
    }
    // The original does not have these, so only the list says who may use them.
    for (const [offset, endpoint] of HUB_ENDPOINTS.entries()) {
        const name = `${endpoint.method} ${endpoint.path}`
        const answers = await askRust(endpoint, shared.length + offset)
        for (const visitor of VISITORS) {
            const expected = expectOutcome(endpoint, visitor)
            const { outcome, status } = answers[visitor]
            if (expected !== outcome) problems.push(`${name} [${visitor}] 목록 ${expected} / Rust ${outcome}(${status})`)
        }
        rows.push({ name, access: describe(answers) })
    }
} finally {
    await Promise.all([origin.stop(), rust.stop(), ...upstreams.map((upstream) => upstream.stop()), databases.origin.close(), databases.rust.close()])
}

await Bun.write(resolve(CACHE_DIR, 'permissions.json'), JSON.stringify({ counts, problems, rows }, null, 4))
if (process.argv.includes(WRITE_DOCS_FLAG)) {
    const table = rows.toSorted((left, right) => left.name.localeCompare(right.name)).map(({ name, access }) => `| \`${name}\` | ${access} |`)
    const intro =
        '# 엔드포인트별 접근 권한\n\n`tools/compare` 에서 `bun run src/permissions.ts --write-docs` 로 만든 표다. 직접 고치지 않는다. 역할 정의는 `src/access.rs` 에 있다.\n'
    const docs = Bun.file(resolve(REPOSITORY_DIR, DOCS_PATH))
    // What this tool does not ask is written below by hand.
    const [, ...sections] = (await docs.text()).split(/(?=^## )/m)
    await Bun.write(
        docs,
        `${intro}\n| 엔드포인트 | 누가 쓸 수 있나 |\n| --- | --- |\n${table.join('\n')}\n${sections.length > 0 ? `\n${sections.join('')}` : ''}`,
    )
}
process.stdout.write(
    `엔드포인트 ${rows.length}개, 요청 ${counts.checked}건, 문제 ${problems.length}건, 원본보다 먼저 막은 것 ${counts.guardedEarlier}건\n${problems.join('\n')}\n`,
)
process.exit(problems.length > 0 ? 1 : 0)
