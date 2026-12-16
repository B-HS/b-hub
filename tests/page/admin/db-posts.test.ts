import { describe, expect, test } from 'bun:test'
import type { SQL } from 'drizzle-orm'
import { MySqlDialect } from 'drizzle-orm/mysql-core'
import { createAdminDb } from '../../../page/admin/db'
import { createRevisingCondition } from '../../../lib/post-visibility'
import * as s from '../../../db/schema'
import type { Database } from '../../../db'

type Row = Record<string, unknown>
type Write = { kind: 'update' | 'delete' | 'insert'; table: unknown; payload?: Row | Row[] }

const NOW = new Date('2026-12-16T03:00:00.000Z')
const PAST = new Date('2026-12-01T00:00:00.000Z')
const FUTURE = new Date('2026-12-25T00:00:00.000Z')
const PAGE_PARAMS = { page: 1, size: 20 }

const dialect = new MySqlDialect()
const renderSql = (value: unknown) => dialect.sqlToQuery(value as SQL).sql
const paramsOf = (value: unknown) => dialect.sqlToQuery(value as SQL).params

const createListDb = (rows: Row[]) => {
    const wheres: unknown[] = []
    const selections: Record<string, unknown>[] = []
    const db = {
        select: (fields?: Record<string, unknown>) => {
            if (fields) selections.push(fields)
            const isCount = fields !== undefined && Object.keys(fields).join() === 'c'
            const result = isCount ? [{ c: rows.length }] : rows
            const query: Record<string, unknown> = {
                then: (resolve: (value: unknown[]) => unknown) => Promise.resolve(result).then(resolve),
                where: (condition: unknown) => {
                    wheres.push(condition)
                    return query
                },
            }
            for (const method of ['from', 'leftJoin', 'orderBy', 'limit', 'offset']) query[method] = () => query
            return query
        },
    } as unknown as Database
    return { db, wheres, selections }
}

const createListRow = (overrides: Row = {}) => ({
    postId: 1,
    title: 't',
    isPublished: true,
    isHide: false,
    publishedAt: PAST,
    revision: 2,
    draftRevision: null,
    hasDraft: false,
    ...overrides,
})

describe('listPosts 상태 열', () => {
    test('저장된 값이 아니라 now 기준으로 상태를 계산하고 작업본 여부를 붙인다', async () => {
        const { db } = createListDb([
            createListRow({ postId: 1, isPublished: false, publishedAt: null }),
            createListRow({ postId: 2, publishedAt: FUTURE }),
            createListRow({ postId: 3, publishedAt: NOW }),
            createListRow({ postId: 4, publishedAt: PAST, draftRevision: 5, hasDraft: true }),
            createListRow({ postId: 5, isHide: true, publishedAt: PAST }),
        ])
        const { rows } = await createAdminDb(db, undefined, () => NOW).listPosts(PAGE_PARAMS)
        expect(rows.map((row) => [row.postId, row.status, row.hasDraft])).toEqual([
            [1, 'draft', false],
            [2, 'scheduled', false],
            [3, 'published', false],
            [4, 'published', true],
            [5, 'published', false],
        ])
    })

    test('작업본 여부는 lib 의 revising 조건(post_drafts EXISTS)으로 고른다', async () => {
        const { db, selections } = createListDb([])
        await createAdminDb(db, undefined, () => NOW).listPosts(PAGE_PARAMS)
        const listSelection = selections.find((fields) => 'hasDraft' in fields)!
        expect(renderSql(listSelection.hasDraft)).toBe(renderSql(createRevisingCondition()))
    })

    test('발행 상태이고 published_at 이 NULL 이면 예약으로 판정한다', async () => {
        const { db } = createListDb([createListRow({ publishedAt: null })])
        const { rows } = await createAdminDb(db, undefined, () => NOW).listPosts(PAGE_PARAMS)
        expect(rows[0].status).toBe('scheduled')
    })
})

describe('listPosts status 필터', () => {
    const whereSqlOf = async (status: Parameters<ReturnType<typeof createAdminDb>['listPosts']>[0]['status']) => {
        const { db, wheres } = createListDb([])
        await createAdminDb(db, undefined, () => NOW).listPosts({ ...PAGE_PARAMS, status })
        return wheres.filter((where) => where !== undefined).map((where) => ({ sql: renderSql(where), params: paramsOf(where) }))
    }

    test('상태를 주지 않으면 where 가 없다', async () => {
        expect(await whereSqlOf(undefined)).toEqual([])
    })

    test('예약은 published_at > now 를 count 와 목록 양쪽에 건다', async () => {
        const [count, list] = await whereSqlOf('scheduled')
        expect(count.sql).toContain('`posts`.`published_at` >')
        expect(count.params).toContain('2026-12-16 03:00:00.000')
        expect(list).toEqual(count)
    })

    test('공개는 published_at <= now, 초안은 isPublished = false, 숨김은 isHide = true 를 건다', async () => {
        const [published] = await whereSqlOf('published')
        expect(published.sql).toContain('`posts`.`published_at` <=')
        const [draft] = await whereSqlOf('draft')
        expect(draft.sql).toContain('`posts`.`isPublished` = ?')
        expect(draft.params).toEqual([false])
        const [hidden] = await whereSqlOf('hidden')
        expect(hidden.sql).toContain('`posts`.`isHide` = ?')
    })

    test('작업본은 post_drafts 존재 여부로 거른다', async () => {
        const [revising] = await whereSqlOf('revising')
        expect(revising.sql).toContain('exists')
        expect(revising.sql).toContain('`post_drafts`')
    })
})

type SiteToolRow = { id: number; section?: string; sortOrder: number }

const createToolDb = ({
    tools = [],
    slugTaken = false,
    maxSortOrder = null,
}: {
    tools?: SiteToolRow[]
    slugTaken?: boolean
    maxSortOrder?: number | null
}) => {
    const writes: Write[] = []
    const createSelect = (fields?: Record<string, unknown>) => {
        const keys = fields ? Object.keys(fields).join() : ''
        const rows = keys === 'maxSortOrder' ? [{ maxSortOrder }] : keys === 'id' ? (slugTaken ? [{ id: 1 }] : []) : tools
        const query: Record<string, unknown> = { then: (resolve: (value: unknown[]) => unknown) => Promise.resolve(rows).then(resolve) }
        for (const method of ['from', 'where', 'orderBy', 'limit', 'for']) query[method] = () => query
        return query
    }
    const executor = {
        select: createSelect,
        update: (table: unknown) => ({
            set: (payload: Row) => ({
                where: (condition: unknown) => {
                    writes.push({ kind: 'update', table, payload: { ...payload, where: paramsOf(condition) } })
                    return Promise.resolve()
                },
            }),
        }),
        delete: (table: unknown) => ({
            where: () => {
                writes.push({ kind: 'delete', table })
                return Promise.resolve()
            },
        }),
        insert: (table: unknown) => ({
            values: (payload: Row) => {
                writes.push({ kind: 'insert', table, payload })
                return Promise.resolve()
            },
        }),
        transaction: (callback: (value: typeof executor) => Promise<unknown>) => callback(executor),
    }
    return { writes, adminDb: createAdminDb(executor as unknown as Database, undefined, () => NOW) }
}

const TOOL_INPUT = { slug: 'drive', section: 'tools', label: 'Drive', href: 'https://drive.example.com', icon: 'cloud' } as const

describe('site_tools 관리 메서드', () => {
    test('insertSiteTool 은 맨 뒤 sort_order 로 넣는다', async () => {
        const { adminDb, writes } = createToolDb({ maxSortOrder: 70 })
        expect(await adminDb.insertSiteTool(TOOL_INPUT)).toEqual({ success: true })
        expect(writes[0].payload).toMatchObject({ ...TOOL_INPUT, sortOrder: 80, createdAt: NOW, updatedAt: NOW })
    })

    test('insertSiteTool 은 slug 가 이미 있으면 conflict 이고 넣지 않는다', async () => {
        const { adminDb, writes } = createToolDb({ slugTaken: true })
        expect(await adminDb.insertSiteTool(TOOL_INPUT)).toEqual({ success: false, reason: 'conflict' })
        expect(writes).toEqual([])
    })

    test('updateSiteTool 은 다른 행이 slug 를 쓰면 conflict 이다', async () => {
        const { adminDb, writes } = createToolDb({ slugTaken: true })
        expect(await adminDb.updateSiteTool(2, TOOL_INPUT)).toEqual({ success: false, reason: 'conflict' })
        expect(writes).toEqual([])
    })

    test('moveSiteTool 위로는 앞 행과 자리를 바꾸고 sort_order 를 10 단위로 다시 매긴다', async () => {
        const { adminDb, writes } = createToolDb({
            tools: [
                { id: 1, sortOrder: 0 },
                { id: 2, sortOrder: 0 },
                { id: 3, sortOrder: 0 },
            ],
        })
        await adminDb.moveSiteTool(3, 'up')
        expect(writes.map((write) => [(write.payload as Row).where, (write.payload as Row).sortOrder])).toEqual([
            [[1], 10],
            [[3], 20],
            [[2], 30],
        ])
    })

    test('moveSiteTool 은 이미 맨 위나 맨 아래면 아무것도 쓰지 않는다', async () => {
        const tools = [
            { id: 1, sortOrder: 10 },
            { id: 2, sortOrder: 20 },
        ]
        const { adminDb, writes } = createToolDb({ tools })
        await adminDb.moveSiteTool(1, 'up')
        await adminDb.moveSiteTool(2, 'down')
        await adminDb.moveSiteTool(99, 'down')
        expect(writes).toEqual([])
    })

    test('moveSiteTool 은 같은 section 안에서만 자리를 바꾼다', async () => {
        const { adminDb, writes } = createToolDb({
            tools: [
                { id: 1, section: 'about', sortOrder: 10 },
                { id: 2, section: 'tools', sortOrder: 10 },
                { id: 3, section: 'about', sortOrder: 20 },
                { id: 4, section: 'tools', sortOrder: 20 },
            ],
        })
        await adminDb.moveSiteTool(2, 'up')
        expect(writes).toEqual([])
        await adminDb.moveSiteTool(3, 'up')
        expect(writes.map((write) => [(write.payload as Row).where, (write.payload as Row).sortOrder])).toEqual([
            [[3], 10],
            [[1], 20],
        ])
    })

    test('moveSiteTool 아래로는 이미 정렬된 값 중 바뀌는 두 행만 갱신한다', async () => {
        const { adminDb, writes } = createToolDb({
            tools: [
                { id: 1, sortOrder: 10 },
                { id: 2, sortOrder: 20 },
                { id: 3, sortOrder: 30 },
            ],
        })
        await adminDb.moveSiteTool(1, 'down')
        expect(writes.map((write) => [(write.payload as Row).where, (write.payload as Row).sortOrder])).toEqual([
            [[2], 10],
            [[1], 20],
        ])
    })
})
