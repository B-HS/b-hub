import { Database } from 'bun:sqlite'
import type { DatabaseReader } from './database'

const WAIT_FOR_LOCK_MS = 5000
/** Reads a database file while a server uses it. */
export const createSqliteReader = (path: string): DatabaseReader => {
    const database = new Database(path, { readonly: true })
    database.run(`PRAGMA busy_timeout = ${WAIT_FOR_LOCK_MS}`)

    const readTables = async () => {
        const tables = database
            .query<{ name: string }, []>("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .all()
        return new Map(
            tables.map(({ name }) => {
                const rows = database.query<Record<string, unknown>, []>(`SELECT * FROM "${name}"`).all()
                return [name, rows.map((row) => JSON.stringify(row))] as const
            }),
        )
    }

    /** Changes with every write of another connection. SQLite does not count statements. */
    const readActivity = async () => database.query<{ data_version: number }, []>('PRAGMA data_version').get()?.data_version ?? 0

    return { readTables, readActivity, areStatementsCounted: false, close: async () => database.close() }
}

/** Runs statements, creating the file if there is none. */
export const runSqlite = (path: string, statements: string[]) => {
    const database = new Database(path, { create: true })
    try {
        for (const statement of statements) database.run(statement)
    } finally {
        database.close()
    }
}
