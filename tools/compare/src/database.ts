import { SQL, RedisClient, spawn } from 'bun'
import { resolve } from 'node:path'
import { MYSQL_PORT, MYSQL_ROOT_PASSWORD, REDIS_PORT, REPOSITORY_DIR, RUST_BINARY, SCHEMA_DATABASE, SIDES, SIDE_CONFIG, type Side } from './config'

const LOG_TABLES = ['log_events', 'weather_api_log']
/** What only the new hub writes for itself, about how the tables were made and how jobs went. The times are never the same twice. */
const HUB_TABLES = ['hub_migration', 'job_run']

const GENERATED_ID_PATTERN = /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/

/**
 * The new hub also records who made a failed request, and numbers requests that came without a number. The original does neither, so both are
 * left out of comparisons.
 */
const withoutAdditions = ({ details, correlation_id: id, ...row }: Record<string, unknown>) => {
    const event = { ...row, correlation_id: typeof id === 'string' && GENERATED_ID_PATTERN.test(id) ? null : id }
    if (typeof details !== 'object' || details === null) return { ...event, details }
    return { ...event, details: Object.fromEntries(Object.entries(details).filter(([key]) => key !== 'userId')) }
}

/** The new hub collects these and stores many at a time with one statement, after some later request. The original does not store them. */
export const REQUEST_LOG_TABLE = 'api_request_log'

export type DatabaseReader = {
    readTables: () => Promise<Map<string, string[]>>
    /** A number that changes while the server still uses the database. */
    readActivity: () => Promise<number>
    /** Whether that number is how many statements were run, which then is compared too. */
    areStatementsCounted: boolean
    close: () => Promise<void>
}

/** Runs SQL in a container, which `enter` opens. */
export const runMysqlIn = async (enter: string[], sql: string, database?: string) => {
    const command = [...enter, 'mysql', '-uroot', `-p${MYSQL_ROOT_PASSWORD}`, '--default-character-set=utf8mb4']
    const child = spawn([...command, ...(database ? [database] : [])], {
        cwd: REPOSITORY_DIR,
        stdin: new Blob([sql]),
        stdout: 'ignore',
        stderr: 'pipe',
    })
    const [errorOutput, exitCode] = await Promise.all([new Response(child.stderr).text(), child.exited])
    if (exitCode !== 0) throw new Error(`mysql 실행 실패(${exitCode}): ${errorOutput}`)
}

export const runMysql = async (sql: string, database?: string) => runMysqlIn(['docker', 'compose', 'exec', '-T', 'mysql'], sql, database)

const readSeed = async () => Bun.file(resolve(REPOSITORY_DIR, 'database/seed.sql')).text()

/** Creates the tables in the same way as on a server. */
const migrate = async (port: number, database: string) => {
    const child = spawn([RUST_BINARY, 'migrate'], {
        env: { DATABASE_URL: `mysql://${database}:${MYSQL_ROOT_PASSWORD}@127.0.0.1:${port}/${database}` },
        stdout: 'ignore',
        stderr: 'pipe',
    })
    const [errorOutput, exitCode] = await Promise.all([new Response(child.stderr).text(), child.exited])
    if (exitCode !== 0) throw new Error(`hub migrate 실행 실패(${exitCode}): ${errorOutput}`)
}

/** Changing a password, even to the same one, makes MySQL forget earlier logins. Every server then has to log in like after a restart. */
export const createDatabaseSql = (database: string) => `
    DROP DATABASE IF EXISTS ${database};
    CREATE DATABASE ${database};
    CREATE USER IF NOT EXISTS ${database};
    ALTER USER ${database} IDENTIFIED BY '${MYSQL_ROOT_PASSWORD}';
    GRANT ALL ON ${database}.* TO ${database};
`

/** Creates a database with the sample data. An older one of that name is lost. */
export const createDatabase = async (run: typeof runMysql, port: number, database: string, adjustSeed = (seed: string) => seed) => {
    await run(createDatabaseSql(database))
    await migrate(port, database)
    await run(adjustSeed(await readSeed()), database)
}

export const resetDatabase = async (side: Side, adjustSeed = (seed: string) => seed) => {
    const { database, redisIndex } = SIDE_CONFIG[side]
    await createDatabase(runMysql, MYSQL_PORT, database, adjustSeed)
    const redis = new RedisClient(`redis://127.0.0.1:${REDIS_PORT}/${redisIndex}`)
    await redis.send('FLUSHDB', [])
    redis.close()
}

export const resetDatabases = async (adjustSeed = (seed: string) => seed) => {
    await Promise.all(SIDES.map(async (side) => resetDatabase(side, adjustSeed)))
}

export const connectMailAccounts = async () => {
    await Promise.all(
        SIDES.map(async (side) => {
            const { database, imapPort, smtpPort } = SIDE_CONFIG[side]
            await runMysql(`UPDATE mail_accounts SET imap_port = ${imapPort}, smtp_port = ${smtpPort} WHERE imap_host = '127.0.0.1'`, database)
        }),
    )
}

export const createDatabaseReader = (side: Side) => createDatabaseReaderAt(MYSQL_PORT, SIDE_CONFIG[side].database)

export const createDatabaseReaderAt = (port: number, database: string): DatabaseReader => {
    const sql = new SQL(`mysql://root:${MYSQL_ROOT_PASSWORD}@127.0.0.1:${port}/${SCHEMA_DATABASE}`, { max: 4 })

    const readTables = async () => {
        const tables: { name: string }[] =
            await sql`SELECT TABLE_NAME AS name FROM information_schema.TABLES WHERE TABLE_SCHEMA = ${database} AND TABLE_NAME NOT IN ${sql(HUB_TABLES)} ORDER BY TABLE_NAME`
        const entries = await Promise.all(
            tables.map(async ({ name }) => {
                const rows: Record<string, unknown>[] = await sql.unsafe(`SELECT * FROM \`${database}\`.\`${name}\``)
                const comparableRows = LOG_TABLES.includes(name)
                    ? rows.map(({ id: _, ...row }) => ('details' in row ? withoutAdditions(row) : row))
                    : rows
                return [name, comparableRows.map((row) => JSON.stringify(row))] as const
            }),
        )
        return new Map(entries)
    }

    const readActivity = async () => {
        // The new hub reads the switches of the applications again every few seconds, whichever request comes next.
        const [row]: { count: string | number }[] = await sql`
            SELECT (
                SELECT COALESCE(SUM(COUNT_STAR), 0)
                FROM performance_schema.events_statements_summary_by_user_by_event_name
                WHERE USER = ${database}
                  AND (EVENT_NAME = 'statement/com/Execute' OR EVENT_NAME LIKE 'statement/sql/%')
                  AND EVENT_NAME NOT IN ('statement/sql/begin', 'statement/sql/commit', 'statement/sql/rollback', 'statement/sql/set_option', 'statement/sql/prepare_sql', 'statement/sql/execute_sql')
            ) - (
                SELECT COALESCE(SUM(COUNT_STAR), 0)
                FROM performance_schema.events_statements_summary_by_digest
                WHERE SCHEMA_NAME = ${database} AND DIGEST_TEXT LIKE 'EXECUTE SELECT%domain_switch%'
            ) AS count`
        return Number(row?.count ?? 0)
    }

    const close = () => sql.close()

    return { readTables, readActivity, areStatementsCounted: true, close }
}
