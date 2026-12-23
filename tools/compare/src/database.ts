import { SQL, RedisClient, spawn } from 'bun'
import { resolve } from 'node:path'
import { MYSQL_PORT, MYSQL_ROOT_PASSWORD, REDIS_PORT, REPOSITORY_DIR, SCHEMA_DATABASE, SIDES, SIDE_CONFIG, type Side } from './config'

const LOG_TABLES = ['log_events', 'weather_api_log']

export const runMysql = async (sql: string, database?: string) => {
    const command = ['docker', 'compose', 'exec', '-T', 'mysql', 'mysql', '-uroot', `-p${MYSQL_ROOT_PASSWORD}`, '--default-character-set=utf8mb4']
    const child = spawn([...command, ...(database ? [database] : [])], {
        cwd: REPOSITORY_DIR,
        stdin: new Blob([sql]),
        stdout: 'ignore',
        stderr: 'pipe',
    })
    const [errorOutput, exitCode] = await Promise.all([new Response(child.stderr).text(), child.exited])
    if (exitCode !== 0) throw new Error(`mysql 실행 실패(${exitCode}): ${errorOutput}`)
}

const readSql = async (name: string) => Bun.file(resolve(REPOSITORY_DIR, 'database', name)).text()

/** Changing a password, even to the same one, makes MySQL forget earlier logins. Every server then has to log in like after a restart. */
const createDatabaseSql = (database: string) => `
    DROP DATABASE IF EXISTS ${database};
    CREATE DATABASE ${database};
    CREATE USER IF NOT EXISTS ${database};
    ALTER USER ${database} IDENTIFIED BY '${MYSQL_ROOT_PASSWORD}';
    GRANT ALL ON ${database}.* TO ${database};
`

export const resetDatabases = async (adjustSeed = (seed: string) => seed) => {
    const [schema, original] = await Promise.all([readSql('schema.sql'), readSql('seed.sql')])
    const seed = adjustSeed(original)
    await Promise.all(
        SIDES.map(async (side) => {
            const { database, redisIndex } = SIDE_CONFIG[side]
            await runMysql(createDatabaseSql(database))
            await runMysql(`SET FOREIGN_KEY_CHECKS = 0;\n${schema}\nSET FOREIGN_KEY_CHECKS = 1;\n${seed}`, database)
            const redis = new RedisClient(`redis://127.0.0.1:${REDIS_PORT}/${redisIndex}`)
            await redis.send('FLUSHDB', [])
            redis.close()
        }),
    )
}

export const connectMailAccounts = async () => {
    await Promise.all(
        SIDES.map(async (side) => {
            const { database, imapPort, smtpPort } = SIDE_CONFIG[side]
            await runMysql(`UPDATE mail_accounts SET imap_port = ${imapPort}, smtp_port = ${smtpPort} WHERE imap_host = '127.0.0.1'`, database)
        }),
    )
}

export const createDatabaseReader = (side: Side) => {
    const { database } = SIDE_CONFIG[side]
    const sql = new SQL(`mysql://root:${MYSQL_ROOT_PASSWORD}@127.0.0.1:${MYSQL_PORT}/${SCHEMA_DATABASE}`, { max: 4 })

    const readTables = async () => {
        const tables: { name: string }[] =
            await sql`SELECT TABLE_NAME AS name FROM information_schema.TABLES WHERE TABLE_SCHEMA = ${database} ORDER BY TABLE_NAME`
        const entries = await Promise.all(
            tables.map(async ({ name }) => {
                const rows: Record<string, unknown>[] = await sql.unsafe(`SELECT * FROM \`${database}\`.\`${name}\``)
                const comparableRows = LOG_TABLES.includes(name) ? rows.map(({ id: _, ...row }) => row) : rows
                return [name, comparableRows.map((row) => JSON.stringify(row))] as const
            }),
        )
        return new Map(entries)
    }

    const readStatementCount = async () => {
        const [row]: { count: string | number }[] = await sql`
            SELECT COALESCE(SUM(COUNT_STAR), 0) AS count
            FROM performance_schema.events_statements_summary_by_user_by_event_name
            WHERE USER = ${database}
              AND (EVENT_NAME = 'statement/com/Execute' OR EVENT_NAME LIKE 'statement/sql/%')
              AND EVENT_NAME NOT IN ('statement/sql/begin', 'statement/sql/commit', 'statement/sql/rollback', 'statement/sql/set_option', 'statement/sql/prepare_sql', 'statement/sql/execute_sql')`
        return Number(row?.count ?? 0)
    }

    const close = () => sql.close()

    return { readTables, readStatementCount, close }
}
