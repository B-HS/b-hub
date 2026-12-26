import { resolve } from 'node:path'
import { CACHE_DIR, SIDES, type Side } from './config'
import { APPS } from './apps'
import { isAppName, type CompareApp } from './apps/types'
import { REQUEST_LOG_TABLE, connectMailAccounts, type DatabaseReader } from './database'
import { createIdentifierLabels, findSharedIdentifiers, type IdentifierLabels } from './identifiers'
import { readMailbox, resetMailboxes } from './mailbox'
import { createMongoReader } from './mongo'
import {
    FIRST_ERROR_STATUS,
    MISSING,
    compareActionResponses,
    compareNumberForms,
    compareResponses,
    compareTables,
    findChangedRows,
    isKeptPrivate,
    isKnown,
    isOwnOrigin,
    isPersonal,
    type Difference,
    type TableRows,
} from './diff'
import { ACTION_PATH, MISSING_CONTENT_TYPE_HEADER } from './platform'
import { normalizeText } from './normalize'
import { createSmtpServer } from './smtp'
import { createUpstreamServer } from './upstream'
import type { CapturedResponse, CompareCase, CompareSuite, Normalizer, RequestSpec, Saved } from './types'

const SELF_FLAG = '--self'
const APP_OPTION = '--app='
const UPSTREAM_TABLE = '외부 요청'
const PICTURE_CONTENT_TYPE = 'image/png'
/** What no original sends. The new hub gives every request a number, which would shift those of all other identifiers. */
const OWN_HEADERS = new Set([MISSING_CONTENT_TYPE_HEADER, 'x-correlation-id'])
const SETTLE_INTERVAL_MS = 10
const MAX_PRINTED_FAILURES = 8
const UNFINISHED_INTERVAL_MS = 50
const MAX_UNFINISHED_CHECKS = 200
const TEXT_CONTENT_TYPE_PATTERN = /^(text\/|application\/(json|xml|javascript)|image\/svg)|\+(json|xml)/
const DATABASE_NORMALIZERS: Normalizer[] = [
    { pattern: /\\?"duration_?[mM]s\\?":\s*\d+/g, label: 'duration' },
    { pattern: /(?<="error_description":"[^"(]*)(?: \((?:[^"\\]|\\.)*\))?(?=",)/g, label: 'reason' },
]

const args = process.argv.slice(2)
const isSelfCheck = args.includes(SELF_FLAG)
const suiteFilters = args.filter((arg) => arg !== SELF_FLAG && !arg.startsWith(APP_OPTION))
const appName = args.find((arg) => arg.startsWith(APP_OPTION))?.slice(APP_OPTION.length) ?? 'hub'
if (!isAppName(appName)) throw new Error(`해당하는 앱이 없습니다: ${appName}`)
const app: CompareApp = APPS[appName]
const fileSuffix = appName === 'hub' ? '' : `-${appName}`

type AppCase = CompareCase<string>
type AppRequest = RequestSpec<string>

/** What runs on each side. The original runs on both to find out what differs between any two runs. */
const IMPLEMENTATIONS: Record<Side, Side> = { origin: 'origin', rust: isSelfCheck ? 'origin' : 'rust' }

/** Describes the request as the server of that side gets it. */
const adaptRequest = (spec: AppRequest, implementation: Side): AppRequest => {
    if (implementation === 'origin') {
        return spec.action ? { ...spec, path: ACTION_PATH, method: 'POST', json: spec.action } : spec
    }
    const headers = { ...spec.headers, ...spec.rustHeaders }
    return { ...spec, path: app.toHubPath(spec.path), headers, ...spec.rust }
}

const sendRequest = async (side: Side, baseUrl: string, request: AppRequest, index: number): Promise<CapturedResponse> => {
    const implementation = IMPLEMENTATIONS[side]
    const spec = adaptRequest(request, implementation)
    const headers = new Headers({ 'accept-encoding': 'identity', ...app.createHeaders?.(index), ...spec.headers })
    const { cookie, ...credentials } = spec.actor ? app.signIn(spec.actor, implementation) : {}
    if (cookie) headers.set('cookie', [headers.get('cookie'), cookie].filter(Boolean).join('; '))
    for (const [name, value] of Object.entries(credentials)) headers.set(name, value)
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
        headers: [...response.headers.entries()].filter(([name]) => !OWN_HEADERS.has(name) && !(isContentTypeMissing && name === 'content-type')),
        body: isBinary ? `${bytes.length}:${Bun.SHA256.hash(bytes, 'hex')}` : new TextDecoder().decode(bytes),
        isBinary,
        ...(contentType === PICTURE_CONTENT_TYPE ? { picture: bytes } : {}),
    }
}

const waitForBackgroundWrites = async ({ readActivity }: Pick<DatabaseReader, 'readActivity'>): Promise<number> => {
    const current = await readActivity()
    await Bun.sleep(SETTLE_INTERVAL_MS)
    return (await readActivity()) === current ? current : waitForBackgroundWrites({ readActivity })
}

/**
 * Replaces what differs between any two runs, before rows are put in order. What means nothing goes first, because a part of it may look
 * like an identifier in one run and not in the other, which would shift all later numbers.
 */
const labelResult = (result: RunResult, labels: IdentifierLabels, normalizers: Normalizer[]): RunResult => {
    const { response, changes, upstreamRequests } = result
    const labelText = (text: string) => labels.labelText(normalizeText(text, normalizers))
    const body = response.isBinary ? response.body : labelText(response.body)
    const headers = response.headers.map(([name, value]): [string, string] => [name, labelText(value)])
    const rows = new Map([...changes, [UPSTREAM_TABLE, upstreamRequests] as const])
    const { [UPSTREAM_TABLE]: labelledRequests = [], ...labelledChanges } = Object.fromEntries(
        labels.labelRows(new Map([...rows].map(([table, entries]) => [table, entries.map((row) => normalizeText(row, normalizers))]))),
    )
    return {
        ...result,
        response: { ...response, body, headers },
        changes: new Map(Object.entries(labelledChanges)),
        upstreamRequests: labelledRequests,
    }
}

/** The new hub may answer something else, which is reported as a difference. The cases after that should still run. */
const readSaved = (save: AppCase['save'], response: CapturedResponse, implementation: Side): Saved => {
    try {
        return save?.(response) ?? {}
    } catch (error) {
        if (implementation === 'origin') throw error
        return {}
    }
}

const createSideContext = async (side: Side, suite: CompareSuite<string>) => {
    const upstream = createUpstreamServer(side, suite.upstream ?? [])
    const mongo = suite.mongo ? await createMongoReader(side, suite.mongo) : undefined
    const server = await app.startServer(IMPLEMENTATIONS[side], side)
    const reader = app.createReader(IMPLEMENTATIONS[side], side)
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
            return { saved: {} as Saved, tables: (await readAllTables()) as TableRows, activity: await reader.readActivity(), requests: 0 }
        } catch (error) {
            await stop()
            throw error
        }
    }
    const state = await readInitialState()

    /** Something may be written while the tables are read. Then neither would fit to the other. */
    const readSettled = async (): Promise<{ activity: number; tables: TableRows }> => {
        const activity = await waitForBackgroundWrites(reader)
        const tables = await readAllTables()
        return (await reader.readActivity()) === activity ? { activity, tables } : readSettled()
    }

    const waitUntilFinished = async (checks = MAX_UNFINISHED_CHECKS): Promise<void> => {
        const { table, pattern } = suite.unfinished ?? {}
        if (!table || checks === 0 || !(await readAllTables()).get(table)?.some((row) => pattern?.test(row))) return
        await Bun.sleep(UNFINISHED_INTERVAL_MS)
        return waitUntilFinished(checks - 1)
    }

    const run = async ({ request, save, readHubAnswer }: AppCase) => {
        const spec = typeof request === 'function' ? request(state.saved) : request
        const answer = await sendRequest(side, server.baseUrl, spec, state.requests)
        const response = IMPLEMENTATIONS[side] === 'rust' && readHubAnswer ? readHubAnswer(answer) : answer
        state.requests += 1
        state.saved = { ...state.saved, ...readSaved(save, response, IMPLEMENTATIONS[side]) }
        await waitUntilFinished()
        const { activity, tables } = await readSettled()
        const changes = new Map(findChangedRows(state.tables, tables))
        const isRequestLogWritten = (changes.get(REQUEST_LOG_TABLE)?.length ?? 0) > 0
        changes.delete(REQUEST_LOG_TABLE)
        const statementCount = reader.areStatementsCounted ? activity - state.activity - Number(isRequestLogWritten) : 0
        state.activity = activity
        state.tables = tables
        return { spec, method: spec.method ?? 'GET', response, changes, statementCount, upstreamRequests: upstream.takeRequests() }
    }

    return { run, stop, initialTables: state.tables, areStatementsCounted: reader.areStatementsCounted }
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
    {
        intended,
        pictureTolerance = 0,
        normalize = [],
        additions = [],
        omissions = [],
        extraStatements,
        ignoredTables = [],
        ignoredRequests,
        ignoredFields,
        knownDifferences = [],
    }: AppCase,
    origin: RunResult,
    rust: RunResult,
    areStatementsCounted: boolean,
) => {
    if (intended && !isSelfCheck) {
        const { status, reason } = intended
        return rust.response.status === status ? [] : [{ field: `status (${reason})`, origin: String(status), rust: String(rust.response.status) }]
    }
    const statementDifference =
        areStatementsCounted &&
        rust.response.status < FIRST_ERROR_STATUS &&
        rust.statementCount > origin.statementCount + ((extraStatements ?? app.extraStatements)?.count ?? 0)
            ? [{ field: 'SQL 실행 횟수', origin: String(origin.statementCount), rust: String(rust.statementCount) }]
            : []
    const responseDifferences = origin.spec.action
        ? compareActionResponses(origin.response, rust.response, normalize)
        : compareResponses(origin.response, rust.response, normalize, origin.method, pictureTolerance)
    return [
        ...statementDifference,
        ...(app.areNumberFormsCompared ? compareNumberForms(origin.response.body, rust.response.body) : []).filter(
            ({ field }) => !ignoredFields?.test(field),
        ),
        ...responseDifferences.filter(
            (difference) =>
                !ignoredFields?.test(difference.field) &&
                !(difference.origin === MISSING && additions.includes(difference.field)) &&
                !(difference.rust === MISSING && omissions.includes(difference.field)) &&
                !isKnown(knownDifferences, difference) &&
                !(isPersonal(rust.spec, rust.response) && isKeptPrivate(difference)) &&
                !isOwnOrigin(rust.spec, difference) &&
                !app.isIntended?.(difference),
        ),
        ...compareTables(origin.changes, rust.changes, [...DATABASE_NORMALIZERS, ...normalize]).filter(
            ({ field }) => !ignoredTables.some((table) => field === `table ${table}`),
        ),
        ...compareTables(
            new Map([[UPSTREAM_TABLE, origin.upstreamRequests.filter((target) => !ignoredRequests?.test(target))]]),
            new Map([[UPSTREAM_TABLE, rust.upstreamRequests.filter((target) => !ignoredRequests?.test(target))]]),
            normalize,
        ),
    ]
}

/** Makes the results of both sides comparable where a server makes up identifiers. */
const createLabelling = (origin: TableRows, rust: TableRows) => {
    const { identifiers, normalize = [] } = app
    if (!identifiers) return (results: [RunResult, RunResult]) => results
    const rowsOf = (tables: TableRows) => [...tables.values()].flat()
    const shared = findSharedIdentifiers(rowsOf(origin), rowsOf(rust), identifiers)
    const [originLabels, rustLabels] = [createIdentifierLabels(identifiers, shared), createIdentifierLabels(identifiers, shared)]
    return ([originResult, rustResult]: [RunResult, RunResult]): [RunResult, RunResult] => {
        const sent = findSharedIdentifiers([JSON.stringify(originResult.spec)], [JSON.stringify(rustResult.spec)], identifiers)
        for (const labels of [originLabels, rustLabels]) labels.keep(sent)
        return [labelResult(originResult, originLabels, normalize), labelResult(rustResult, rustLabels, normalize)]
    }
}

const runSuite = async (suite: CompareSuite<string>) => {
    await app.reset(IMPLEMENTATIONS, suite.seeds)
    if (suite.mailbox) await Promise.all([resetMailboxes(suite.mailbox), connectMailAccounts()])
    const [origin, rust] = await Promise.all([createSideContext('origin', suite), createSideContext('rust', suite)])
    const label = createLabelling(origin.initialTables, rust.initialTables)
    const areStatementsCounted = origin.areStatementsCounted && rust.areStatementsCounted
    const failures: { suite: string; name: string; differences: Difference[] }[] = []
    const statementTotals = { origin: 0, rust: 0 }
    const originResponses: Record<string, CapturedResponse & { upstreamRequests: string[]; changes: Record<string, string[]> }> = {}

    try {
        for (const suiteCase of suite.cases) {
            const compareCase = { ...suiteCase, normalize: [...(app.normalize ?? []), ...(suiteCase.normalize ?? [])] }
            const [originResult, rustResult] = label(await Promise.all([origin.run(compareCase), rust.run(compareCase)]))
            originResponses[compareCase.name] = {
                ...originResult.response,
                picture: undefined,
                upstreamRequests: originResult.upstreamRequests,
                changes: Object.fromEntries([...originResult.changes].filter(([, rows]) => rows.length > 0)),
            }
            const differences = findDifferences(compareCase, originResult, rustResult, areStatementsCounted)
            statementTotals.origin += originResult.statementCount
            statementTotals.rust += rustResult.statementCount
            await keepPictures(compareCase.name, originResult, rustResult)
            if (differences.length > 0) failures.push({ suite: suite.name, name: compareCase.name, differences })
        }
    } finally {
        await Promise.all([origin.stop(), rust.stop()])
    }

    await Bun.write(resolve(CACHE_DIR, `origin${fileSuffix}-${suite.name}.json`), JSON.stringify(originResponses, null, 4))
    return { failures, statementTotals }
}

const suites = app.suites.filter(({ name }) => suiteFilters.length === 0 || suiteFilters.includes(name))
if (suites.length === 0) throw new Error(`해당하는 비교 묶음이 없습니다: ${suiteFilters.join(', ')}`)

await app.prepare()

const results = []
for (const suite of suites) {
    const { failures, statementTotals } = await runSuite(suite)
    results.push({ suite: suite.name, total: suite.cases.length, failures, statementTotals })
    process.stdout.write(
        `${suite.name}: ${suite.cases.length}건 중 차이 ${failures.length}건${statementTotals.origin > 0 ? ` (SQL ${statementTotals.origin} → ${statementTotals.rust}회)` : ''}\n`,
    )
    for (const { name, differences } of failures.slice(0, MAX_PRINTED_FAILURES)) {
        process.stdout.write(`  [${name}]\n`)
        for (const { field, origin, rust } of differences) {
            process.stdout.write(`    ${field}\n      원본: ${JSON.stringify(origin)}\n      Rust: ${JSON.stringify(rust)}\n`)
        }
    }
}

await Bun.write(resolve(CACHE_DIR, `report${fileSuffix}.json`), JSON.stringify({ app: app.name, sides: SIDES, isSelfCheck, results }, null, 4))
process.exit(results.some(({ failures }) => failures.length > 0) ? 1 : 0)
