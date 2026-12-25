import { resolve } from 'node:path'
import { CACHE_DIR, SIDES, type Side } from './config'
import { connectMailAccounts, createDatabaseReader, resetDatabases } from './database'
import { readMailbox, resetMailboxes } from './mailbox'
import { createMongoReader } from './mongo'
import {
    FIRST_ERROR_STATUS,
    MISSING,
    compareResponses,
    compareTables,
    findChangedRows,
    isKeptPrivate,
    isOwnOrigin,
    isPersonal,
    type Difference,
    type TableRows,
} from './diff'
import { buildOrigin, startServer } from './servers'
import { createSessionCookie } from './session'
import { MISSING_CONTENT_TYPE_HEADER } from './platform'
import { createSmtpServer } from './smtp'
import { createUpstreamServer } from './upstream'
import { SUITES } from './cases'
import type { CapturedResponse, CompareCase, CompareSuite, Normalizer, RequestSpec, Saved } from './types'

const SELF_FLAG = '--self'
const PICTURE_CONTENT_TYPE = 'image/png'
const SETTLE_INTERVAL_MS = 10
const MAX_PRINTED_FAILURES = 8
const TEXT_CONTENT_TYPE_PATTERN = /^(text\/|application\/(json|xml|javascript)|image\/svg)|\+(json|xml)/
const DATABASE_NORMALIZERS: Normalizer[] = [
    { pattern: /\\?"duration_?[mM]s\\?":\s*\d+/g, label: 'duration' },
    { pattern: /(?<="error_description":"[^"(]*)(?: \((?:[^"\\]|\\.)*\))?(?=",)/g, label: 'reason' },
]

const args = process.argv.slice(2)
const isSelfCheck = args.includes(SELF_FLAG)
const suiteFilters = args.filter((arg) => arg !== SELF_FLAG)

const sendRequest = async (side: Side, baseUrl: string, spec: RequestSpec): Promise<CapturedResponse> => {
    const isRust = side === 'rust' && !isSelfCheck
    const headers = new Headers({ 'accept-encoding': 'identity', ...spec.headers, ...(isRust ? spec.rustHeaders : {}) })
    if (spec.actor) headers.set('cookie', [headers.get('cookie'), createSessionCookie(spec.actor)].filter(Boolean).join('; '))
    if (spec.json !== undefined) headers.set('content-type', 'application/json')
    const response = await fetch(`${baseUrl}${spec.path}`, {
        method: spec.method ?? 'GET',
        headers,
        body:
            spec.createForm?.() ?? (spec.form && new URLSearchParams(spec.form)) ?? (spec.json === undefined ? spec.body : JSON.stringify(spec.json)),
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
        ...(contentType === PICTURE_CONTENT_TYPE ? { picture: bytes } : {}),
    }
}

const waitForBackgroundWrites = async ({
    readStatementCount,
}: Pick<ReturnType<typeof createDatabaseReader>, 'readStatementCount'>): Promise<number> => {
    const current = await readStatementCount()
    await Bun.sleep(SETTLE_INTERVAL_MS)
    return (await readStatementCount()) === current ? current : waitForBackgroundWrites({ readStatementCount })
}

const createSideContext = async (side: Side, suite: CompareSuite) => {
    const upstream = createUpstreamServer(side, suite.upstream ?? [])
    const mongo = suite.mongo ? await createMongoReader(side, suite.mongo) : undefined
    const server = await startServer(isSelfCheck ? 'origin' : side, side)
    const reader = createDatabaseReader(side)
    const smtp = suite.mailbox ? createSmtpServer(side, upstream.record) : undefined
    const readAllTables = async () =>
        new Map([...(await reader.readTables()), ...((await mongo?.readCollections()) ?? []), ...(suite.mailbox ? await readMailbox(side) : [])])
    const stop = async () => {
        await server.stop()
        smtp?.stop()
        await Promise.all([reader.close(), mongo?.close(), upstream.stop()])
    }

    const readInitialState = async () => {
        try {
            return { saved: {} as Saved, tables: (await readAllTables()) as TableRows, statements: await reader.readStatementCount() }
        } catch (error) {
            await stop()
            throw error
        }
    }
    const state = await readInitialState()

    const run = async ({ request, save }: CompareCase) => {
        const spec = typeof request === 'function' ? request(state.saved) : request
        const response = await sendRequest(side, server.baseUrl, spec)
        if (save) state.saved = { ...state.saved, ...save(response) }
        const statements = await waitForBackgroundWrites(reader)
        const tables = await readAllTables()
        const statementCount = statements - state.statements
        state.statements = statements
        const changes = findChangedRows(state.tables, tables)
        state.tables = tables
        return { spec, method: spec.method ?? 'GET', response, changes, statementCount, upstreamRequests: upstream.takeRequests() }
    }

    return { run, stop }
}

type RunResult = Awaited<ReturnType<Awaited<ReturnType<typeof createSideContext>>['run']>>

const keepPictures = async (name: string, origin: RunResult, rust: RunResult) => {
    if (!origin.response.picture || !rust.response.picture) return
    await Promise.all([
        Bun.write(resolve(CACHE_DIR, 'pictures', `${name}.origin.png`), origin.response.picture),
        Bun.write(resolve(CACHE_DIR, 'pictures', `${name}.rust.png`), rust.response.picture),
    ])
}

const findDifferences = (
    { intended, pictureTolerance = 0, normalize = [], additions = [], extraStatements, ignoredTables = [], ignoredRequests }: CompareCase,
    origin: RunResult,
    rust: RunResult,
) => {
    if (intended && !isSelfCheck) {
        const { status, reason } = intended
        return rust.response.status === status ? [] : [{ field: `status (${reason})`, origin: String(status), rust: String(rust.response.status) }]
    }
    const statementDifference =
        rust.response.status < FIRST_ERROR_STATUS && rust.statementCount > origin.statementCount + (extraStatements?.count ?? 0)
            ? [{ field: 'SQL 실행 횟수', origin: String(origin.statementCount), rust: String(rust.statementCount) }]
            : []
    return [
        ...statementDifference,
        ...compareResponses(origin.response, rust.response, normalize, origin.method, pictureTolerance).filter(
            (difference) =>
                !(difference.origin === MISSING && additions.includes(difference.field)) &&
                !(isPersonal(rust.spec, rust.response) && isKeptPrivate(difference)) &&
                !isOwnOrigin(rust.spec, difference),
        ),
        ...compareTables(origin.changes, rust.changes, [...DATABASE_NORMALIZERS, ...normalize]).filter(
            ({ field }) => !ignoredTables.some((table) => field === `table ${table}`),
        ),
        ...compareTables(
            new Map([['외부 요청', origin.upstreamRequests.filter((target) => !ignoredRequests?.test(target))]]),
            new Map([['외부 요청', rust.upstreamRequests.filter((target) => !ignoredRequests?.test(target))]]),
            normalize,
        ),
    ]
}

const runSuite = async (suite: CompareSuite) => {
    await resetDatabases()
    if (suite.mailbox) await Promise.all([resetMailboxes(suite.mailbox), connectMailAccounts()])
    const [origin, rust] = await Promise.all([createSideContext('origin', suite), createSideContext('rust', suite)])
    const failures: { suite: string; name: string; differences: Difference[] }[] = []
    const statementTotals = { origin: 0, rust: 0 }
    const originResponses: Record<string, CapturedResponse & { upstreamRequests: string[]; changes: Record<string, string[]> }> = {}

    try {
        for (const compareCase of suite.cases) {
            const [originResult, rustResult] = await Promise.all([origin.run(compareCase), rust.run(compareCase)])
            originResponses[compareCase.name] = {
                ...originResult.response,
                picture: undefined,
                upstreamRequests: originResult.upstreamRequests,
                changes: Object.fromEntries([...originResult.changes].filter(([, rows]) => rows.length > 0)),
            }
            const differences = findDifferences(compareCase, originResult, rustResult)
            statementTotals.origin += originResult.statementCount
            statementTotals.rust += rustResult.statementCount
            await keepPictures(compareCase.name, originResult, rustResult)
            if (differences.length > 0) failures.push({ suite: suite.name, name: compareCase.name, differences })
        }
    } finally {
        await Promise.all([origin.stop(), rust.stop()])
    }

    await Bun.write(resolve(CACHE_DIR, `origin-${suite.name}.json`), JSON.stringify(originResponses, null, 4))
    return { failures, statementTotals }
}

const suites = SUITES.filter(({ name }) => suiteFilters.length === 0 || suiteFilters.includes(name))
if (suites.length === 0) throw new Error(`해당하는 비교 묶음이 없습니다: ${suiteFilters.join(', ')}`)

await buildOrigin()

const results = []
for (const suite of suites) {
    const { failures, statementTotals } = await runSuite(suite)
    results.push({ suite: suite.name, total: suite.cases.length, failures, statementTotals })
    process.stdout.write(
        `${suite.name}: ${suite.cases.length}건 중 차이 ${failures.length}건 (SQL ${statementTotals.origin} → ${statementTotals.rust}회)\n`,
    )
    for (const { name, differences } of failures.slice(0, MAX_PRINTED_FAILURES)) {
        process.stdout.write(`  [${name}]\n`)
        for (const { field, origin, rust } of differences) {
            process.stdout.write(`    ${field}\n      원본: ${JSON.stringify(origin)}\n      Rust: ${JSON.stringify(rust)}\n`)
        }
    }
}

await Bun.write(resolve(CACHE_DIR, 'report.json'), JSON.stringify({ sides: SIDES, isSelfCheck, results }, null, 4))
process.exit(results.some(({ failures }) => failures.length > 0) ? 1 : 0)
