import { S3Client } from '@aws-sdk/client-s3'
import { and, asc, count, desc, eq, inArray, isNull, sql } from 'drizzle-orm'
import { int, mysqlSchema, varchar } from 'drizzle-orm/mysql-core'
import { drizzle } from 'drizzle-orm/mysql2'
import mysql, { type FieldPacket, type QueryResult } from 'mysql2/promise'
import sharp from 'sharp'
import { z } from 'zod'
import { composeBlog } from '../../compose/blog'
import type { Database } from '../../db/index'
import * as schema from '../../db/schema'
import { categoryResponseSchema } from '../../dto/blog/category'
import { commentResponseSchema } from '../../dto/blog/comment'
import { messageResponseSchema } from '../../dto/blog/message'
import { postFeedQuerySchema, postListQuerySchema, postResponseSchema } from '../../dto/blog/post'
import { siteToolResponseSchema } from '../../dto/blog/tool'
import { getEnv } from '../../lib/env'
import { extractMarkdownImageUrls, toR2Key } from '../../lib/markdown-images'
import { POST_LIST_STATUSES, type PostListStatus } from '../../lib/post-visibility'
import { createImageProcessor } from '../../service/shared/image-processor'
import { createStorageService } from '../../service/shared/storage'

const LOG_PREFIX = '[check-blog-read-paths]'
const JSON_INDENT = 2
const POOL_CONNECTION_LIMIT = 1
const READ_ONLY_SESSION_STATEMENT = 'SET SESSION TRANSACTION READ ONLY'
const READ_ONLY_PROBE_STATEMENT = 'SELECT @@SESSION.transaction_read_only AS readOnly'
const READ_ONLY_FLAG_ON = 1
const BLOCKED_DB_METHODS: readonly string[] = ['insert', 'update', 'delete', 'transaction', 'execute']
const SELECT_STATEMENT_PATTERN = /^select\s/i
const DEFAULT_CDN_DOMAIN = 'https://blogimg.gumyo.net'
const DEFAULT_R2_BUCKET = 'blog-cloud'
const PUBLIC_INDEX_NAME = 'idx_posts_public_published'
const PUBLIC_INDEX_COLUMNS = ['isPublished', 'isHide', 'published_at']
const PRIMARY_SELECT_TYPES: readonly string[] = ['PRIMARY', 'SIMPLE']
const NON_PUBLIC_STATUSES: readonly PostListStatus[] = ['draft', 'scheduled', 'hidden']
const FULL_SCAN_TYPE = 'ALL'
const EXPLAIN_STATEMENT_PREFIX = 'EXPLAIN '
const EXPLAIN_TRADITIONAL_STATEMENT_PREFIX = 'EXPLAIN FORMAT=TRADITIONAL '
const SINGLE_COLUMN_PLAN_FIELD_COUNT = 1
const LIST_LIMIT = 100
const MESSAGE_PAGE = 1
const MESSAGE_PAGE_SIZE = 50
const SAMPLE_SIZE = 5
const ISSUE_LIMIT = 5
const KEYWORD_MIN_LENGTH = 2
const TAG_SAMPLE_SIZE = 2
const STATEMENT_PREVIEW_LENGTH = 160
const REVISION_PATTERN = /^\d+\.\d+$/
const HIDDEN_COMMENT_TEXT = ''
const POST_ID_FLAG = '--post-id'
const USER_ID_FLAG = '--user-id'
const KEYWORD_FLAG = '--keyword'

const postSummarySchema = z.strictObject(postResponseSchema.omit({ description: true }).shape)
const createListResultSchema = <T extends z.ZodType>(item: T) =>
    z.object({ data: z.array(item), total: z.number().int().nonnegative(), page: z.number(), limit: z.number() })
const summaryListSchema = createListResultSchema(postSummarySchema)
const fullListSchema = createListResultSchema(postResponseSchema)
const adjacentPostSchema = z
    .object({
        postId: z.number(),
        title: z.string(),
        categoryId: z.number().nullable(),
        categoryName: z.string().nullable(),
        publishedAt: z.string(),
    })
    .nullable()
const postDetailSchema = postResponseSchema.extend({ images: z.array(z.object({ url: z.string(), width: z.number(), height: z.number() })) })
const postDetailResultSchema = z.object({ post: postDetailSchema, prev: adjacentPostSchema, next: adjacentPostSchema })
const editorStateSchema = z.object({
    post: postDetailSchema,
    draft: z
        .object({
            title: z.string(),
            description: z.string(),
            categoryId: z.number().nullable(),
            tagIds: z.array(z.number()),
            isNotice: z.boolean(),
            isHide: z.boolean(),
            isComment: z.boolean(),
            savedAt: z.string(),
            revision: z.number(),
            baseRevision: z.number(),
            isStale: z.boolean(),
        })
        .nullable(),
    revision: z.string().regex(REVISION_PATTERN),
})
const feedItemSchema = z.object({
    postId: z.number(),
    title: z.string(),
    excerpt: z.string(),
    categoryId: z.number().nullable(),
    categoryName: z.string().nullable(),
    tags: z.array(z.object({ tagId: z.number(), tag: z.string() })),
    updatedAt: z.string(),
    publishedAt: z.string(),
})
const statusCountsSchema = z.object({
    published: z.number().int().nonnegative(),
    scheduled: z.number().int().nonnegative(),
    draft: z.number().int().nonnegative(),
    hidden: z.number().int().nonnegative(),
    revising: z.number().int().nonnegative(),
})
const categoryWithCountSchema = categoryResponseSchema.extend({ postCount: z.number().int().nonnegative() })
const tagWithCountSchema = z.object({ tagId: z.number(), tag: z.string(), postCount: z.number().int().nonnegative() })
const messageListSchema = z.object({
    content: z.array(messageResponseSchema),
    totalElements: z.number().int().nonnegative(),
    totalPages: z.number().int().nonnegative(),
    prev: z.number().nullable(),
    next: z.number().nullable(),
})
const explainRowSchema = z
    .object({
        select_type: z.string(),
        table: z.string().nullable(),
        type: z.string().nullable(),
        possible_keys: z.string().nullable(),
        key: z.string().nullable(),
        rows: z.union([z.number(), z.string()]).nullable(),
        Extra: z.string().nullable(),
    })
    .loose()
const explainValueSchema = z.union([z.string(), z.number(), z.null()])
const explainRawRowsSchema = z.array(z.union([z.array(explainValueSchema), z.record(z.string(), explainValueSchema)]))
const readOnlyProbeSchema = z.array(z.object({ readOnly: z.coerce.number() }))
const checkOptionsSchema = z.object({
    postId: z.coerce.number().int().positive().optional(),
    userId: z.string().min(1).optional(),
    keyword: z.string().trim().min(1).optional(),
})

const informationSchemaStatistics = mysqlSchema('information_schema').table('STATISTICS', {
    tableSchema: varchar('TABLE_SCHEMA', { length: 64 }).notNull(),
    tableName: varchar('TABLE_NAME', { length: 64 }).notNull(),
    indexName: varchar('INDEX_NAME', { length: 64 }).notNull(),
    seqInIndex: int('SEQ_IN_INDEX').notNull(),
    columnName: varchar('COLUMN_NAME', { length: 64 }),
})

type JsonValue = string | number | boolean | null | JsonValue[] | { [key: string]: JsonValue }
type CheckStatus = 'ok' | 'warn' | 'fail' | 'skip'
type CheckResult = { name: string; status: CheckStatus; detail: Record<string, JsonValue> }
type RecordedQuery = { sql: string; params: unknown[] }
type ExplainRow = z.infer<typeof explainRowSchema>
type ExplainRawRow = z.infer<typeof explainRawRowsSchema>[number]
type ExplainQueryResult = [QueryResult, FieldPacket[]]
type ExplainPool = { query: (options: { sql: string; values: unknown[]; rowsAsArray: boolean }) => Promise<ExplainQueryResult> }
type PostSummary = z.infer<typeof postSummarySchema>
type PostFull = z.infer<typeof postResponseSchema>
type PostListQueryInput = z.input<typeof postListQuerySchema>
type Blog = ReturnType<typeof composeBlog>
type CheckOptions = z.infer<typeof checkOptionsSchema>
type QueryRecorder = ReturnType<typeof createQueryRecorder>
type Report = ReturnType<typeof createReport>

export type BlogReadPathCheckDeps = {
    blog: Blog
    db: Database
    recorder: QueryRecorder
    explain: (query: RecordedQuery) => Promise<ExplainQueryResult>
    imagePublicBaseUrl: string
    isSessionReadOnly: boolean
    options: CheckOptions
}

type SectionContext = BlogReadPathCheckDeps & { report: Report }

export const createQueryRecorder = () => {
    const queries: RecordedQuery[] = []
    const logger = {
        logQuery: (query: string, params: unknown[]) => {
            queries.push({ sql: query, params })
        },
    }
    return { queries, logger }
}

export const isSelectStatement = (statement: string) => SELECT_STATEMENT_PATTERN.test(statement.trimStart())

export const createReadOnlyDb = (db: Database) =>
    new Proxy(db, {
        get: (target, property, receiver) => {
            if (typeof property === 'string' && BLOCKED_DB_METHODS.includes(property)) {
                throw new Error(`${LOG_PREFIX} 읽기 전용 점검에서 db.${property} 호출을 막았습니다`)
            }
            return Reflect.get(target, property, receiver)
        },
    })

const createReport = () => {
    const checks: CheckResult[] = []
    const record = (name: string, status: CheckStatus, detail: Record<string, JsonValue> = {}) => {
        checks.push({ name, status, detail })
    }
    const runSection = async <T>(name: string, section: () => Promise<T>) => {
        try {
            return await section()
        } catch (error) {
            record(name, 'fail', { error: error instanceof Error ? error.message : String(error) })
            return null
        }
    }
    return { checks, record, runSection }
}

const resolveStatus = ({ isFailed, isWarned = false }: { isFailed: boolean; isWarned?: boolean }) => {
    if (isFailed) return 'fail' as const
    if (isWarned) return 'warn' as const

    return 'ok' as const
}

const formatIssues = (error: z.ZodError) => error.issues.slice(0, ISSUE_LIMIT).map((issue) => `${issue.path.join('.')}: ${issue.message}`)

const parseOrRecord = <T extends z.ZodType>(report: Report, name: string, responseSchema: T, value: object | null) => {
    const parsed = responseSchema.safeParse(JSON.parse(JSON.stringify(value)))
    if (parsed.success) return parsed.data
    report.record(name, 'fail', { issues: formatIssues(parsed.error) })
    return null
}

const captureQueries = async <T>(recorder: QueryRecorder, call: () => Promise<T>) => {
    const start = recorder.queries.length
    const result = await call()
    return { result, queries: recorder.queries.slice(start) }
}

const toTime = (value: string | null) => (value === null ? Number.NEGATIVE_INFINITY : new Date(value).getTime())

const isNewestFirst = (items: { postId: number; publishedAt: string | null }[]) =>
    items.every((item, index) => {
        if (index === 0) return true
        const previous = items[index - 1]
        return toTime(previous.publishedAt) > toTime(item.publishedAt) || (previous.publishedAt === item.publishedAt && previous.postId > item.postId)
    })

const findViolatingIds = <T extends { postId: number }>(items: T[], predicate: (item: T) => boolean) =>
    items
        .filter((item) => !predicate(item))
        .map((item) => item.postId)
        .slice(0, SAMPLE_SIZE)

const hasTag = (item: PostSummary, tagId: number) => item.tags.some((tag) => tag.tagId === tagId)

const isPublicItem = (item: PostSummary) =>
    item.status === 'published' &&
    item.isPublished &&
    !item.isHide &&
    !item.hasDraft &&
    item.publishedAt !== null &&
    toTime(item.publishedAt) <= Date.now()

const STATUS_ITEM_PREDICATES = {
    all: () => true,
    published: (item) => item.status === 'published' && !item.isHide,
    scheduled: (item) => item.status === 'scheduled' && !item.isHide,
    draft: (item) => item.status === 'draft',
    hidden: (item) => item.isPublished && item.isHide,
    revising: (item) => item.hasDraft,
} satisfies Record<PostListStatus, (item: PostSummary) => boolean>

const listPosts = (blog: Blog, query: PostListQueryInput, publicOnly: boolean) =>
    blog.postService.list(postListQuerySchema.parse({ limit: LIST_LIMIT, view: 'summary', ...query }), { publicOnly })

const recordPostList = (
    report: Report,
    name: string,
    result: object,
    check: { predicate: (item: PostSummary) => boolean; expectedTotal?: number; isNewestFirst?: boolean; detail?: Record<string, JsonValue> },
) => {
    const parsed = parseOrRecord(report, name, summaryListSchema, result)
    if (!parsed) return null

    const violatingPostIds = findViolatingIds(parsed.data, check.predicate)
    const isTotalMatched = check.expectedTotal === undefined || parsed.total === check.expectedTotal
    const isOrdered = !check.isNewestFirst || isNewestFirst(parsed.data)
    report.record(name, resolveStatus({ isFailed: violatingPostIds.length > 0 || !isTotalMatched || !isOrdered }), {
        total: parsed.total,
        returned: parsed.data.length,
        expectedTotal: check.expectedTotal ?? null,
        isOrdered,
        violatingPostIds,
        ...check.detail,
    })
    return parsed
}

const countImageRefs = (description: string, imagePublicBaseUrl: string) =>
    extractMarkdownImageUrls(description).filter((url) => toR2Key(url, imagePublicBaseUrl) !== null).length

const deriveKeyword = (items: PostFull[]) =>
    items.flatMap((item) => item.title.split(/\s+/)).find((word) => [...word].length >= KEYWORD_MIN_LENGTH) ?? null

const toExplainRecord = (row: ExplainRawRow, columnNames: string[]) =>
    Array.isArray(row) ? Object.fromEntries(columnNames.map((name, index) => [name, row[index] ?? null])) : row

export const readExplainRows = ([rows, fields]: ExplainQueryResult) => {
    const columnNames = fields.map((field) => field.name)
    const rawRows = explainRawRowsSchema.safeParse(rows)
    if (!rawRows.success) return { success: false as const, columns: columnNames }

    const records = rawRows.data.map((row) => toExplainRecord(row, columnNames))
    const parsed = z.array(explainRowSchema).safeParse(records)
    if (parsed.success) return { success: true as const, rows: parsed.data }

    return { success: false as const, columns: columnNames.length > 0 ? columnNames : Object.keys(records[0] ?? {}) }
}

const recordUnreadablePlan = (report: Report, name: string, columns: string[]) =>
    report.record(name, 'warn', { reason: 'EXPLAIN 결과에 표 형식 열(select_type · table · type)이 없음', columns })

const summarizePlanRow = (row: ExplainRow) => ({
    selectType: row.select_type,
    table: row.table,
    type: row.type,
    key: row.key,
    possibleKeys: row.possible_keys,
    rows: row.rows === null ? null : Number(row.rows),
    extra: row.Extra,
})

const checkTaxonomy = async ({ blog, recorder, report }: SectionContext) => {
    const categoryCall = await captureQueries(recorder, () => blog.categoryDb.getCategoryList())
    const categories = parseOrRecord(report, 'taxonomy.categories', z.array(categoryWithCountSchema), categoryCall.result)
    if (categories) {
        report.record('taxonomy.categories', resolveStatus({ isFailed: categories.some((category) => category.isHide) }), {
            count: categories.length,
            withPublicPosts: categories.filter((category) => category.postCount > 0).length,
            postCountSum: categories.reduce((sum, category) => sum + category.postCount, 0),
        })
    }

    const tagCall = await captureQueries(recorder, () => blog.tagDb.getTagList({ publicOnly: true }))
    const tags = parseOrRecord(report, 'taxonomy.tags', z.array(tagWithCountSchema), tagCall.result)
    if (tags) {
        report.record('taxonomy.tags', resolveStatus({ isFailed: tags.some((tag) => tag.postCount === 0) }), {
            count: tags.length,
            withPublicPosts: tags.filter((tag) => tag.postCount > 0).length,
            postCountSum: tags.reduce((sum, tag) => sum + tag.postCount, 0),
        })
    }

    return { categories: categories ?? [], tags: tags ?? [], categoryQuery: categoryCall.queries[0] ?? null, tagQuery: tagCall.queries[0] ?? null }
}

const checkPublicLists = async ({ blog, recorder, report, options }: SectionContext, taxonomy: Awaited<ReturnType<typeof checkTaxonomy>> | null) => {
    const summaryCall = await captureQueries(recorder, () => listPosts(blog, {}, true))
    const summary = recordPostList(report, 'publicList.summary', summaryCall.result, { predicate: isPublicItem, isNewestFirst: true })

    const full = parseOrRecord(report, 'publicList.full', fullListSchema, await listPosts(blog, { view: 'full' }, true))
    const fullItems = full?.data ?? []
    if (full) {
        const violatingPostIds = findViolatingIds(full.data, isPublicItem)
        const isTotalMatched = summary === null || full.total === summary.total
        report.record('publicList.full', resolveStatus({ isFailed: violatingPostIds.length > 0 || !isTotalMatched }), {
            total: full.total,
            returned: full.data.length,
            summaryTotal: summary?.total ?? null,
            violatingPostIds,
        })
    }

    const keyword = options.keyword ?? deriveKeyword(fullItems)
    if (keyword === null) report.record('publicList.keyword', 'skip', { reason: '검색어로 쓸 공개 글 제목이 없음' })
    if (keyword !== null) {
        const parsed = recordPostList(report, 'publicList.keyword', await listPosts(blog, { keyword }, true), {
            predicate: isPublicItem,
            isNewestFirst: true,
            detail: { keyword },
        })
        if (parsed && options.keyword === undefined && parsed.total === 0) {
            report.record('publicList.keyword.match', 'fail', { keyword, reason: '공개 글 제목에서 뽑은 검색어인데 결과가 0건' })
        }
    }

    const category = [...(taxonomy?.categories ?? [])].sort((left, right) => right.postCount - left.postCount).find((item) => item.postCount > 0)
    if (!category) report.record('publicList.category', 'skip', { reason: '공개 글이 있는 카테고리가 없음' })
    if (category) {
        recordPostList(report, 'publicList.category', await listPosts(blog, { categoryId: category.categoryId }, true), {
            predicate: (item) => isPublicItem(item) && item.categoryId === category.categoryId,
            expectedTotal: category.postCount,
            isNewestFirst: true,
            detail: { categoryId: category.categoryId },
        })
    }

    const tags = [...(taxonomy?.tags ?? [])]
        .sort((left, right) => right.postCount - left.postCount)
        .filter((tag) => tag.postCount > 0)
        .slice(0, TAG_SAMPLE_SIZE)
    const [firstTag, secondTag] = tags
    if (!firstTag) report.record('publicList.tags', 'skip', { reason: '공개 글이 달린 태그가 없음' })
    if (firstTag) {
        recordPostList(report, 'publicList.tagSingle', await listPosts(blog, { tagIds: String(firstTag.tagId) }, true), {
            predicate: (item) => isPublicItem(item) && hasTag(item, firstTag.tagId),
            expectedTotal: firstTag.postCount,
            isNewestFirst: true,
            detail: { tagIds: [firstTag.tagId] },
        })
    }
    if (firstTag && !secondTag) report.record('publicList.tagsAnyAll', 'skip', { reason: '공개 글이 달린 태그가 2개 미만' })
    if (firstTag && secondTag) {
        const tagIds = `${firstTag.tagId},${secondTag.tagId}`
        const anyTagList = recordPostList(report, 'publicList.tagsAny', await listPosts(blog, { tagIds, tagMatch: 'any' }, true), {
            predicate: (item) => isPublicItem(item) && (hasTag(item, firstTag.tagId) || hasTag(item, secondTag.tagId)),
            isNewestFirst: true,
            detail: { tagIds: [firstTag.tagId, secondTag.tagId], tagPostCounts: [firstTag.postCount, secondTag.postCount] },
        })
        const allTagList = recordPostList(report, 'publicList.tagsAll', await listPosts(blog, { tagIds, tagMatch: 'all' }, true), {
            predicate: (item) => isPublicItem(item) && hasTag(item, firstTag.tagId) && hasTag(item, secondTag.tagId),
            isNewestFirst: true,
            detail: { tagIds: [firstTag.tagId, secondTag.tagId] },
        })
        if (anyTagList && allTagList) {
            const isConsistent =
                anyTagList.total >= Math.max(firstTag.postCount, secondTag.postCount) &&
                anyTagList.total <= firstTag.postCount + secondTag.postCount &&
                allTagList.total <= Math.min(firstTag.postCount, secondTag.postCount) &&
                anyTagList.total + allTagList.total === firstTag.postCount + secondTag.postCount
            report.record('publicList.tagsAnyAll.counts', resolveStatus({ isFailed: !isConsistent }), {
                anyTotal: anyTagList.total,
                allTotal: allTagList.total,
            })
        }
    }

    recordPostList(report, 'publicList.notice', await listPosts(blog, { isNotice: 'true' }, true), {
        predicate: (item) => isPublicItem(item) && item.isNotice,
        isNewestFirst: true,
    })

    return { total: summary?.total ?? null, fullItems, listQueries: summaryCall.queries }
}

const checkAdminLists = async ({ blog, report }: SectionContext, publicTotal: number | null) => {
    const counts = parseOrRecord(report, 'admin.counts', statusCountsSchema, await blog.postService.countByStatus())
    if (!counts) return null
    report.record('admin.counts', resolveStatus({ isFailed: publicTotal !== null && counts.published !== publicTotal }), {
        ...counts,
        publicListTotal: publicTotal,
    })

    const statusLists = await Promise.all(POST_LIST_STATUSES.map(async (status) => ({ status, result: await listPosts(blog, { status }, false) })))
    const parsedLists = statusLists.map(({ status, result }) => ({
        status,
        parsed: recordPostList(report, `admin.status.${status}`, result, {
            predicate: STATUS_ITEM_PREDICATES[status],
            expectedTotal: status === 'all' ? undefined : counts[status],
        }),
    }))

    const allTotal = parsedLists.find(({ status }) => status === 'all')?.parsed?.total
    if (allTotal !== undefined) {
        const classifiedTotal = counts.published + counts.scheduled + counts.draft + counts.hidden
        report.record('admin.unclassifiedPosts', resolveStatus({ isFailed: false, isWarned: allTotal !== classifiedTotal }), {
            allTotal,
            classifiedTotal,
            publishedWithoutPublishedAt: allTotal - classifiedTotal,
        })
    }

    recordPostList(report, 'admin.legacyPublished', await listPosts(blog, { isPublished: 'true', isHide: 'false' }, false), {
        predicate: (item) => item.status === 'published' && !item.isHide,
        expectedTotal: counts.published,
    })
    recordPostList(report, 'admin.legacyPublishedAnyHide', await listPosts(blog, { isPublished: 'true' }, false), {
        predicate: (item) => item.status === 'published',
    })

    const nonPublicPostId =
        parsedLists
            .flatMap(({ status, parsed }) => (NON_PUBLIC_STATUSES.includes(status) ? (parsed?.data ?? []) : []))
            .map((item) => item.postId)[0] ?? null

    return { counts, nonPublicPostId }
}

const checkDetail = async (
    { blog, report, options, imagePublicBaseUrl }: SectionContext,
    publicLists: Awaited<ReturnType<typeof checkPublicLists>> | null,
    nonPublicPostId: number | null,
) => {
    const fullItems = publicLists?.fullItems ?? []
    const imagePost = fullItems.find((item) => countImageRefs(item.description, imagePublicBaseUrl) > 0)
    const targetPostId = options.postId ?? imagePost?.postId ?? fullItems[0]?.postId ?? null

    if (targetPostId === null) report.record('detail', 'skip', { reason: '공개 글이 없음' })
    if (targetPostId !== null) {
        const detailResult = await blog.postService.getById(targetPostId, { publicOnly: true, shouldCountView: false })
        if (detailResult === null) report.record('detail', 'fail', { postId: targetPostId, reason: '공개 글 상세가 null' })
        const detail = detailResult && parseOrRecord(report, 'detail', postDetailResultSchema, detailResult)
        if (detail) {
            const postTime = toTime(detail.post.publishedAt)
            const isPrevOlder = detail.prev === null || toTime(detail.prev.publishedAt) <= postTime
            const isNextNewer = detail.next === null || toTime(detail.next.publishedAt) >= postTime
            const hasNeighbor = detail.prev !== null || detail.next !== null
            const isNeighborExpected = (publicLists?.total ?? 0) > 1
            const imageRefs = countImageRefs(detail.post.description, imagePublicBaseUrl)
            const hasMissingImageMeta = imageRefs > 0 && detail.post.images.length === 0
            const status = resolveStatus({
                isFailed: !isPrevOlder || !isNextNewer || detail.post.images.length > imageRefs,
                isWarned: hasMissingImageMeta || (isNeighborExpected && !hasNeighbor),
            })
            report.record('detail', status, {
                postId: detail.post.postId,
                prevPostId: detail.prev?.postId ?? null,
                nextPostId: detail.next?.postId ?? null,
                isPrevOlder,
                isNextNewer,
                imageRefs,
                imagesWithMeta: detail.post.images.length,
            })
        }

        const editorState = await blog.postService.getEditorState(targetPostId)
        const editor = editorState && parseOrRecord(report, 'detail.editorState', editorStateSchema, editorState)
        if (editorState === null) report.record('detail.editorState', 'fail', { postId: targetPostId, reason: '편집 조회가 null' })
        if (editor) report.record('detail.editorState', 'ok', { postId: targetPostId, revision: editor.revision, hasDraft: editor.draft !== null })

        const thumbnailRow = await blog.postService.getByIdWithoutView(targetPostId, { publicOnly: true })
        report.record('detail.thumbnailLookup', resolveStatus({ isFailed: thumbnailRow === null }), { postId: targetPostId })
    }

    if (nonPublicPostId === null) report.record('detail.nonPublicHidden', 'skip', { reason: '초안 · 예약 · 숨김 글이 없음' })
    if (nonPublicPostId !== null) {
        const [detail, thumbnailRow, comments] = await Promise.all([
            blog.postService.getById(nonPublicPostId, { publicOnly: true, shouldCountView: false }),
            blog.postService.getByIdWithoutView(nonPublicPostId, { publicOnly: true }),
            blog.commentService.listByPostId(nonPublicPostId, null),
        ])
        const isHidden = detail === null && thumbnailRow === null && comments === null
        report.record('detail.nonPublicHidden', resolveStatus({ isFailed: !isHidden }), {
            postId: nonPublicPostId,
            isDetailHidden: detail === null,
            isThumbnailHidden: thumbnailRow === null,
            isCommentListHidden: comments === null,
        })
    }
}

const checkFeed = async ({ blog, report }: SectionContext, publicTotal: number | null) => {
    const query = postFeedQuerySchema.parse({})
    const feed = parseOrRecord(report, 'feed', z.array(feedItemSchema), await blog.postService.listFeed(query))
    if (!feed) return

    const expectedLength = publicTotal === null ? null : Math.min(publicTotal, query.limit)
    const futureItemIds = feed.filter((item) => toTime(item.publishedAt) > Date.now()).map((item) => item.postId)
    const isOrdered = isNewestFirst(feed)
    const isLengthMatched = expectedLength === null || feed.length === expectedLength
    report.record('feed', resolveStatus({ isFailed: !isOrdered || !isLengthMatched || futureItemIds.length > 0 }), {
        returned: feed.length,
        expectedLength,
        isOrdered,
        futurePostIds: futureItemIds.slice(0, SAMPLE_SIZE),
    })
}

const checkComments = async ({ blog, report }: SectionContext, publicLists: Awaited<ReturnType<typeof checkPublicLists>> | null) => {
    const target = [...(publicLists?.fullItems ?? [])].sort((left, right) => right.commentCount - left.commentCount)[0]
    if (!target) {
        report.record('comments.guest', 'skip', { reason: '공개 글이 없음' })
        return
    }

    const result = await blog.commentService.listByPostId(target.postId, null)
    if (result === null) {
        report.record('comments.guest', 'fail', { postId: target.postId, reason: '공개 글의 댓글 목록이 null' })
        return
    }
    const comments = parseOrRecord(report, 'comments.guest', z.array(commentResponseSchema), result)
    if (!comments) return

    const hiddenComments = comments.filter((comment) => comment.isHide)
    const unmaskedCommentIds = hiddenComments.filter((comment) => comment.comment !== HIDDEN_COMMENT_TEXT).map((comment) => comment.commentId)
    const isCountMatched = comments.length === target.commentCount
    report.record('comments.guest', resolveStatus({ isFailed: unmaskedCommentIds.length > 0, isWarned: !isCountMatched }), {
        postId: target.postId,
        total: comments.length,
        commentCount: target.commentCount,
        hidden: hiddenComments.length,
        unmaskedCommentIds: unmaskedCommentIds.slice(0, SAMPLE_SIZE),
    })
}

const findTopMessageAuthor = async (db: Database) => {
    const { messages } = schema
    const [author] = await db
        .select({ userId: messages.userId, total: count() })
        .from(messages)
        .where(isNull(messages.deletedAt))
        .groupBy(messages.userId)
        .orderBy(desc(count()))
        .limit(1)
    return author?.userId ?? null
}

const compareImageOrder = (left: { order: number | null; imageId: string }, right: { order: number | null; imageId: string }) => {
    if ((left.order === null) !== (right.order === null)) return left.order === null ? 1 : -1
    if (left.order !== right.order) return (left.order ?? 0) - (right.order ?? 0)

    return left.imageId < right.imageId ? -1 : 1
}

const checkMessages = async ({ blog, db, report, options }: SectionContext) => {
    const { messageImages } = schema
    const [distribution] = await db
        .select({ total: count(), nullOrder: sql<number>`COALESCE(SUM(${messageImages.order} IS NULL), 0)`.mapWith(Number) })
        .from(messageImages)
    report.record('messages.imageOrderNulls', resolveStatus({ isFailed: false, isWarned: (distribution?.nullOrder ?? 0) > 0 }), {
        imageLinks: distribution?.total ?? 0,
        nullOrder: distribution?.nullOrder ?? 0,
    })

    const userId = options.userId ?? (await findTopMessageAuthor(db))
    if (userId === null) {
        report.record('messages.feed', 'skip', { reason: '메시지가 없음' })
        return
    }

    const list = parseOrRecord(report, 'messages.feed', messageListSchema, await blog.messageService.list(userId, MESSAGE_PAGE, MESSAGE_PAGE_SIZE))
    if (!list) return

    const messageIds = list.content.filter((message) => message.images.length > 0).map((message) => message.id)
    const links =
        messageIds.length === 0
            ? []
            : await db
                  .select({ messageId: messageImages.messageId, imageId: messageImages.imageId, order: messageImages.order })
                  .from(messageImages)
                  .where(inArray(messageImages.messageId, messageIds))
    const mismatchedMessageCount = list.content.filter((message) => {
        const expected = links
            .filter((link) => link.messageId === message.id)
            .sort(compareImageOrder)
            .map((link) => link.imageId)
        return expected.join() !== message.images.map((image) => image.id).join()
    }).length

    report.record('messages.feed', resolveStatus({ isFailed: mismatchedMessageCount > 0 }), {
        totalElements: list.totalElements,
        returned: list.content.length,
        messagesWithImages: messageIds.length,
        messagesWithMultipleImages: list.content.filter((message) => message.images.length > 1).length,
        imageOrderMismatches: mismatchedMessageCount,
    })
}

const checkTools = async ({ blog, db, report }: SectionContext) => {
    const tools = parseOrRecord(report, 'tools', z.array(siteToolResponseSchema), await blog.toolService.listPublic())
    if (!tools) return

    const { siteTools } = schema
    const [visible] = await db.select({ total: count() }).from(siteTools).where(eq(siteTools.isHide, false))
    const isOrdered = tools.every(
        (tool, index) =>
            index === 0 ||
            tools[index - 1].sortOrder < tool.sortOrder ||
            (tools[index - 1].sortOrder === tool.sortOrder && tools[index - 1].id < tool.id),
    )
    const droppedRows = (visible?.total ?? 0) - tools.length
    report.record('tools', resolveStatus({ isFailed: !isOrdered, isWarned: droppedRows > 0 }), {
        returned: tools.length,
        visibleRows: visible?.total ?? 0,
        droppedByValidation: droppedRows,
        isOrdered,
    })
}

const explainPostsQuery = async ({ explain, report }: SectionContext, name: string, query: RecordedQuery) => {
    const result = readExplainRows(await explain(query))
    if (!result.success) {
        recordUnreadablePlan(report, name, result.columns)
        return
    }
    const plan = result.rows
    const postsRow = plan.find((row) => row.table === 'posts' && PRIMARY_SELECT_TYPES.includes(row.select_type))
    const isPublicIndexUsed = postsRow?.key === PUBLIC_INDEX_NAME
    const isPublicIndexPossible = (postsRow?.possible_keys?.split(',') ?? []).includes(PUBLIC_INDEX_NAME)
    report.record(name, resolveStatus({ isFailed: !isPublicIndexUsed && !isPublicIndexPossible, isWarned: !isPublicIndexUsed }), {
        usesPublicIndex: isPublicIndexUsed,
        plan: plan.map(summarizePlanRow),
    })
}

const explainSubqueryPlan = async ({ explain, report }: SectionContext, name: string, query: RecordedQuery | null) => {
    if (!query) {
        report.record(name, 'skip', { reason: '기록된 쿼리가 없음' })
        return
    }
    const result = readExplainRows(await explain(query))
    if (!result.success) {
        recordUnreadablePlan(report, name, result.columns)
        return
    }
    const plan = result.rows
    const fullScans = plan.filter((row) => row.select_type !== 'PRIMARY' && row.type === FULL_SCAN_TYPE).map((row) => row.table)
    report.record(name, resolveStatus({ isFailed: false, isWarned: fullScans.length > 0 }), {
        fullScanTables: fullScans,
        plan: plan.map(summarizePlanRow),
    })
}

const checkExplain = async (
    context: SectionContext,
    publicLists: Awaited<ReturnType<typeof checkPublicLists>> | null,
    taxonomy: Awaited<ReturnType<typeof checkTaxonomy>> | null,
) => {
    const { db, report } = context
    const indexColumns = await db
        .select({ columnName: informationSchemaStatistics.columnName })
        .from(informationSchemaStatistics)
        .where(
            and(
                eq(informationSchemaStatistics.tableSchema, sql`database()`),
                eq(informationSchemaStatistics.tableName, 'posts'),
                eq(informationSchemaStatistics.indexName, PUBLIC_INDEX_NAME),
            ),
        )
        .orderBy(asc(informationSchemaStatistics.seqInIndex))
    const columns = indexColumns.map((row) => row.columnName ?? '')
    report.record('explain.publicIndexDefinition', resolveStatus({ isFailed: columns.join() !== PUBLIC_INDEX_COLUMNS.join() }), {
        index: PUBLIC_INDEX_NAME,
        columns,
        expected: PUBLIC_INDEX_COLUMNS,
    })

    const listQueries = publicLists?.listQueries ?? []
    const countQuery = listQueries.find((query) => query.sql.startsWith('select COUNT(*)'))
    const listQuery = listQueries.find((query) => query !== countQuery)
    if (!listQuery || !countQuery) report.record('explain.publicList', 'skip', { reason: '공개 목록 쿼리를 기록하지 못함' })
    if (listQuery) await explainPostsQuery(context, 'explain.publicList', listQuery)
    if (countQuery) await explainPostsQuery(context, 'explain.publicListCount', countQuery)

    await explainSubqueryPlan(context, 'explain.categoryPostCount', taxonomy?.categoryQuery ?? null)
    await explainSubqueryPlan(context, 'explain.tagPostCount', taxonomy?.tagQuery ?? null)
}

const checkStatements = ({ recorder, report }: SectionContext) => {
    const nonSelectStatements = recorder.queries.filter((query) => !isSelectStatement(query.sql))
    report.record('readOnly.statements', resolveStatus({ isFailed: nonSelectStatements.length > 0 }), {
        total: recorder.queries.length,
        nonSelect: nonSelectStatements.slice(0, SAMPLE_SIZE).map((query) => query.sql.slice(0, STATEMENT_PREVIEW_LENGTH)),
    })
}

const summarizeChecks = (checks: CheckResult[]) => ({
    ok: checks.filter((check) => check.status === 'ok').length,
    warn: checks.filter((check) => check.status === 'warn').length,
    fail: checks.filter((check) => check.status === 'fail').length,
    skip: checks.filter((check) => check.status === 'skip').length,
})

export const checkBlogReadPaths = async (deps: BlogReadPathCheckDeps) => {
    const checkedAt = new Date().toISOString()
    const report = createReport()
    const context = { ...deps, report }
    report.record('readOnly.session', resolveStatus({ isFailed: !deps.isSessionReadOnly }), { statement: READ_ONLY_SESSION_STATEMENT })

    const taxonomy = await report.runSection('taxonomy', () => checkTaxonomy(context))
    const publicLists = await report.runSection('publicList', () => checkPublicLists(context, taxonomy))
    const admin = await report.runSection('admin', () => checkAdminLists(context, publicLists?.total ?? null))
    await report.runSection('detail', () => checkDetail(context, publicLists, admin?.nonPublicPostId ?? null))
    await report.runSection('feed', () => checkFeed(context, publicLists?.total ?? null))
    await report.runSection('comments', () => checkComments(context, publicLists))
    await report.runSection('messages', () => checkMessages(context))
    await report.runSection('tools', () => checkTools(context))
    await report.runSection('explain', () => checkExplain(context, publicLists, taxonomy))
    checkStatements(context)

    return { checkedAt, summary: summarizeChecks(report.checks), checks: report.checks }
}

const readFlagValue = (argv: string[], flag: string) => {
    const flagIndex = argv.indexOf(flag)
    if (flagIndex === -1) return undefined
    return argv[flagIndex + 1]
}

const readOptions = (argv: string[]) =>
    checkOptionsSchema.parse({
        postId: readFlagValue(argv, POST_ID_FLAG),
        userId: readFlagValue(argv, USER_ID_FLAG),
        keyword: readFlagValue(argv, KEYWORD_FLAG),
    })

const createReadOnlyPool = (uri: string) => {
    const pool = mysql.createPool({ uri, connectionLimit: POOL_CONNECTION_LIMIT })
    pool.pool.on('connection', (connection) => {
        connection.query(READ_ONLY_SESSION_STATEMENT, (error) => {
            if (!error) return
            console.error(`${LOG_PREFIX} 세션을 읽기 전용으로 바꾸지 못해 중단합니다: ${error.message}`)
            process.exit(1)
        })
    })
    return pool
}

const readSessionReadOnly = async (pool: mysql.Pool) => {
    const [rows] = await pool.query(READ_ONLY_PROBE_STATEMENT)
    const [probe] = readOnlyProbeSchema.parse(rows)
    return probe?.readOnly === READ_ONLY_FLAG_ON
}

const runExplain = (pool: ExplainPool, prefix: string, query: RecordedQuery) =>
    pool.query({ sql: `${prefix}${query.sql}`, values: query.params, rowsAsArray: false })

export const createPoolExplain = (pool: ExplainPool) => async (query: RecordedQuery) => {
    if (!isSelectStatement(query.sql)) throw new Error(`${LOG_PREFIX} SELECT 가 아닌 문장은 EXPLAIN 하지 않습니다`)
    const result = await runExplain(pool, EXPLAIN_STATEMENT_PREFIX, query)
    const [, fields] = result
    if (fields.length !== SINGLE_COLUMN_PLAN_FIELD_COUNT) return result

    return runExplain(pool, EXPLAIN_TRADITIONAL_STATEMENT_PREFIX, query)
}

const run = async () => {
    const env = getEnv()
    const options = readOptions(process.argv)
    const pool = createReadOnlyPool(env.DATABASE_URL)
    const isSessionReadOnly = await readSessionReadOnly(pool)
    if (!isSessionReadOnly) {
        console.error(`${LOG_PREFIX} 세션이 읽기 전용이 아니어서 아무것도 조회하지 않고 끝냅니다`)
        await pool.end()
        process.exit(1)
    }

    const recorder = createQueryRecorder()
    const db = createReadOnlyDb(drizzle(pool, { schema, mode: 'default', logger: recorder.logger }))
    const storageService = createStorageService({
        s3: new S3Client({ region: 'auto', endpoint: env.R2_END_POINT }),
        bucket: env.R2_BUCKET ?? DEFAULT_R2_BUCKET,
        cdnDomain: env.R2_CUSTOM_DOMAIN ?? env.R2_CUSTOME_DOMAIN ?? DEFAULT_CDN_DOMAIN,
    })
    const blog = composeBlog({ db, env, storageService, imageProcessor: createImageProcessor({ sharp }) })
    const result = await checkBlogReadPaths({
        blog,
        db,
        recorder,
        explain: createPoolExplain(pool),
        imagePublicBaseUrl: storageService.getUrl(''),
        isSessionReadOnly,
        options,
    })

    console.log(JSON.stringify(result, null, JSON_INDENT))
    if (result.summary.fail > 0) process.exitCode = 1
    await pool.end()
}

if (import.meta.main) {
    run().catch((error) => {
        console.error(error)
        process.exit(1)
    })
}
