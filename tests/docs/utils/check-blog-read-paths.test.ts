import { describe, expect, mock, test } from 'bun:test'
import { drizzle } from 'drizzle-orm/mysql-proxy'
import * as schema from '../../../db/schema'
import type { Database } from '../../../db'
import { composeBlog } from '../../../compose/blog'
import {
    checkBlogReadPaths,
    createPoolExplain,
    createQueryRecorder,
    createReadOnlyDb,
    isSelectStatement,
    readExplainRows,
    type BlogReadPathCheckDeps,
} from '../../../docs/utils/check-blog-read-paths'

type ComposeBlogArgs = Parameters<typeof composeBlog>[0]
type RecordedQuery = Parameters<BlogReadPathCheckDeps['explain']>[0]
type ExplainQueryResult = Awaited<ReturnType<BlogReadPathCheckDeps['explain']>>
type ExplainPool = Parameters<typeof createPoolExplain>[0]
type ExplainRowFixture = Record<string, string | number | null>

const PUBLIC_POST_ID = 1
const DRAFT_POST_ID = 2
const CATEGORY_ID = 2
const TAG_ID = 1
const PUBLISHED_AT = '2026-12-01 09:00:00'
const SECOND_TAG_ID = 3
const TAGS = [
    { tagId: TAG_ID, tag: 'TypeScript' },
    { tagId: SECOND_TAG_ID, tag: 'Bun' },
]
const MESSAGE_ID = 'message-1'
const MESSAGE_USER_ID = 'user-1'
const MESSAGE_ROW = [MESSAGE_ID, MESSAGE_USER_ID, 'hello', null, null, PUBLISHED_AT, PUBLISHED_AT, null, 'name', null]
const MESSAGE_LINKS = [
    [MESSAGE_ID, 'image-c', null],
    [MESSAGE_ID, 'image-a', 1],
    [MESSAGE_ID, 'image-b', 0],
]
const toComposeImageRow = (imageId: string) => [MESSAGE_ID, imageId, `messages/${imageId}.webp`, 'image/webp', 10, 10]
const WRITTEN_IMAGE_ORDER = ['image-b', 'image-a', 'image-c']
const PUBLIC_INDEX_NAME = 'idx_posts_public_published'
const PUBLIC_ROW = [PUBLIC_POST_ID, CATEGORY_ID, 'Tech', 'Test Post', 'Content', PUBLISHED_AT, PUBLISHED_AT, PUBLISHED_AT, 0, 1, 0, 0, 1, TAGS, 0, 0]
const DRAFT_ROW = [DRAFT_POST_ID, null, null, '', '', PUBLISHED_AT, PUBLISHED_AT, null, 0, 0, 0, 0, 1, [], 0, 0]
const POST_REVISION = 3
const BLOCKED_METHODS = ['insert', 'update', 'delete', 'transaction', 'execute'] as const

const isListOrCountOf = (sqlText: string) => {
    const hasOuterWhere = sqlText.startsWith('select COUNT(*)') ? sqlText.includes(' where ') : sqlText.includes('`categories`.`categoryId` where ')
    if (!hasOuterWhere) return [PUBLIC_ROW, DRAFT_ROW]
    if (/where `posts`.`isPublished` = \?( |$)/.test(sqlText)) return [DRAFT_ROW]
    if (sqlText.includes('`posts`.`published_at` <= ?') && !sqlText.includes('`posts`.`isNotice` = ?')) return [PUBLIC_ROW]

    return []
}

const respondMessages = (sqlText: string, composeImageOrder: string[]) => {
    if (sqlText.startsWith('select count(*), COALESCE')) return [[MESSAGE_LINKS.length, 1]]
    if (sqlText.startsWith('select `messageId`, `imageId`, `order` from `message_images`')) return MESSAGE_LINKS
    if (sqlText.includes('from `message_images` left join `image_assets`')) return composeImageOrder.map(toComposeImageRow)
    if (sqlText.includes('group by')) return [[MESSAGE_USER_ID, 1]]
    if (sqlText.startsWith('select COUNT(*) from `messages`')) return [[1]]

    return [MESSAGE_ROW]
}

const respond = (sqlText: string, params: unknown[], composeImageOrder: string[]) => {
    if (sqlText.includes('`information_schema`')) return [['isPublished'], ['isHide'], ['published_at']]
    if (sqlText.includes('from `message_images`') || sqlText.includes('from `messages`')) return respondMessages(sqlText, composeImageOrder)
    if (sqlText.includes('from `site_tools`')) return sqlText.startsWith('select count(*)') ? [[0]] : []
    if (sqlText.includes(') from `categories`')) return [[CATEGORY_ID, 'Tech', 0, 1]]
    if (sqlText.includes(') from `tags`'))
        return [
            [TAG_ID, 'TypeScript', 1],
            [SECOND_TAG_ID, 'Bun', 1],
        ]
    if (sqlText.startsWith('select `comments`.`commentId`')) return []
    if (sqlText.includes('from `post_drafts` where `post_drafts`.`post_id` = ?')) return []
    if (sqlText.includes('COUNT(CASE WHEN')) return [[1, 0, 1, 0, 0]]
    if (sqlText.startsWith('select `isComment`')) return params[0] === PUBLIC_POST_ID ? [[1, 1, 0, PUBLISHED_AT]] : [[1, 0, 0, null]]
    if (sqlText.includes('LEFT(')) return [[PUBLIC_POST_ID, 'Test Post', CATEGORY_ID, 'Tech', TAGS, PUBLISHED_AT, PUBLISHED_AT, 'Content']]
    if (sqlText.includes('or (`posts`.`published_at` = ?')) return []
    if (sqlText.includes('where `posts`.`postId` = ?')) return [[...(params[0] === PUBLIC_POST_ID ? PUBLIC_ROW : DRAFT_ROW), POST_REVISION]]

    const rows = isListOrCountOf(sqlText)
    return sqlText.startsWith('select COUNT(*)') ? [[rows.length]] : rows
}

const EXPLAIN_COLUMNS = ['id', 'select_type', 'table', 'partitions', 'type', 'possible_keys', 'key', 'key_len', 'ref', 'rows', 'filtered', 'Extra']

const createPlanRow = (overrides: ExplainRowFixture) => ({
    id: 1,
    partitions: null,
    key_len: null,
    ref: null,
    filtered: '100.00',
    Extra: null,
    ...overrides,
})

const createExplainRows = (query: RecordedQuery) => {
    if (query.sql.includes(') from `categories`') || query.sql.includes(') from `tags`')) {
        return [
            createPlanRow({ select_type: 'PRIMARY', table: 'categories', type: 'ALL', possible_keys: null, key: null, rows: 1 }),
            createPlanRow({
                id: 2,
                select_type: 'DEPENDENT SUBQUERY',
                table: 'posts',
                type: 'ref',
                possible_keys: PUBLIC_INDEX_NAME,
                key: PUBLIC_INDEX_NAME,
                rows: 1,
            }),
        ]
    }
    return [
        createPlanRow({ select_type: 'PRIMARY', table: 'posts', type: 'range', possible_keys: PUBLIC_INDEX_NAME, key: PUBLIC_INDEX_NAME, rows: 1 }),
    ]
}

const toFieldPackets = (columns: string[]) => columns.map((name) => ({ name }))

const toMysqlResult = (rows: (ExplainRowFixture | (string | number | null)[])[], columns = EXPLAIN_COLUMNS) =>
    [rows, toFieldPackets(columns)] as unknown as ExplainQueryResult

const TREE_PLAN_RESULT = toMysqlResult([{ EXPLAIN: '-> Index range scan on posts using idx_posts_public_published' }], ['EXPLAIN'])

const createFakeCheck = ({
    composeImageOrder = WRITTEN_IMAGE_ORDER,
    explainResult = (query: RecordedQuery) => toMysqlResult(createExplainRows(query)),
}: { composeImageOrder?: string[]; explainResult?: (query: RecordedQuery) => ExplainQueryResult } = {}) => {
    const recorder = createQueryRecorder()
    const explained: RecordedQuery[] = []
    const proxyDb = drizzle(async (sqlText, params) => ({ rows: respond(sqlText, params, composeImageOrder) }), {
        schema,
        mode: 'default',
        logger: recorder.logger,
    })
    const db = createReadOnlyDb(proxyDb as unknown as Database)
    const blog = composeBlog({
        db,
        env: {} as unknown as ComposeBlogArgs['env'],
        storageService: {
            getUrl: (key: string) => `https://cdn.test/${key}`,
            upload: mock(async () => {}),
            del: mock(async () => {}),
        } as unknown as ComposeBlogArgs['storageService'],
        imageProcessor: {} as unknown as ComposeBlogArgs['imageProcessor'],
    })
    const deps: BlogReadPathCheckDeps = {
        blog,
        db,
        recorder,
        explain: async (query) => {
            explained.push(query)
            return explainResult(query)
        },
        imagePublicBaseUrl: 'https://cdn.test/',
        isSessionReadOnly: true,
        options: {},
    }
    return { deps, recorder, explained, blog }
}

describe('createReadOnlyDb', () => {
    test('insert · update · delete · transaction · execute 접근을 막는다', () => {
        const db = createReadOnlyDb(drizzle(async () => ({ rows: [] }), { schema, mode: 'default' }) as unknown as Database)

        for (const method of BLOCKED_METHODS) expect(() => db[method]).toThrow(`db.${method}`)
    })

    test('select 는 그대로 통과시킨다', async () => {
        const queries: string[] = []
        const db = createReadOnlyDb(
            drizzle(
                async (sqlText) => {
                    queries.push(sqlText)
                    return { rows: [] }
                },
                { schema, mode: 'default' },
            ) as unknown as Database,
        )

        await db.select({ postId: schema.posts.postId }).from(schema.posts)

        expect(queries).toEqual(['select `postId` from `posts`'])
    })
})

describe('isSelectStatement', () => {
    test('SELECT 로 시작하는 문장만 참이다', () => {
        expect(isSelectStatement('select `postId` from `posts`')).toBe(true)
        expect(isSelectStatement('  SELECT 1')).toBe(true)
        for (const statement of [
            'insert into `posts` values (?)',
            'update `posts` set `views` = `views` + 1',
            'delete from `posts`',
            'EXPLAIN select 1',
            'SET SESSION TRANSACTION READ WRITE',
        ]) {
            expect(isSelectStatement(statement)).toBe(false)
        }
    })
})

describe('readExplainRows (mysql2 pool.query 의 [rows, fields] 모양)', () => {
    const PLAN_QUERY = { sql: 'select `postId` from `posts`', params: [] }

    test('기본 모양(열 이름을 키로 갖는 객체 행)을 읽는다', () => {
        const result = readExplainRows(toMysqlResult(createExplainRows(PLAN_QUERY)))

        expect(result).toMatchObject({ success: true, rows: [{ select_type: 'PRIMARY', table: 'posts', key: PUBLIC_INDEX_NAME }] })
    })

    test('행이 배열(rowsAsArray)로 오면 fields 의 열 이름으로 맞춰 읽는다', () => {
        const arrayRows = createExplainRows(PLAN_QUERY).map((row) => EXPLAIN_COLUMNS.map((column) => row[column as keyof typeof row] ?? null))

        const result = readExplainRows(toMysqlResult(arrayRows))

        expect(result).toMatchObject({ success: true, rows: [{ select_type: 'PRIMARY', table: 'posts', type: 'range', rows: 1 }] })
    })

    test('표 형식이 아닌 결과(TREE · JSON 의 EXPLAIN 한 열)는 실패로 돌려주고 받은 열 이름을 남긴다', () => {
        expect(readExplainRows(TREE_PLAN_RESULT)).toEqual({ success: false, columns: ['EXPLAIN'] })
    })

    test('행 모양을 알 수 없으면(문자열 · 숫자 · null 이 아닌 값) 던지지 않고 실패로 돌려준다', () => {
        const result = readExplainRows([[{ select_type: { nested: true } }], toFieldPackets(['select_type'])] as unknown as ExplainQueryResult)

        expect(result).toEqual({ success: false, columns: ['select_type'] })
    })
})

describe('createPoolExplain', () => {
    const PLAN_QUERY = { sql: 'select `postId` from `posts` where `posts`.`postId` = ?', params: [1] }

    const createFakePool = (firstResult: ExplainQueryResult) => {
        const calls: { sql: string; values: unknown[]; rowsAsArray: boolean }[] = []
        const pool = {
            query: async (options: { sql: string; values: unknown[]; rowsAsArray: boolean }) => {
                calls.push(options)
                return options.sql.startsWith('EXPLAIN FORMAT=TRADITIONAL ') ? toMysqlResult(createExplainRows(PLAN_QUERY)) : firstResult
            },
        } as unknown as ExplainPool
        return { pool, calls }
    }

    test('객체 행으로 EXPLAIN 을 한 번 실행하고 바인딩 값을 그대로 넘긴다', async () => {
        const { pool, calls } = createFakePool(toMysqlResult(createExplainRows(PLAN_QUERY)))

        const result = await createPoolExplain(pool)(PLAN_QUERY)

        expect(calls).toEqual([{ sql: `EXPLAIN ${PLAN_QUERY.sql}`, values: [1], rowsAsArray: false }])
        expect(readExplainRows(result).success).toBe(true)
    })

    test('서버 기본 형식이 TREE · JSON(한 열)이면 FORMAT=TRADITIONAL 로 다시 실행한다', async () => {
        const { pool, calls } = createFakePool(TREE_PLAN_RESULT)

        const result = await createPoolExplain(pool)(PLAN_QUERY)

        expect(calls.map((call) => call.sql)).toEqual([`EXPLAIN ${PLAN_QUERY.sql}`, `EXPLAIN FORMAT=TRADITIONAL ${PLAN_QUERY.sql}`])
        expect(readExplainRows(result).success).toBe(true)
    })

    test('SELECT 가 아닌 문장은 실행하지 않는다', async () => {
        const { pool, calls } = createFakePool(TREE_PLAN_RESULT)

        await expect(createPoolExplain(pool)({ sql: 'update `posts` set `views` = 1', params: [] })).rejects.toThrow('SELECT')
        expect(calls).toEqual([])
    })
})

describe('checkBlogReadPaths', () => {
    test('모든 절을 돌려도 실행한 SQL 은 전부 SELECT 이고 실패가 없다', async () => {
        const { deps, recorder } = createFakeCheck()

        const result = await checkBlogReadPaths(deps)

        expect(recorder.queries.length).toBeGreaterThan(0)
        expect(recorder.queries.every((query) => isSelectStatement(query.sql))).toBe(true)
        expect(result.checks.filter((check) => check.status === 'fail')).toEqual([])
        expect(result.summary.fail).toBe(0)
    })

    test('공개 상세는 조회수를 올리지 않는 경로로 이웃 · 이미지까지 확인하고, 공개 전 글은 상세 · 썸네일 · 댓글에서 모두 숨는다', async () => {
        const { deps } = createFakeCheck()

        const { checks } = await checkBlogReadPaths(deps)
        const findCheck = (name: string) => checks.find((check) => check.name === name)

        expect(findCheck('detail')).toMatchObject({ status: 'ok', detail: { postId: PUBLIC_POST_ID } })
        expect(findCheck('detail.nonPublicHidden')).toMatchObject({ status: 'ok', detail: { postId: DRAFT_POST_ID } })
        expect(findCheck('readOnly.statements')?.status).toBe('ok')
        expect(findCheck('admin.counts')).toMatchObject({ status: 'ok', detail: { published: 1, draft: 1, publicListTotal: 1 } })
    })

    test('EXPLAIN 은 기록된 공개 목록 · 개수 · 카테고리 · 태그 SELECT 에만 쓰고 인덱스 사용 여부를 남긴다', async () => {
        const { deps, explained } = createFakeCheck()

        const { checks } = await checkBlogReadPaths(deps)

        expect(explained).toHaveLength(4)
        expect(explained.every((query) => isSelectStatement(query.sql))).toBe(true)
        expect(checks.find((check) => check.name === 'explain.publicList')).toMatchObject({ status: 'ok', detail: { usesPublicIndex: true } })
        expect(checks.find((check) => check.name === 'explain.publicIndexDefinition')?.status).toBe('ok')
    })

    test('EXPLAIN 결과를 표로 읽지 못하면 절 전체를 실패시키지 않고 항목별 경고와 받은 열 이름을 남긴다', async () => {
        const { deps } = createFakeCheck({ explainResult: () => TREE_PLAN_RESULT })

        const { checks } = await checkBlogReadPaths(deps)

        expect(checks.find((check) => check.name === 'explain')).toBeUndefined()
        expect(checks.find((check) => check.name === 'explain.publicList')).toMatchObject({ status: 'warn', detail: { columns: ['EXPLAIN'] } })
        expect(checks.find((check) => check.name === 'explain.tagPostCount')).toMatchObject({ status: 'warn', detail: { columns: ['EXPLAIN'] } })
    })

    test('메시지 피드의 이미지 순서를 message_images 의 작성 순서(order, NULL 은 뒤)와 맞춰 보고 order NULL 행을 경고로 남긴다', async () => {
        const { deps } = createFakeCheck()

        const { checks } = await checkBlogReadPaths(deps)

        expect(checks.find((check) => check.name === 'messages.feed')).toMatchObject({
            status: 'ok',
            detail: { messagesWithMultipleImages: 1, imageOrderMismatches: 0 },
        })
        expect(checks.find((check) => check.name === 'messages.imageOrderNulls')).toMatchObject({ status: 'warn', detail: { nullOrder: 1 } })
    })

    test('메시지 이미지가 작성 순서와 다르게 나오면 fail 이다', async () => {
        const { deps } = createFakeCheck({ composeImageOrder: ['image-a', 'image-b', 'image-c'] })

        const { checks } = await checkBlogReadPaths(deps)

        expect(checks.find((check) => check.name === 'messages.feed')).toMatchObject({ status: 'fail', detail: { imageOrderMismatches: 1 } })
    })

    test('태그 두 개의 any · all 결과와 태그별 공개 글 수가 맞는지 본다', async () => {
        const { deps } = createFakeCheck()

        const { checks } = await checkBlogReadPaths(deps)

        expect(checks.find((check) => check.name === 'publicList.tagsAny')?.status).toBe('ok')
        expect(checks.find((check) => check.name === 'publicList.tagsAll')?.status).toBe('ok')
        expect(checks.find((check) => check.name === 'publicList.tagsAnyAll.counts')).toMatchObject({
            status: 'ok',
            detail: { anyTotal: 1, allTotal: 1 },
        })
    })

    test('세션이 읽기 전용이 아니면 fail 로 남긴다', async () => {
        const { deps } = createFakeCheck()

        const { checks } = await checkBlogReadPaths({ ...deps, isSessionReadOnly: false })

        expect(checks.find((check) => check.name === 'readOnly.session')?.status).toBe('fail')
    })

    test('읽기 전용 db 로 만든 compose 에서 조회수를 올리는 상세 경로를 부르면 UPDATE 를 보내기 전에 막힌다', async () => {
        const { blog, recorder } = createFakeCheck()

        await expect(blog.postService.getById(PUBLIC_POST_ID, { publicOnly: true })).rejects.toThrow('db.update')
        expect(recorder.queries.some((query) => !isSelectStatement(query.sql))).toBe(false)
    })
})
