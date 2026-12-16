import { afterEach, beforeEach, describe, expect, test } from 'bun:test'
import { createHash } from 'node:crypto'
import { existsSync } from 'node:fs'
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { getTableColumns } from 'drizzle-orm'
import { drizzle } from 'drizzle-orm/mysql-proxy'
import * as schema from '../../db/schema'
import type { Database } from '../../db'
import { widenPostDescription } from '../../scripts/widen-post-description'

type RecordedQuery = { sql: string; params: unknown[] }
type FakePost = { postId: number; description: string }
type FakeDbOptions = { initialType: string; posts: FakePost[]; corruptAfterAlter?: boolean }

const ALTER_SQL = 'ALTER TABLE posts MODIFY description longtext NOT NULL'
const DATETIME_VALUE = '2026-12-16 10:00:00'
const POSTS_COLUMN_NAMES = Object.keys(getTableColumns(schema.posts))
const POSTS = [
    { postId: 1, description: 'hello' },
    { postId: 2, description: '한글 본문 😀' },
]

const sha256 = (text: string) => createHash('sha256').update(text, 'utf8').digest('hex')

const toFullRow = ({ postId, description }: FakePost) => {
    const values: Record<string, unknown> = {
        postId,
        categoryId: null,
        title: `title ${postId}`,
        description,
        updatedAt: DATETIME_VALUE,
        createdAt: DATETIME_VALUE,
        publishedAt: null,
        revision: 0,
        views: 0,
        isPublished: 1,
        isHide: 0,
        isNotice: 0,
        isComment: 1,
    }
    return POSTS_COLUMN_NAMES.map((name) => values[name])
}

const createFakeDb = ({ initialType, posts, corruptAfterAlter = false }: FakeDbOptions) => {
    const queries: RecordedQuery[] = []
    const state = { type: initialType, posts }
    const db = drizzle(
        async (sqlText, params) => {
            queries.push({ sql: sqlText, params })
            if (sqlText.startsWith('ALTER TABLE')) {
                state.type = 'longtext'
                if (corruptAfterAlter) state.posts = state.posts.map((post) => ({ ...post, description: post.description.slice(0, -1) }))
                return { rows: [{ affectedRows: 0, insertId: 0 }] }
            }
            if (sqlText.includes('`information_schema`')) return { rows: [[state.type]] }
            if (sqlText.startsWith('select `postId`, `description` from')) return { rows: state.posts.map((post) => [post.postId, post.description]) }
            return { rows: state.posts.map(toFullRow) }
        },
        { schema, mode: 'default' },
    ) as unknown as Database

    return { db, queries, state }
}

const isAlter = (query: RecordedQuery) => query.sql.startsWith('ALTER')

describe('widenPostDescription', () => {
    let directory = ''
    let backupFile = ''

    beforeEach(async () => {
        directory = await mkdtemp(join(tmpdir(), 'widen-post-description-'))
        backupFile = join(directory, 'backup.json')
    })

    afterEach(async () => {
        await rm(directory, { recursive: true, force: true })
    })

    test('이미 longtext 면 ALTER 도 백업도 하지 않고 끝난다', async () => {
        const { db, queries } = createFakeDb({ initialType: 'longtext', posts: POSTS })

        const result = await widenPostDescription(db, { isDryRun: false, backupFile })

        expect(result.status).toBe('already-wide')
        expect(queries.filter(isAlter)).toHaveLength(0)
        expect(queries).toHaveLength(1)
        expect(existsSync(backupFile)).toBe(false)
    })

    test('--backup-file 이 없으면 DB 에 닿기 전에 거부한다', async () => {
        const { db, queries } = createFakeDb({ initialType: 'text', posts: POSTS })

        await expect(widenPostDescription(db, { isDryRun: false, backupFile: null })).rejects.toThrow('--backup-file')

        expect(queries).toHaveLength(0)
    })

    test('백업 파일이 이미 있으면 덮어쓰지 않고 ALTER 하지 않는다', async () => {
        await writeFile(backupFile, 'keep me')
        const { db, queries } = createFakeDb({ initialType: 'text', posts: POSTS })

        await expect(widenPostDescription(db, { isDryRun: false, backupFile })).rejects.toThrow('이미 있어')

        expect(await readFile(backupFile, 'utf8')).toBe('keep me')
        expect(queries.filter(isAlter)).toHaveLength(0)
    })

    test('text 가 아닌 타입이면 ALTER 하지 않는다', async () => {
        const { db, queries } = createFakeDb({ initialType: 'varchar', posts: POSTS })

        await expect(widenPostDescription(db, { isDryRun: false, backupFile })).rejects.toThrow('varchar')

        expect(queries.filter(isAlter)).toHaveLength(0)
    })

    test('백업을 쓰고 확인한 뒤 ALTER 하고 변경 전후가 같으면 widened 로 끝난다', async () => {
        const { db, queries, state } = createFakeDb({ initialType: 'text', posts: POSTS })

        const result = await widenPostDescription(db, { isDryRun: false, backupFile })

        expect(result.status).toBe('widened')
        expect(state.type).toBe('longtext')
        expect(queries.filter(isAlter).map((query) => query.sql)).toEqual([ALTER_SQL])
        expect(queries.findIndex(isAlter)).toBeGreaterThan(0)
        expect(queries.slice(0, queries.findIndex(isAlter)).some((query) => query.sql.includes('`posts`'))).toBe(true)

        const backup = JSON.parse(await readFile(backupFile, 'utf8'))
        expect(backup.table).toBe('posts')
        expect(backup.rowCount).toBe(2)
        expect(backup.rows.map((row: FakePost) => row.description)).toEqual(['hello', '한글 본문 😀'])

        if (result.status !== 'widened') return
        expect(result.before.postCount).toBe(2)
        expect(result.before.charLength).toBe(5 + 7)
        expect(result.before.byteLength).toBe(5 + Buffer.byteLength('한글 본문 😀', 'utf8'))
        expect(result.before.hashes.get(1)).toBe(sha256('hello'))
        expect(result.after.hashes).toEqual(result.before.hashes)
    })

    test('변경 뒤 해시가 다르면 mismatch 로 끝나고 백업 경로를 돌려준다', async () => {
        const { db } = createFakeDb({ initialType: 'text', posts: POSTS, corruptAfterAlter: true })

        const result = await widenPostDescription(db, { isDryRun: false, backupFile })

        expect(result.status).toBe('mismatch')
        if (result.status !== 'mismatch') return
        expect(result.backupFile).toBe(backupFile)
        expect(result.mismatches.some((mismatch) => mismatch.includes('해시'))).toBe(true)
        expect(result.mismatches.some((mismatch) => mismatch.includes('문자 수'))).toBe(true)
    })

    test('--dry-run 은 타입과 글 수 · 길이 합만 읽고 쓰지 않는다', async () => {
        const { db, queries } = createFakeDb({ initialType: 'text', posts: POSTS })

        const result = await widenPostDescription(db, { isDryRun: true, backupFile: null })

        expect(result.status).toBe('dry-run')
        if (result.status !== 'dry-run') return
        expect(result.columnType).toBe('text')
        expect(result.snapshot.postCount).toBe(2)
        expect(queries.every((query) => query.sql.startsWith('select'))).toBe(true)
        expect(existsSync(backupFile)).toBe(false)
    })

    test('--dry-run 이어도 이미 longtext 면 이미 넓혀져 있음으로 끝난다', async () => {
        const { db } = createFakeDb({ initialType: 'longtext', posts: POSTS })

        const result = await widenPostDescription(db, { isDryRun: true, backupFile: null })

        expect(result.status).toBe('already-wide')
    })
})
