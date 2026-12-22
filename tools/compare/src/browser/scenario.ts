import { SQL } from 'bun'
import { mkdir } from 'node:fs/promises'
import { resolve } from 'node:path'
import { CACHE_DIR, MYSQL_PORT, MYSQL_ROOT_PASSWORD, SIDE_CONFIG, type Side } from '../config'
import { MAILBOX_TABLE, readMailbox } from '../mailbox'
import { getAppUrl, type AppName } from './apps'
import { openContext, type Browser, type BrowserContext, type Page } from './browser'
import type { Environment } from './environment'
import type { ActorName } from './sign-in'

const ACTION_TIMEOUT_MS = 10_000
const FIRST_ERROR_STATUS = 400
const SHOWN_LENGTH = 600
const PICTURES_DIR = resolve(CACHE_DIR, 'browser/failures')
/** The browser cancels requests when a page is left. */
const CANCELLED = 'net::ERR_ABORTED'
/** The browser repeats every failed response in the console. The response itself is judged instead. */
const REPEATED_FAILURE = /^Failed to load resource: the server responded with a status of/

/** Vercel serves these scripts in production. */
const VERCEL_SCRIPT = /^404 GET \S+\/_vercel\//

export type StoredMail = { folder: string; flags: string[]; subject: string | null }

export type Stage = {
    page: Page
    gateway: Environment['gateway']
    /** Opens a path of the app. */
    open: (path: string) => Promise<void>
    /** Opens the app in another browser, as somebody else. */
    openAs: (actor: ActorName | undefined, path: string) => Promise<Page>
    /** Reads the database of the hub. */
    select: (sql: string, values?: unknown[]) => Promise<Record<string, unknown>[]>
    /** Reads the mail server that the accounts of the test belong to. */
    readMails: () => Promise<StoredMail[]>
    /** Requests to the outside that the hub made since the last call. */
    takeOutgoing: () => string[]
}

export type BrowserScenario = {
    name: string
    actor?: ActorName
    /** Refusals that belong to the scenario, written like `404 GET /api/blog/posts/3`. */
    allowed?: RegExp[]
    /** The original hub fails here. Says what the new one does better. */
    fixed?: string
    run: (stage: Stage) => Promise<void>
}

export type BrowserSuite = { app: AppName; scenarios: BrowserScenario[] }

const toPath = (address: string) => {
    const url = new URL(address)
    return `${url.host === 'api.gumyo.net' ? '' : url.host}${url.pathname}${url.search}`
}

/** Collects everything that a person with open developer tools would call a fault. */
const watch = (context: BrowserContext, report: (problem: string) => void) => {
    context.on('console', (message) => {
        if (message.type() !== 'error' || REPEATED_FAILURE.test(message.text())) return
        report(`콘솔 오류: ${message.text().slice(0, SHOWN_LENGTH)}`)
    })
    context.on('weberror', (error) => report(`화면 오류: ${String(error.error()).slice(0, SHOWN_LENGTH)}`))
    context.on('requestfailed', (request) => {
        const reason = request.failure()?.errorText
        if (reason !== CANCELLED) report(`요청 실패: ${request.method()} ${toPath(request.url())} ${reason}`)
    })
    context.on('response', (response) => {
        if (response.status() >= FIRST_ERROR_STATUS) report(`${response.status()} ${response.request().method()} ${toPath(response.url())}`)
    })
}

export const createStageDatabase = (side: Side) => {
    const sql = new SQL(`mysql://root:${MYSQL_ROOT_PASSWORD}@127.0.0.1:${MYSQL_PORT}/${SIDE_CONFIG[side].database}`, { max: 2 })
    const readMails = async (): Promise<StoredMail[]> => ((await readMailbox(side)).get(MAILBOX_TABLE) ?? []).map((row) => JSON.parse(row))
    const select = async (statement: string, values: unknown[] = []): Promise<Record<string, unknown>[]> => [...(await sql.unsafe(statement, values))]
    return { select, readMails, close: () => sql.close() }
}

export const runScenario = async (
    browser: Browser,
    { gateway, upstream }: Environment,
    { select, readMails }: ReturnType<typeof createStageDatabase>,
    app: AppName,
    { name, actor, allowed = [], run }: BrowserScenario,
) => {
    const problems: string[] = []
    const report = (problem: string) => {
        if (![VERCEL_SCRIPT, ...allowed].some((pattern) => pattern.test(problem))) problems.push(problem)
    }
    const contexts: BrowserContext[] = []
    const openPage = async (as?: ActorName) => {
        const context = await openContext(browser, as)
        contexts.push(context)
        watch(context, report)
        const opened = await context.newPage()
        opened.setDefaultTimeout(ACTION_TIMEOUT_MS)
        return opened
    }

    gateway.welcomeVisitor()
    gateway.takeCalls()
    upstream.takeRequests()
    const page = await openPage(actor)
    try {
        await run({
            page,
            gateway,
            open: async (path) => {
                await page.goto(`${getAppUrl(app)}${path}`)
            },
            openAs: async (as, path) => {
                const other = await openPage(as)
                await other.goto(`${getAppUrl(app)}${path}`)
                return other
            },
            select,
            readMails,
            takeOutgoing: upstream.takeRequests,
        })
    } catch (error) {
        problems.push(Bun.stripANSI(error instanceof Error ? error.message : String(error)).slice(0, SHOWN_LENGTH * 2))
    }
    const calls = gateway.takeCalls()
    for (const { from, method, path, status } of calls) {
        if (from === 'server' && status >= FIRST_ERROR_STATUS) report(`${status} ${method} ${path} (앱 서버)`)
    }
    if (problems.length > 0) {
        await mkdir(PICTURES_DIR, { recursive: true })
        await page.screenshot({ path: resolve(PICTURES_DIR, `${app}-${name.replaceAll(/[^\p{L}\p{N}]+/gu, '-')}.png`) })
    }
    await Promise.all(contexts.map((context) => context.close()))
    return { name, problems: [...new Set(problems)], calls }
}
