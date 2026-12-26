import { mkdir, rm } from 'node:fs/promises'
import { resolve } from 'node:path'
import { SQL } from 'bun'
import { CACHE_DIR, MYSQL_PORT, MYSQL_ROOT_PASSWORD, SIDES, SIDE_CONFIG, type Side } from '../config'
import { REQUEST_LOG_TABLE, createDatabaseReaderAt, createDatabaseSql, resetDatabase, runMysql, type DatabaseReader } from '../database'
import { isHubHeader, isKeptPrivate } from '../diff'
import { findOriginDirectory, prepareOrigin, type OriginSource } from '../origins'
import { READY_PATH } from '../platform'
import { launchServer, startHub, type ServerLaunch } from '../servers'
import { createSqliteReader, runSqlite } from '../sqlite'
import type { AppName, CompareApp } from './types'

const TOOL_DIR = resolve(import.meta.dir, '..')
const PRELOADS = {
    fetch: resolve(TOOL_DIR, 'origin-preload.ts'),
    next: resolve(TOOL_DIR, 'origin/next-preload.ts'),
}
const STATEMENT_BREAK = '--> statement-breakpoint'

type Row = Record<string, unknown>
export type SideAddresses = { databaseUrl: string; upstreamUrl: string }

type OriginServer =
    | {
          kind: 'next-routes'
          /** The folder below which Next.js serves the site from its root. */
          routes: string
          /** What the settings of Next.js add to every answer. */
          headers?: Record<string, string>
      }
    | {
          kind: 'fetch'
          /** A file whose default export has a `fetch` function. */
          entry: string
      }

export type OriginAppDefinition = Omit<CompareApp, 'name' | 'prepare' | 'reset' | 'startServer' | 'createReader' | 'toHubPath'> &
    Partial<Pick<CompareApp, 'toHubPath'>> & {
        name: Exclude<AppName, 'hub'>
        origin: OriginSource
        server: OriginServer
        environment: (addresses: SideAddresses) => Record<string, string>
        database: {
            kind: 'sqlite' | 'mysql'
            /** The folder with the migrations and their journal. */
            migrations: string
            /** Files with SQL for the sample data, in the form of the original. */
            seeds: string[]
        }
        /** The tables of the new hub, where a table has another name or shape there. Others only get the prefix of the app. */
        tables?: Record<string, { name?: string; convert?: (row: Row) => Row | null } | null>
        hub?: {
            environment?: Record<string, string>
            /** Files with SQL for the same sample data in the tables of the new hub. */
            seeds?: string[]
            /** Changes rows whose bytes may differ although they say the same. */
            convert?: (table: string, row: Row) => Row
        }
    }

/** Runs a file of the original without the settings that lie beside it, and with nothing outside of this machine in reach. */
export const createOriginCommand = (directory: string, file: string, isNext: boolean) => [
    'bun',
    '--no-env-file',
    ...['--preload', PRELOADS.fetch],
    ...(isNext ? ['--preload', PRELOADS.next] : []),
    resolve(directory, file),
]

const readMigrations = async (directory: string) => {
    const { entries }: { entries: { tag: string }[] } = await Bun.file(resolve(directory, 'meta/_journal.json')).json()
    const files = await Promise.all(entries.map(async ({ tag }) => Bun.file(resolve(directory, `${tag}.sql`)).text()))
    return files.flatMap((text) => text.split(STATEMENT_BREAK)).filter((statement) => statement.trim() !== '')
}

const readSeeds = async (files: string[]) => (await Promise.all(files.map(async (file) => Bun.file(file).text()))).join('\n')

const endStatement = (statement: string) => (statement.trimEnd().endsWith(';') ? statement : `${statement.trimEnd()};`)

/** An original may refuse to ask MySQL for the key that the first login needs. MySQL remembers this login, so the next ones do without. */
const rememberLogin = async (url: string) => {
    const sql = new SQL(url, { max: 1, allowPublicKeyRetrieval: true })
    await sql`SELECT 1`
    await sql.close()
}

const INSTANT_COLUMN_PATTERN = /_at$/
/** Milliseconds of a year that the sample data uses. Large numbers come as text from some databases. */
const INSTANT_PATTERN = /^1\d{12}$/

/** Some tables hold times as numbers. Written like the others, they can be compared and recognized as recent. */
export const readValue = (column: string, value: unknown) =>
    INSTANT_COLUMN_PATTERN.test(column) && (typeof value === 'number' || typeof value === 'string') && INSTANT_PATTERN.test(String(value))
        ? new Date(Number(value)).toISOString()
        : value

/** Writes a row in the same way whatever database it comes from. */
const writeRow = (row: Row) =>
    JSON.stringify(
        Object.fromEntries(
            Object.entries(row)
                .toSorted(([left], [right]) => (left < right ? -1 : 1))
                .map(([column, value]) => [column, readValue(column, value)]),
        ),
    )

/** Changes the rows of a database so that the original and the new hub show the same. */
const createConvertedReader = (reader: DatabaseReader, convert: (table: string, row: Row) => { table: string; row: Row } | null): DatabaseReader => {
    const readTables = async () => {
        const converted = new Map<string, string[]>()
        for (const [table, rows] of await reader.readTables()) {
            for (const text of rows) {
                const result = convert(table, JSON.parse(text))
                if (result) converted.set(result.table, [...(converted.get(result.table) ?? []), writeRow(result.row)])
            }
        }
        return converted
    }
    return { ...reader, readTables }
}

/** Describes an app whose original has a repository and a database of its own. */
export const createOriginApp = (definition: OriginAppDefinition): CompareApp => {
    const { name, origin, server, environment, database, tables = {}, hub = {}, ...shared } = definition
    const prefix = `${name}_`
    const isNext = server.kind === 'next-routes'
    const originDirectory = findOriginDirectory(origin)
    const originDatabase = (side: Side) => `${name}_${side}`
    const databaseFile = (side: Side) => resolve(CACHE_DIR, 'databases', `${originDatabase(side)}.db`)
    const databaseUrl = (side: Side) =>
        database.kind === 'sqlite'
            ? `file:${databaseFile(side)}`
            : `mysql://${originDatabase(side)}:${MYSQL_ROOT_PASSWORD}@127.0.0.1:${MYSQL_PORT}/${originDatabase(side)}`

    const resetOrigin = async (side: Side, seeds = database.seeds) => {
        const migrations = await readMigrations(resolve(originDirectory, database.migrations))
        const seed = await readSeeds(seeds)
        if (database.kind === 'sqlite') {
            await mkdir(resolve(CACHE_DIR, 'databases'), { recursive: true })
            await Promise.all(['', '-journal', '-wal', '-shm'].map((suffix) => rm(`${databaseFile(side)}${suffix}`, { force: true })))
            runSqlite(databaseFile(side), [...migrations, seed])
            return
        }
        await runMysql(createDatabaseSql(originDatabase(side)))
        await runMysql(`${migrations.map(endStatement).join('\n')}\n${seed}`, originDatabase(side))
        await rememberLogin(databaseUrl(side))
    }

    const resetHub = async (side: Side, seeds = hub.seeds ?? []) => {
        await resetDatabase(side)
        // Applications are off in the beginning, and one that is off answers everything with 503.
        await runMysql(`UPDATE domain_switch SET mode = 'on' WHERE domain = '${name}'`, SIDE_CONFIG[side].database)
        if (seeds.length > 0) await runMysql(await readSeeds(seeds), SIDE_CONFIG[side].database)
    }

    const createOriginLaunch = (side: Side): ServerLaunch => {
        const { port, upstreamPort } = SIDE_CONFIG[side]
        const upstreamUrl = `http://127.0.0.1:${upstreamPort}`
        const entry = isNext ? resolve(TOOL_DIR, 'origin/next-server.ts') : resolve(TOOL_DIR, 'origin-server.ts')
        return {
            command: createOriginCommand(originDirectory, entry, isNext),
            directory: originDirectory,
            readyPath: isNext ? READY_PATH.next : READY_PATH.hub,
            environment: {
                PATH: process.env.PATH ?? '',
                HOME: CACHE_DIR,
                TZ: 'UTC',
                NODE_ENV: 'production',
                PORT: String(port),
                UPSTREAM_ORIGIN: upstreamUrl,
                ...(isNext
                    ? { ORIGIN_ROUTES: server.routes, ORIGIN_HEADERS: JSON.stringify(server.headers ?? {}) }
                    : { ORIGIN_BUNDLE: resolve(originDirectory, server.entry) }),
                ...environment({ databaseUrl: databaseUrl(side), upstreamUrl }),
            },
        }
    }

    const createOriginReader = (side: Side) => {
        const reader = database.kind === 'sqlite' ? createSqliteReader(databaseFile(side)) : createDatabaseReaderAt(MYSQL_PORT, originDatabase(side))
        return createConvertedReader(reader, (table, row) => {
            const target = tables[table]
            if (target === null) return null
            const converted = target?.convert ? target.convert(row) : row
            return converted && { table: target?.name ?? (table.startsWith(prefix) ? table : `${prefix}${table}`), row: converted }
        })
    }

    return {
        toHubPath: (path) => path.replace(/^\/api(?=[/?]|$)/, `/api/${name}`),
        // Applications live by these rules of the hub, and nothing of theirs may stay in a shared cache unless they say so.
        isIntended: (difference) => isHubHeader(difference) || isKeptPrivate(difference),
        ...shared,
        name,
        prepare: async () => {
            await prepareOrigin(origin)
        },
        reset: async (implementations, seeds) => {
            await Promise.all(
                SIDES.map(async (side) => (implementations[side] === 'origin' ? resetOrigin(side, seeds?.origin) : resetHub(side, seeds?.rust))),
            )
        },
        startServer: async (implementation, side) =>
            implementation === 'origin' ? launchServer(side, createOriginLaunch(side)) : startHub(side, hub.environment),
        createReader: (implementation, side) =>
            implementation === 'origin'
                ? createOriginReader(side)
                : createConvertedReader(createDatabaseReaderAt(MYSQL_PORT, SIDE_CONFIG[side].database), (table, row) =>
                      table.startsWith(prefix) || table === REQUEST_LOG_TABLE ? { table, row: hub.convert?.(table, row) ?? row } : null,
                  ),
    }
}
