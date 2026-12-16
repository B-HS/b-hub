import { createHash } from 'node:crypto'
import { existsSync } from 'node:fs'
import { readFile, writeFile } from 'node:fs/promises'
import { and, asc, eq, sql } from 'drizzle-orm'
import { mysqlSchema, varchar } from 'drizzle-orm/mysql-core'
import { z } from 'zod'
import { closeDb, getDb, type Database } from '../db'
import { posts } from '../db/schema'

const LOG_PREFIX = '[widen-post-description]'
const TABLE_NAME = 'posts'
const COLUMN_NAME = 'description'
const TARGET_TYPE = 'longtext'
const WIDENABLE_TYPES: readonly string[] = ['text', 'mediumtext']
const ALTER_STATEMENT = `ALTER TABLE ${TABLE_NAME} MODIFY ${COLUMN_NAME} ${TARGET_TYPE} NOT NULL`
const BACKUP_FILE_FLAG = '--backup-file'
const DRY_RUN_FLAG = '--dry-run'
const JSON_INDENT = 2
const HASH_ALGORITHM = 'sha256'
const MAX_REPORTED_MISMATCHES = 10

const informationSchemaColumns = mysqlSchema('information_schema').table('COLUMNS', {
    tableSchema: varchar('TABLE_SCHEMA', { length: 64 }).notNull(),
    tableName: varchar('TABLE_NAME', { length: 64 }).notNull(),
    columnName: varchar('COLUMN_NAME', { length: 64 }).notNull(),
    dataType: varchar('DATA_TYPE', { length: 64 }).notNull(),
})

const backupFileSchema = z.object({
    rowCount: z.number(),
    rows: z.array(z.object({ postId: z.number() }).loose()),
})

type DescriptionSnapshot = {
    postCount: number
    charLength: number
    byteLength: number
    hashes: Map<number, string>
}

type WidenOptions = { isDryRun: boolean; backupFile: string | null }

const hashText = (text: string) => createHash(HASH_ALGORITHM).update(text, 'utf8').digest('hex')

const takeSnapshot = (rows: { postId: number; description: string }[]): DescriptionSnapshot => ({
    postCount: rows.length,
    charLength: rows.reduce((sum, row) => sum + [...row.description].length, 0),
    byteLength: rows.reduce((sum, row) => sum + Buffer.byteLength(row.description, 'utf8'), 0),
    hashes: new Map(rows.map((row) => [row.postId, hashText(row.description)])),
})

const readSnapshot = async (db: Database) =>
    takeSnapshot(await db.select({ postId: posts.postId, description: posts.description }).from(posts).orderBy(asc(posts.postId)))

const readColumnType = async (db: Database) => {
    const [row] = await db
        .select({ dataType: informationSchemaColumns.dataType })
        .from(informationSchemaColumns)
        .where(
            and(
                eq(informationSchemaColumns.tableSchema, sql`database()`),
                eq(informationSchemaColumns.tableName, TABLE_NAME),
                eq(informationSchemaColumns.columnName, COLUMN_NAME),
            ),
        )
    if (!row) throw new Error(`${TABLE_NAME}.${COLUMN_NAME} 컬럼을 information_schema 에서 찾지 못했습니다`)
    return row.dataType.toLowerCase()
}

const writeBackupFile = async (db: Database, backupFile: string) => {
    const rows = await db.select().from(posts).orderBy(asc(posts.postId))
    const body = JSON.stringify({ table: TABLE_NAME, rowCount: rows.length, rows }, null, JSON_INDENT)

    await writeFile(backupFile, body, { encoding: 'utf8', flag: 'wx' })

    const written = backupFileSchema.parse(JSON.parse(await readFile(backupFile, 'utf8')))
    if (written.rowCount !== rows.length || written.rows.length !== rows.length) {
        throw new Error(`백업 파일의 행 수가 DB 와 다릅니다: DB ${rows.length}건, 파일 ${written.rows.length}건 (${backupFile})`)
    }

    return takeSnapshot(rows)
}

const findMismatches = (before: DescriptionSnapshot, after: DescriptionSnapshot) => {
    const mismatches: string[] = []
    if (before.postCount !== after.postCount) mismatches.push(`글 수 ${before.postCount} -> ${after.postCount}`)
    if (before.charLength !== after.charLength) mismatches.push(`본문 문자 수 합 ${before.charLength} -> ${after.charLength}`)
    if (before.byteLength !== after.byteLength) mismatches.push(`본문 바이트 수 합 ${before.byteLength} -> ${after.byteLength}`)

    const changedIds = [...before.hashes.keys(), ...after.hashes.keys()]
        .filter((postId, index, ids) => ids.indexOf(postId) === index)
        .filter((postId) => before.hashes.get(postId) !== after.hashes.get(postId))
    if (changedIds.length > 0) {
        mismatches.push(
            `본문 해시가 다른 글 ${changedIds.length}건: ${changedIds.slice(0, MAX_REPORTED_MISMATCHES).join(', ')}${changedIds.length > MAX_REPORTED_MISMATCHES ? ' ...' : ''}`,
        )
    }

    return mismatches
}

export const widenPostDescription = async (db: Database, { isDryRun, backupFile }: WidenOptions) => {
    if (!isDryRun && !backupFile) throw new Error(`${BACKUP_FILE_FLAG} <경로> 가 필요합니다`)

    const columnType = await readColumnType(db)
    if (columnType === TARGET_TYPE) return { status: 'already-wide' as const, columnType }
    if (!WIDENABLE_TYPES.includes(columnType))
        throw new Error(`${TABLE_NAME}.${COLUMN_NAME} 타입이 ${columnType} 입니다. text 나 mediumtext 만 넓힐 수 있습니다`)

    if (isDryRun || !backupFile) return { status: 'dry-run' as const, columnType, snapshot: await readSnapshot(db) }

    if (existsSync(backupFile)) throw new Error(`백업 파일이 이미 있어 덮어쓰지 않습니다: ${backupFile}`)
    const before = await writeBackupFile(db, backupFile)

    await db.execute(sql.raw(ALTER_STATEMENT))

    const columnTypeAfter = await readColumnType(db)
    const after = await readSnapshot(db)
    const mismatches = findMismatches(before, after)
    if (columnTypeAfter !== TARGET_TYPE) mismatches.push(`컬럼 타입 ${columnTypeAfter}`)

    return {
        status: mismatches.length > 0 ? ('mismatch' as const) : ('widened' as const),
        columnType,
        columnTypeAfter,
        before,
        after,
        mismatches,
        backupFile,
    }
}

const readBackupFileArgument = (argv: string[]) => {
    const flagIndex = argv.indexOf(BACKUP_FILE_FLAG)
    if (flagIndex === -1) return null
    return argv[flagIndex + 1] ?? null
}

const formatSnapshot = ({ postCount, charLength, byteLength }: DescriptionSnapshot) => `글 ${postCount}건, 본문 ${charLength}자 / ${byteLength}바이트`

const run = async () => {
    const isDryRun = process.argv.includes(DRY_RUN_FLAG)
    const result = await widenPostDescription(getDb(), { isDryRun, backupFile: readBackupFileArgument(process.argv) })

    if (result.status === 'already-wide') {
        console.log(`${LOG_PREFIX} 이미 넓혀져 있음: ${TABLE_NAME}.${COLUMN_NAME} = ${result.columnType}`)
    }
    if (result.status === 'dry-run') {
        console.log(`${LOG_PREFIX} 현재 타입: ${result.columnType}`)
        console.log(`${LOG_PREFIX} 현재 ${formatSnapshot(result.snapshot)}`)
        console.log(`${LOG_PREFIX} [DRY-RUN] 실행할 문장: ${ALTER_STATEMENT}`)
        console.log(`${LOG_PREFIX} [DRY-RUN] 아무것도 바꾸지 않았습니다`)
    }
    if (result.status === 'widened' || result.status === 'mismatch') {
        console.log(`${LOG_PREFIX} 백업 파일: ${result.backupFile}`)
        console.log(`${LOG_PREFIX} 변경 전 타입 ${result.columnType}, ${formatSnapshot(result.before)}`)
        console.log(`${LOG_PREFIX} 변경 후 타입 ${result.columnTypeAfter}, ${formatSnapshot(result.after)}`)
    }
    if (result.status === 'widened') console.log(`${LOG_PREFIX} 완료: 글 수 · 길이 합 · 행별 해시 ${result.before.postCount}건이 변경 전과 같습니다`)
    if (result.status === 'mismatch') {
        result.mismatches.forEach((mismatch) => console.error(`${LOG_PREFIX} 불일치: ${mismatch}`))
        console.error(`${LOG_PREFIX} 검증 실패. 백업 파일: ${result.backupFile}`)
        process.exitCode = 1
    }
    await closeDb()
}

if (import.meta.main) {
    run().catch(async (error) => {
        console.error(error)
        await closeDb()
        process.exit(1)
    })
}
