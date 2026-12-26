import { SQL, spawn } from 'bun'
import { afterAll, beforeAll } from 'bun:test'
import { mkdir } from 'node:fs/promises'
import { resolve } from 'node:path'
import { CACHE_DIR, MYSQL_ROOT_PASSWORD, RUST_BINARY, createEnvironment } from '../config'
import { createDatabase, createDatabaseReaderAt, runMysqlIn } from '../database'
import { APP_ENVIRONMENT } from '../endpoints/app-visitors'
import { ADD_ROLES } from '../roles'
import { ACTOR_SESSION_TOKEN } from '../session'
import type { UpstreamFixture } from '../types'
import { createUpstreamServerAt } from '../upstream'
import { createRequest } from './request'

/** Tests that run at the same time each need a number of their own. */
const SLOT = Number(process.env.HUB_API_SLOT ?? 0)
const MYSQL_CONTAINER = process.env.HUB_API_MYSQL_CONTAINER ?? 'hub-admin-mysql'
const MYSQL_PORT = Number(process.env.HUB_API_MYSQL_PORT ?? 23326)
const DATABASE = `hub_api_${SLOT}`
const PORT = 19120 + SLOT
const UPSTREAM_PORT = 19220 + SLOT
/** Nothing listens here. Tokens for metrics can still be managed, because those are in MySQL. */
const MONGO_URI = 'mongodb://127.0.0.1:1/?serverSelectionTimeoutMS=200&connectTimeoutMS=200'
const START_TIMEOUT_MS = 20_000
/** Creating the database takes longer while other tests run on the same machine. */
export const HOOK_TIMEOUT_MS = 60_000
const POLL_MS = 20
const WAIT_TIMEOUT_MS = 3000

/** Failed requests are recorded after they were answered, which would show up in later comparisons. */
const LOG_TABLES = new Set(['log_events', 'api_request_log', 'weather_api_log'])

const ADD_SESSIONS = `
    INSERT INTO session (id, token, user_id, expires_at, created_at, updated_at) VALUES
        ('compare-session-editor', '${ACTOR_SESSION_TOKEN.editor}', 'compare-user-editor', '2036-01-01', '2026-01-05', '2026-01-05'),
        ('compare-session-operator', '${ACTOR_SESSION_TOKEN.operator}', 'compare-user-operator', '2036-01-01', '2026-01-05', '2026-01-05');
`

/** The applications are off in the beginning. */
const SWITCH_ON = "UPDATE domain_switch SET mode = 'on';"

export type HubOptions = {
    /** Settings in addition to those that every test has. */
    environment?: Record<string, string>
    /** The answers of external services. The storage works without any, and one for `/r2/` makes it fail. */
    upstream?: UpstreamFixture[]
}

const run = async (sql: string, database?: string) => runMysqlIn(['docker', 'exec', '-i', MYSQL_CONTAINER], sql, database)

const isServing = async (url: string) => {
    try {
        return (await fetch(`${url}/api/health`)).ok
    } catch {
        return false
    }
}

/** Starts the hub with fresh sample data and external services that only exist on this machine. */
export const startHub = async ({ environment = {}, upstream = [] }: HubOptions = {}) => {
    const baseUrl = `http://127.0.0.1:${PORT}`
    if (await isServing(baseUrl)) throw new Error(`포트를 쓰는 서버가 있습니다. HUB_API_SLOT 을 바꾸세요: ${baseUrl}`)
    await createDatabase(run, MYSQL_PORT, DATABASE)
    await run(`${ADD_ROLES}${ADD_SESSIONS}${SWITCH_ON}`, DATABASE)
    await mkdir(CACHE_DIR, { recursive: true })

    const services = createUpstreamServerAt(UPSTREAM_PORT, upstream)
    const child = spawn([RUST_BINARY], {
        env: {
            ...createEnvironment({
                port: PORT,
                upstreamPort: UPSTREAM_PORT,
                databaseUrl: `mysql://${DATABASE}:${MYSQL_ROOT_PASSWORD}@127.0.0.1:${MYSQL_PORT}/${DATABASE}`,
                mongoUri: MONGO_URI,
            }),
            ...APP_ENVIRONMENT,
            ...environment,
        },
        stdout: Bun.file(resolve(CACHE_DIR, `api-${SLOT}.log`)),
        stderr: Bun.file(resolve(CACHE_DIR, `api-${SLOT}.error.log`)),
    })
    const deadline = Date.now() + START_TIMEOUT_MS
    while (!(await isServing(baseUrl))) {
        if (child.exitCode !== null || Date.now() > deadline) {
            child.kill()
            await services.stop()
            throw new Error(`서버가 시작하지 못했습니다. .cache/api-${SLOT}.error.log 를 확인하세요`)
        }
        await Bun.sleep(POLL_MS)
    }

    const sql = new SQL(`mysql://root:${MYSQL_ROOT_PASSWORD}@127.0.0.1:${MYSQL_PORT}/${DATABASE}`, { max: 2 })
    const reader = createDatabaseReaderAt(MYSQL_PORT, DATABASE)

    /** Everything that users keep here, to find out what a request has changed. */
    const readTables = async () => new Map([...(await reader.readTables())].filter(([name]) => !LOG_TABLES.has(name)))

    /** Waits for something that happens after the answer, such as a record of the request. */
    const waitFor = async <T>(find: () => Promise<T | undefined>) => {
        const end = Date.now() + WAIT_TIMEOUT_MS
        while (Date.now() < end) {
            const found = await find()
            if (found !== undefined) return found
            await Bun.sleep(POLL_MS)
        }
        throw new Error('기다리던 결과가 나오지 않았습니다')
    }

    const stop = async () => {
        child.kill()
        await child.exited
        await Promise.all([sql.close(), reader.close(), services.stop()])
    }

    return { baseUrl, request: createRequest(baseUrl), sql, readTables, waitFor, takeUpstreamRequests: services.takeRequests, stop }
}

export type Hub = Awaited<ReturnType<typeof startHub>>

/** Runs a hub of their own for the tests of a file or a group. Returns how they get at it. */
export const useHub = (options?: HubOptions) => {
    const state: { hub?: Hub } = {}
    beforeAll(async () => {
        state.hub = await startHub(options)
    }, HOOK_TIMEOUT_MS)
    afterAll(async () => {
        await state.hub?.stop()
    }, HOOK_TIMEOUT_MS)
    return () => {
        if (!state.hub) throw new Error('서버가 없습니다')
        return state.hub
    }
}
