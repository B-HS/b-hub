import { describe, expect, test } from 'bun:test'
import type { SQL } from 'drizzle-orm'
import { MySqlDialect } from 'drizzle-orm/mysql-core'
import { createAdminDb } from '../../../page/admin/db'
import * as s from '../../../db/schema'
import type { Database } from '../../../db'

type Row = Record<string, unknown>
type Write = { kind: 'update' | 'delete' | 'insert'; table: unknown; payload?: Row | Row[] }

const NOW = new Date('2026-12-16T03:00:00.000Z')
const PAST = new Date('2026-12-01T00:00:00.000Z')
const FUTURE = new Date('2026-12-25T00:00:00.000Z')
const POST_ID = 7
const MISSING_POST_ID = 999
const PAGE_PARAMS = { page: 1, size: 20 }

const dialect = new MySqlDialect()
const renderSql = (value: unknown) => dialect.sqlToQuery(value as SQL).sql
const paramsOf = (value: unknown) => dialect.sqlToQuery(value as SQL).params

const createPost = (overrides: Row = {}) => ({
    postId: POST_ID,
    title: '제목',
    description: '본문',
    categoryId: 1,
    isPublished: false,
    isHide: false,
    isNotice: false,
    isComment: true,
    publishedAt: null,
    revision: 3,
    ...overrides,
})

const createDraft = (overrides: Row = {}) => ({
    postId: POST_ID,
    title: '작업본 제목',
    description: '작업본 본문',
    categoryId: 2,
    tagIds: [10, 11],
    isNotice: true,
    isHide: true,
    isComment: false,
    revision: 4,
    baseRevision: 3,
    ...overrides,
})

const createPublishDb = ({ post, draft, tags = [] }: { post?: Row; draft?: Row; tags?: Row[] }) => {
    const writes: Write[] = []
    const createSelect = () => ({
        from: (table: unknown) => {
            const rows = table === s.posts ? [post] : table === s.postDrafts ? [draft] : table === s.tags ? tags : []
            const query: Record<string, unknown> = {
                then: (resolve: (value: unknown[]) => unknown) => Promise.resolve(rows.filter(Boolean)).then(resolve),
            }
            for (const method of ['where', 'limit', 'for']) query[method] = () => query
            return query
        },
    })
    const tx = {
        select: createSelect,
        update: (table: unknown) => ({
            set: (payload: Row) => ({
                where: () => {
                    writes.push({ kind: 'update', table, payload })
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
            values: (payload: Row[]) => {
                writes.push({ kind: 'insert', table, payload })
                return Promise.resolve()
            },
        }),
    }
    const db = { transaction: (callback: (value: typeof tx) => Promise<unknown>) => callback(tx) } as unknown as Database
    return { db, writes, adminDb: createAdminDb(db, undefined, () => NOW) }
}

const postUpdateOf = (writes: Write[]) => writes.find((write) => write.kind === 'update' && write.table === s.posts)?.payload as Row

describe('togglePostFlag(isPublished) 발행 토글', () => {
    test('초안을 발행하면 published_at 을 now 로 채우고 revision 을 올리며 내용을 쓰지 않으므로 updated_at 은 그대로다', async () => {
        const { adminDb, writes } = createPublishDb({ post: createPost() })
        const result = await adminDb.togglePostFlag(POST_ID, 'isPublished')
        expect(result).toEqual({ success: true })
        const set = postUpdateOf(writes)
        expect(set.isPublished).toBe(true)
        expect(set.publishedAt).toEqual(NOW)
        expect(Object.keys(set)).not.toContain('updatedAt')
        expect(renderSql(set.revision)).toBe('`posts`.`revision` + 1')
        expect(writes.some((write) => write.table === s.postDrafts)).toBe(false)
    })

    test('예전에 공개된 적 있는 초안은 기존 published_at 을 보존한 채 다시 발행된다', async () => {
        const { adminDb, writes } = createPublishDb({ post: createPost({ publishedAt: PAST }) })
        await adminDb.togglePostFlag(POST_ID, 'isPublished')
        expect(postUpdateOf(writes).publishedAt).toEqual(PAST)
    })

    test('작업본이 없는 발행 글을 취소하면 published_at 을 보존하고 초안으로 돌리며 updated_at 은 그대로다', async () => {
        const { adminDb, writes } = createPublishDb({ post: createPost({ isPublished: true, publishedAt: PAST }) })
        const result = await adminDb.togglePostFlag(POST_ID, 'isPublished')
        expect(result).toEqual({ success: true })
        const set = postUpdateOf(writes)
        expect(set.isPublished).toBe(false)
        expect(set.publishedAt).toEqual(PAST)
        expect(Object.keys(set)).not.toContain('updatedAt')
        expect(renderSql(set.revision)).toBe('`posts`.`revision` + 1')
    })

    test('예약 글을 취소하면 미래 published_at 을 비운다', async () => {
        const { adminDb, writes } = createPublishDb({ post: createPost({ isPublished: true, publishedAt: FUTURE }) })
        await adminDb.togglePostFlag(POST_ID, 'isPublished')
        const set = postUpdateOf(writes)
        expect(set.isPublished).toBe(false)
        expect(set.publishedAt).toBeNull()
    })

    test('작업본이 있는 발행 글을 취소하면 작업본 내용을 본행에 합치고(updated_at = now) 작업본을 지운다', async () => {
        const { adminDb, writes } = createPublishDb({
            post: createPost({ isPublished: true, publishedAt: PAST }),
            draft: createDraft(),
            tags: [{ tagId: 10 }],
        })
        await adminDb.togglePostFlag(POST_ID, 'isPublished')
        const set = postUpdateOf(writes)
        expect(set).toMatchObject({ title: '작업본 제목', description: '작업본 본문', categoryId: 2, isPublished: false, updatedAt: NOW })
        expect(Object.keys(set)).not.toContain('isHide')
        expect(Object.keys(set)).not.toContain('isNotice')
        expect(Object.keys(set)).not.toContain('isComment')
        expect(writes.find((write) => write.kind === 'insert' && write.table === s.postTags)?.payload).toEqual([{ postId: POST_ID, tagId: 10 }])
        expect(writes.some((write) => write.kind === 'delete' && write.table === s.postTags)).toBe(true)
        expect(writes.some((write) => write.kind === 'delete' && write.table === s.postDrafts)).toBe(true)
    })

    test('작업본이 없으면 태그와 작업본 테이블을 건드리지 않는다', async () => {
        const { adminDb, writes } = createPublishDb({ post: createPost({ isPublished: true, publishedAt: PAST }) })
        await adminDb.togglePostFlag(POST_ID, 'isPublished')
        expect(writes.map((write) => write.table)).toEqual([s.posts])
    })

    test('작업본의 태그 목록이 비어 있으면 본행 태그를 모두 지운다', async () => {
        const { adminDb, writes } = createPublishDb({
            post: createPost({ isPublished: true, publishedAt: PAST }),
            draft: createDraft({ tagIds: [] }),
        })
        await adminDb.togglePostFlag(POST_ID, 'isPublished')
        expect(writes.some((write) => write.kind === 'delete' && write.table === s.postTags)).toBe(true)
        expect(writes.some((write) => write.kind === 'insert')).toBe(false)
    })

    test('카테고리가 없는 초안은 발행하지 않는다', async () => {
        const { adminDb, writes } = createPublishDb({ post: createPost({ categoryId: null }) })
        const result = await adminDb.togglePostFlag(POST_ID, 'isPublished')
        expect(result).toEqual({ success: false, reason: 'validation' })
        expect(writes).toEqual([])
    })

    test('제목이나 본문이 비어 있는 초안은 발행하지 않는다', async () => {
        for (const overrides of [{ title: '   ' }, { description: '' }]) {
            const { adminDb, writes } = createPublishDb({ post: createPost(overrides) })
            expect(await adminDb.togglePostFlag(POST_ID, 'isPublished')).toEqual({ success: false, reason: 'validation' })
            expect(writes).toEqual([])
        }
    })

    test('존재하지 않는 글은 not_found 이고 아무것도 쓰지 않는다', async () => {
        const { adminDb, writes } = createPublishDb({})
        expect(await adminDb.togglePostFlag(MISSING_POST_ID, 'isPublished')).toEqual({ success: false, reason: 'not_found' })
        expect(writes).toEqual([])
    })
})

const createListDb = (rows: Row[]) => {
    const wheres: unknown[] = []
    const db = {
        select: (fields?: Record<string, unknown>) => {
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
    return { db, wheres }
}

const createListRow = (overrides: Row = {}) => ({
    postId: 1,
    title: 't',
    isPublished: true,
    isHide: false,
    publishedAt: PAST,
    revision: 2,
    draftRevision: null,
    ...overrides,
})

describe('listPosts 상태 열', () => {
    test('저장된 값이 아니라 now 기준으로 상태를 계산하고 작업본 여부를 붙인다', async () => {
        const { db } = createListDb([
            createListRow({ postId: 1, isPublished: false, publishedAt: null }),
            createListRow({ postId: 2, publishedAt: FUTURE }),
            createListRow({ postId: 3, publishedAt: NOW }),
            createListRow({ postId: 4, publishedAt: PAST, draftRevision: 5 }),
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

type SiteToolRow = { id: number; sortOrder: number }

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

const TOOL_INPUT = { slug: 'drive', label: 'Drive', href: 'https://drive.example.com', icon: 'cloud' } as const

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
