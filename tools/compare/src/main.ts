import { resolve } from 'node:path'
import { CACHE_DIR, SIDES, type Side } from './config'
import { createDatabaseReader, resetDatabases } from './database'
import { compareResponses, compareTables, type Difference } from './diff'
import { buildOrigin, startServer } from './servers'
import { createSessionCookie } from './session'
import { MISSING_CONTENT_TYPE_HEADER } from './platform'
import { createUpstreamServer } from './upstream'
import { SUITES } from './cases'
import type { CapturedResponse, CompareSuite, Normalizer, RequestSpec, Saved } from './types'

const SELF_FLAG = '--self'
const TEXT_CONTENT_TYPE_PATTERN = /^(text\/|application\/(json|xml|javascript)|image\/svg)|\+(json|xml)/
const DATABASE_NORMALIZERS: Normalizer[] = [{ pattern: /\\?"duration_?[mM]s\\?":\s*\d+/g, label: 'duration' }]

const args = process.argv.slice(2)
const isSelfCheck = args.includes(SELF_FLAG)
const suiteFilters = args.filter((arg) => arg !== SELF_FLAG)

const sendRequest = async (baseUrl: string, spec: RequestSpec): Promise<CapturedResponse> => {
    const headers = new Headers({ 'accept-encoding': 'identity', ...spec.headers })
    if (spec.actor) headers.set('cookie', createSessionCookie(spec.actor))
    if (spec.json !== undefined) headers.set('content-type', 'application/json')
    const response = await fetch(`${baseUrl}${spec.path}`, {
        method: spec.method ?? 'GET',
        headers,
        body: spec.json === undefined ? spec.body : JSON.stringify(spec.json),
        redirect: 'manual',
    })
    const bytes = new Uint8Array(await response.arrayBuffer())
    const isContentTypeMissing = response.headers.has(MISSING_CONTENT_TYPE_HEADER)
    const contentType = isContentTypeMissing ? null : response.headers.get('content-type')
    const isBinary = bytes.length > 0 && !TEXT_CONTENT_TYPE_PATTERN.test(contentType ?? 'text/plain')
    return {
        status: response.status,
        headers: [...response.headers.entries()].filter(
            ([name]) => name !== MISSING_CONTENT_TYPE_HEADER && !(isContentTypeMissing && name === 'content-type'),
        ),
        body: isBinary ? `${bytes.length}:${Bun.SHA256.hash(bytes, 'hex')}` : new TextDecoder().decode(bytes),
        isBinary,
    }
}

const createSideContext = async (side: Side, suite: CompareSuite) => {
    const upstream = createUpstreamServer(side, suite.upstream ?? [])
    const server = await startServer(isSelfCheck ? 'origin' : side, side)
    const reader = createDatabaseReader(side)
    const state = { saved: {} as Saved }

    const run = async ({ request, save }: CompareSuite['cases'][number]) => {
        const response = await sendRequest(server.baseUrl, typeof request === 'function' ? request(state.saved) : request)
        if (save) state.saved = { ...state.saved, ...save(response) }
        return { response, tables: await reader.readTables(), upstreamRequests: upstream.takeRequests() }
    }

    const stop = async () => {
        await server.stop()
        await Promise.all([reader.close(), upstream.stop()])
    }

    return { run, stop }
}

const runSuite = async (suite: CompareSuite) => {
    await resetDatabases()
    const [origin, rust] = await Promise.all([createSideContext('origin', suite), createSideContext('rust', suite)])
    const failures: { suite: string; name: string; differences: Difference[] }[] = []
    const originResponses: Record<string, CapturedResponse & { upstreamRequests: string[] }> = {}

    try {
        for (const compareCase of suite.cases) {
            const [originResult, rustResult] = await Promise.all([origin.run(compareCase), rust.run(compareCase)])
            const normalizers = compareCase.normalize ?? []
            originResponses[compareCase.name] = { ...originResult.response, upstreamRequests: originResult.upstreamRequests }
            const differences = [
                ...compareResponses(originResult.response, rustResult.response, normalizers),
                ...compareTables(originResult.tables, rustResult.tables, [...DATABASE_NORMALIZERS, ...normalizers]),
                ...compareTables(
                    new Map([['외부 요청', originResult.upstreamRequests]]),
                    new Map([['외부 요청', rustResult.upstreamRequests]]),
                    normalizers,
                ),
            ]
            if (differences.length > 0) failures.push({ suite: suite.name, name: compareCase.name, differences })
        }
    } finally {
        await Promise.all([origin.stop(), rust.stop()])
    }

    await Bun.write(resolve(CACHE_DIR, `origin-${suite.name}.json`), JSON.stringify(originResponses, null, 4))
    return failures
}

const suites = SUITES.filter(({ name }) => suiteFilters.length === 0 || suiteFilters.includes(name))
if (suites.length === 0) throw new Error(`해당하는 비교 묶음이 없습니다: ${suiteFilters.join(', ')}`)

await buildOrigin()

const results = []
for (const suite of suites) {
    const failures = await runSuite(suite)
    results.push({ suite: suite.name, total: suite.cases.length, failures })
    process.stdout.write(`${suite.name}: ${suite.cases.length}건 중 차이 ${failures.length}건\n`)
    for (const { name, differences } of failures) {
        process.stdout.write(`  [${name}]\n`)
        for (const { field, origin, rust } of differences) {
            process.stdout.write(`    ${field}\n      원본: ${JSON.stringify(origin)}\n      Rust: ${JSON.stringify(rust)}\n`)
        }
    }
}

await Bun.write(resolve(CACHE_DIR, 'report.json'), JSON.stringify({ sides: SIDES, isSelfCheck, results }, null, 4))
process.exit(results.some(({ failures }) => failures.length > 0) ? 1 : 0)
