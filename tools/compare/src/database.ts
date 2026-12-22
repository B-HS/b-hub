import { SQL, RedisClient, spawn } from 'bun'
import { resolve } from 'node:path'
import { MYSQL_PORT, MYSQL_ROOT_PASSWORD, REDIS_PORT, REPOSITORY_DIR, SIDES, SIDE_CONFIG, type Side } from './config'

const LOG_TABLE = 'log_events'

const runMysql = async (sql: string, database?: string) => {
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

export const resetDatabases = async () => {
    const [schema, seed] = await Promise.all([readSql('schema.sql'), readSql('seed.sql')])
    await Promise.all(
        SIDES.map(async (side) => {
            const { database, redisIndex } = SIDE_CONFIG[side]
            await runMysql(`DROP DATABASE IF EXISTS ${database}; CREATE DATABASE ${database};`)
            await runMysql(`SET FOREIGN_KEY_CHECKS = 0;\n${schema}\nSET FOREIGN_KEY_CHECKS = 1;\n${seed}`, database)
            const redis = new RedisClient(`redis://127.0.0.1:${REDIS_PORT}/${redisIndex}`)
            await redis.send('FLUSHDB', [])
            redis.close()
        }),
    )
}

export const createDatabaseReader = (side: Side) => {
    const sql = new SQL(`mysql://root:${MYSQL_ROOT_PASSWORD}@127.0.0.1:${MYSQL_PORT}/${SIDE_CONFIG[side].database}`, { max: 4 })

    const readTables = async () => {
        const tables: { name: string }[] =
            await sql`SELECT TABLE_NAME AS name FROM information_schema.TABLES WHERE TABLE_SCHEMA = DATABASE() ORDER BY TABLE_NAME`
        const entries = await Promise.all(
            tables.map(async ({ name }) => {
                const rows: Record<string, unknown>[] = await sql.unsafe(`SELECT * FROM \`${name}\``)
                const comparableRows = name === LOG_TABLE ? rows.map(({ id: _, ...row }) => row) : rows
                return [name, comparableRows.map((row) => JSON.stringify(row))] as const
            }),
        )
        return new Map(entries)
    }

    const close = () => sql.close()

    return { readTables, close }
}
