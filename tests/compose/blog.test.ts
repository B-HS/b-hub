import { describe, expect, test, mock } from 'bun:test'
import { getTableName, sql } from 'drizzle-orm'
import { drizzle } from 'drizzle-orm/mysql-proxy'
import * as schema from '../../db/schema'
import { composeBlog } from '../../compose/blog'
import { createSiteLinkVersion } from '../../service/domain/blog/site-link'
import { createSiteSettingsVersion } from '../../service/domain/blog/site-settings'

const IMAGE_UUID_A = '3f7d6f2c-1a2b-4c3d-8e9f-0a1b2c3d4e5f'
const IMAGE_UUID_B = '9c1e0b74-55aa-4b1c-9d2e-7f6a5b4c3d2e'

type InsertedValues = { table: unknown; values: unknown }

const createFakeDb = (options: { failOnSecondInsert?: boolean } = {}) => {
    const inserted: InsertedValues[] = []
    let transactionCalls = 0
    let committed = false
    const tx = {
        insert: (table: unknown) => ({
            values: async (values: unknown) => {
                if (options.failOnSecondInsert && inserted.length === 1) throw new Error('image insert failed')
                inserted.push({ table, values })
            },
        }),
    }
    const db = {
        insert: () => {
            throw new Error('insert outside transaction')
        },
        transaction: async (fn: (t: typeof tx) => Promise<void>) => {
            transactionCalls += 1
            await fn(tx)
            committed = true
        },
    }
    return { db, inserted, stats: () => ({ transactionCalls, committed }) }
}

const createServices = (db: unknown) =>
    composeBlog({
        db: db as never,
        env: { R2_BUCKET: 'test-bucket', UPLOAD_SERVER_SECRET: 'secret', UPLOAD_SERVER_URL: 'https://upload.test' } as never,
        storageService: { getUrl: (key: string) => `https://cdn.test/${key}`, upload: mock(async () => {}), del: mock(async () => {}) } as never,
        imageProcessor: {} as never,
    })

describe('composeBlog messageDb.insertMessage', () => {
    test('메시지와 이미지 연결을 하나의 트랜잭션 안에서 저장한다', async () => {
        const fake = createFakeDb()
        const { messageService } = createServices(fake.db)

        const result = await messageService.create('user-1', {
            body: 'hello',
            imageIds: [IMAGE_UUID_A, IMAGE_UUID_B],
            replyToId: null,
            retweetOfId: null,
        })

        expect(fake.stats().transactionCalls).toBe(1)
        expect(fake.stats().committed).toBe(true)
        expect(fake.inserted).toHaveLength(2)
        const message = fake.inserted[0].values as { id: string; userId: string; body: string }
        expect(message.id).toBe(result.id)
        expect(message.userId).toBe('user-1')
        const links = fake.inserted[1].values as { messageId: string; imageId: string; order: number }[]
        expect(links).toEqual([
            { messageId: result.id, imageId: IMAGE_UUID_A, order: 0, createdAt: expect.any(Date) },
            { messageId: result.id, imageId: IMAGE_UUID_B, order: 1, createdAt: expect.any(Date) },
        ])
    })

    test('이미지가 없으면 메시지만 저장한다', async () => {
        const fake = createFakeDb()
        const { messageService } = createServices(fake.db)

        await messageService.create('user-1', { body: 'hello', imageIds: [], replyToId: null, retweetOfId: null })

        expect(fake.inserted).toHaveLength(1)
    })

    test('이미지 연결 저장이 실패하면 트랜잭션이 커밋되지 않고 throw 한다(고아 메시지 방지)', async () => {
        const fake = createFakeDb({ failOnSecondInsert: true })
        const { messageService } = createServices(fake.db)

        await expect(
            messageService.create('user-1', { body: 'hello', imageIds: [IMAGE_UUID_A], replyToId: null, retweetOfId: null }),
        ).rejects.toThrow('image insert failed')
        expect(fake.stats().committed).toBe(false)
    })
})

const mockPostRow = {
    postId: 1,
    categoryId: 1,
    categoryName: 'Tech',
    title: 'Test',
    description: 'Content',
    updatedAt: new Date(),
    createdAt: new Date(),
    views: 0,
    isPublished: true,
    isHide: false,
    isNotice: false,
    isComment: true,
    tags: [],
}

const createQueryChain = (rows: unknown[]) => {
    const chain = {
        select: () => chain,
        from: () => chain,
        leftJoin: () => chain,
        groupBy: () => chain,
        where: () => chain,
        orderBy: () => chain,
        limit: () => chain,
        offset: () => chain,
        $dynamic: () => chain,
        as: () => ({ postId: sql`post_id`, tags: sql`tags` }),
        then: (resolve: (value: unknown[]) => void) => resolve(rows),
    }
    return chain
}

const createFakePostDb = () => {
    const deletedTables: string[] = []
    let transactionCalls = 0
    const tx = {
        delete: (table: unknown) => ({
            where: async () => {
                const name = getTableName(table as never)
                if (name === 'posts' && !deletedTables.includes('comments')) throw new Error('FOREIGN KEY constraint fails (comments)')
                deletedTables.push(name)
            },
        }),
    }
    const db = {
        select: () => createQueryChain([mockPostRow]),
        delete: () => {
            throw new Error('delete outside transaction')
        },
        transaction: async (fn: (t: typeof tx) => Promise<void>) => {
            transactionCalls += 1
            await fn(tx)
        },
    }
    return { db, deletedTables, stats: () => ({ transactionCalls }) }
}

describe('composeBlog postDb.deletePost', () => {
    test('댓글을 먼저 지운 뒤 게시글을 같은 트랜잭션에서 삭제한다 (FK 500 방지)', async () => {
        const fake = createFakePostDb()
        const { postService } = createServices(fake.db)

        const result = await postService.delete(1)

        expect(result).toEqual({ postId: 1 })
        expect(fake.stats().transactionCalls).toBe(1)
        expect(fake.deletedTables).toEqual(['comments', 'posts'])
    })
})

type ComposeBlogArgs = Parameters<typeof composeBlog>[0]

const createRecordingCompose = (respond: (sqlText: string) => unknown[]) => {
    const queries: { sql: string; params: unknown[] }[] = []
    let inFlight = 0
    let maxInFlight = 0
    let transactionCalls = 0

    const proxyDb = drizzle(
        async (sqlText, params) => {
            queries.push({ sql: sqlText, params })
            inFlight += 1
            maxInFlight = Math.max(maxInFlight, inFlight)
            await new Promise((resolve) => setTimeout(resolve, 0))
            inFlight -= 1
            return { rows: respond(sqlText) }
        },
        { schema, mode: 'default' },
    )
    const db = Object.assign(proxyDb, {
        transaction: async (write: (tx: typeof proxyDb) => Promise<unknown>) => {
            transactionCalls += 1
            return write(proxyDb)
        },
    }) as unknown as ComposeBlogArgs['db']

    const composed = composeBlog({
        db,
        env: {
            R2_BUCKET: 'test-bucket',
            UPLOAD_SERVER_SECRET: 'secret',
            UPLOAD_SERVER_URL: 'https://upload.test',
        } as unknown as ComposeBlogArgs['env'],
        storageService: {
            getUrl: (key: string) => `https://cdn.test/${key}`,
            upload: mock(async () => {}),
            del: mock(async () => {}),
        } as unknown as ComposeBlogArgs['storageService'],
        imageProcessor: {} as unknown as ComposeBlogArgs['imageProcessor'],
    })

    return { composed, queries, stats: () => ({ maxInFlight, transactionCalls }) }
}

const POST_LIST_ROW = [1, 2, 'Tech', 'Test', 'Content', null, null, '2026-12-01 09:00:00', 0, 1, 0, 0, 1, [{ tagId: 1, tag: 'TypeScript' }], 4, 0]

const LIST_QUERY = { page: 1, limit: 12, view: 'full', tagMatch: 'any' } as const

const PUBLIC_CONDITION_SQL = '`posts`.`isPublished` = ? and `posts`.`isHide` = ? and `posts`.`published_at` <= ?'
const DATETIME_PARAM_PATTERN = /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\.\d{3}$/

const isPostCountQuery = (sqlText: string) => sqlText.startsWith('select COUNT(*) from `posts`')

const respondPostList = (sqlText: string) => (isPostCountQuery(sqlText) ? [[7]] : [POST_LIST_ROW])

const findListQuery = (queries: { sql: string; params: unknown[] }[]) => queries.find((query) => !isPostCountQuery(query.sql))!

const findCountQuery = (queries: { sql: string; params: unknown[] }[]) => queries.find((query) => isPostCountQuery(query.sql))!

const toDriverDatetime = (date: Date) => date.toISOString().replace('T', ' ').replace('Z', '')

const findBoundDatetimes = (params: unknown[]) =>
    params.filter((param): param is string => typeof param === 'string' && DATETIME_PARAM_PATTERN.test(param))

const expectBoundBetween = (params: unknown[], before: Date, after: Date) => {
    const [bound] = findBoundDatetimes(params)
    expect(bound).toBeDefined()
    expect(bound >= toDriverDatetime(before)).toBe(true)
    expect(bound <= toDriverDatetime(after)).toBe(true)
    return bound
}

describe('composeBlog postDb.getPostList', () => {
    test('목록과 총 개수를 병렬로 조회한다', async () => {
        const { composed, queries, stats } = createRecordingCompose(respondPostList)

        const result = await composed.postService.list({ ...LIST_QUERY, page: 2 }, { publicOnly: true })

        expect(queries).toHaveLength(2)
        expect(stats().maxInFlight).toBe(2)
        expect(result.total).toBe(7)
        expect(result.page).toBe(2)
        expect(result.limit).toBe(12)
    })

    test('기존 응답 필드의 순서와 값은 유지되고 새 필드는 뒤에 붙는다', async () => {
        const { composed } = createRecordingCompose(respondPostList)

        const result = await composed.postService.list(LIST_QUERY, { publicOnly: true })

        expect(Object.keys(result.data[0])).toEqual([
            'postId',
            'categoryId',
            'categoryName',
            'title',
            'description',
            'updatedAt',
            'createdAt',
            'views',
            'isPublished',
            'isHide',
            'isNotice',
            'isComment',
            'tags',
            'publishedAt',
            'status',
            'excerpt',
            'readingMinutes',
            'commentCount',
            'hasDraft',
        ])
        expect(result.data[0]).toEqual({
            postId: 1,
            categoryId: 2,
            categoryName: 'Tech',
            title: 'Test',
            description: 'Content',
            updatedAt: null,
            createdAt: null,
            views: 0,
            isPublished: true,
            isHide: false,
            isNotice: false,
            isComment: true,
            tags: [{ tagId: 1, tag: 'TypeScript' }],
            publishedAt: new Date('2026-12-01T09:00:00Z'),
            status: 'published',
            excerpt: 'Content',
            readingMinutes: 1,
            commentCount: 4,
            hasDraft: false,
        } as never)
    })

    test('view=summary 는 본문을 빼고 요약 · 읽는 시간을 준다', async () => {
        const { composed } = createRecordingCompose(respondPostList)

        const result = await composed.postService.list({ ...LIST_QUERY, view: 'summary' }, { publicOnly: true })

        expect('description' in result.data[0]).toBe(false)
        expect(result.data[0]).toMatchObject({ excerpt: 'Content', readingMinutes: 1, commentCount: 4 })
    })

    test('태그 집계가 전체 테이블 파생 테이블이 아니라 게시글 상관 서브쿼리다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list(LIST_QUERY, { publicOnly: true })
        const listSql = findListQuery(queries).sql

        expect(listSql).not.toContain('post_tags_agg')
        expect(listSql).toContain('WHERE `post_tags`.`postId` = `posts`.`postId`')
        expect(listSql).toContain("JSON_OBJECT('tagId', `tags`.`tagId`, 'tag', `tags`.`tag`)")
        expect(listSql).toContain('COALESCE(')
    })

    test('댓글 수는 게시글 상관 서브쿼리로 센다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list(LIST_QUERY, { publicOnly: true })

        expect(findListQuery(queries).sql).toContain('(select COUNT(*) from `comments` where `comments`.`postId` = `posts`.`postId`)')
    })

    test('정렬은 발행 시각 · postId 내림차순이고 페이지네이션 파라미터가 그대로 전달된다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list({ ...LIST_QUERY, page: 3 }, { publicOnly: true })
        const listQuery = findListQuery(queries)

        expect(listQuery.sql).toContain('order by `posts`.`published_at` desc, `posts`.`postId` desc')
        expect(listQuery.params.slice(-2)).toEqual([12, 24])
    })

    test('tagId 필터는 목록·카운트 양쪽에 동일하게 적용된다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list({ ...LIST_QUERY, tagId: 5 }, { publicOnly: true })
        const countQuery = findCountQuery(queries)

        expect(countQuery.sql).toContain('`post_tags`')
        expect(countQuery.params).toContain(5)
        expect(findListQuery(queries).params).toContain(5)
    })
})

describe('composeBlog postDb.getPostList 공개 판정 (예약 · 초안 · 숨김 누출 방지)', () => {
    test('비admin 목록과 COUNT 에 공개 조건과 요청 시각이 같은 값으로 바인딩된다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)
        const before = new Date()

        await composed.postService.list(LIST_QUERY, { publicOnly: true })
        const after = new Date()
        const listQuery = findListQuery(queries)
        const countQuery = findCountQuery(queries)

        expect(listQuery.sql).toContain(PUBLIC_CONDITION_SQL)
        expect(countQuery.sql).toContain(PUBLIC_CONDITION_SQL)
        expect(listQuery.params.slice(0, 2)).toEqual([true, false])
        expect(countQuery.params.slice(0, 2)).toEqual([true, false])
        const listBound = expectBoundBetween(listQuery.params, before, after)
        expect(findBoundDatetimes(countQuery.params)).toEqual([listBound])
    })

    test('비admin 이 status · isPublished · isHide 를 보내도 공개 조건만 걸린다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list({ ...LIST_QUERY, status: 'revising', isPublished: false, isHide: true }, { publicOnly: true })
        const countQuery = findCountQuery(queries)

        expect(countQuery.sql).toContain(PUBLIC_CONDITION_SQL)
        expect(countQuery.sql).not.toContain('post_drafts')
        expect(countQuery.params.slice(0, 2)).toEqual([true, false])
        expect(findListQuery(queries).sql).not.toContain('`post_drafts`.`post_id` = `posts`.`postId`')
    })

    test('검색 · 태그 · 카테고리 · 공지 필터를 함께 걸어도 공개 조건이 빠지지 않는다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list({ ...LIST_QUERY, keyword: 'next', categoryId: 2, tagIds: [3], isNotice: true }, { publicOnly: true })

        expect(findListQuery(queries).sql).toContain(PUBLIC_CONDITION_SQL)
        expect(findCountQuery(queries).sql).toContain(PUBLIC_CONDITION_SQL)
    })

    test('admin 이 필터 없이 조회하면 조건이 없어 예약 · 초안 · 숨김 글도 포함된다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list(LIST_QUERY, { publicOnly: false })

        expect(findCountQuery(queries).sql).toBe('select COUNT(*) from `posts`')
        expect(findListQuery(queries).sql).not.toContain('`posts`.`published_at` <=')
    })

    test('admin 의 레거시 isPublished=true 는 발행 시각이 지난 글만 고르고(예약 글 제외) isHide 는 그대로 건다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)
        const before = new Date()

        await composed.postService.list({ ...LIST_QUERY, isPublished: true, isHide: false }, { publicOnly: false })
        const after = new Date()
        const listQuery = findListQuery(queries)
        const countQuery = findCountQuery(queries)
        const expected = '((`posts`.`isPublished` = ? and `posts`.`published_at` <= ?) and `posts`.`isHide` = ?)'

        expect(countQuery.sql).toBe(`select COUNT(*) from \`posts\` where ${expected}`)
        expect(listQuery.sql).toContain(`where ${expected}`)
        expect(countQuery.params[0]).toBe(true)
        expect(countQuery.params[2]).toBe(false)
        const bound = expectBoundBetween(countQuery.params, before, after)
        expect(findBoundDatetimes(listQuery.params)).toEqual([bound])
    })

    test('admin 의 레거시 isPublished=true 는 isHide 없이 와도 발행 시각 조건이 붙는다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list({ ...LIST_QUERY, isPublished: true }, { publicOnly: false })

        expect(findCountQuery(queries).sql).toBe('select COUNT(*) from `posts` where (`posts`.`isPublished` = ? and `posts`.`published_at` <= ?)')
        expect(findBoundDatetimes(findCountQuery(queries).params)).toHaveLength(1)
    })

    test('admin 의 레거시 isPublished=false 는 초안만 고르고 시각 조건이 없다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list({ ...LIST_QUERY, isPublished: false, isHide: true }, { publicOnly: false })
        const countQuery = findCountQuery(queries)

        expect(countQuery.sql).toBe('select COUNT(*) from `posts` where (`posts`.`isPublished` = ? and `posts`.`isHide` = ?)')
        expect(countQuery.params).toEqual([false, true])
    })

    test('admin 의 레거시 isHide 만 오면 숨김 여부만 건다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list({ ...LIST_QUERY, isHide: true }, { publicOnly: false })

        expect(findCountQuery(queries).sql).toBe('select COUNT(*) from `posts` where `posts`.`isHide` = ?')
        expect(findCountQuery(queries).params).toEqual([true])
    })

    test('admin 의 hasDraft 는 post_drafts 상관 서브쿼리이고 비admin 은 FALSE 상수다', async () => {
        const admin = createRecordingCompose(respondPostList)
        const visitor = createRecordingCompose(respondPostList)

        await admin.composed.postService.list(LIST_QUERY, { publicOnly: false })
        await visitor.composed.postService.list(LIST_QUERY, { publicOnly: true })

        expect(findListQuery(admin.queries).sql).toContain(
            'exists (select `post_id` from `post_drafts` where `post_drafts`.`post_id` = `posts`.`postId`) from `posts`',
        )
        expect(findListQuery(visitor.queries).sql).toContain('FALSE from `posts`')
        expect(findListQuery(visitor.queries).sql).not.toContain('post_drafts')
    })
})

describe('composeBlog postDb.getPostList 상태 필터 (admin)', () => {
    const listByStatus = async (status: 'all' | 'published' | 'scheduled' | 'draft' | 'hidden' | 'revising') => {
        const { composed, queries } = createRecordingCompose(respondPostList)
        await composed.postService.list({ ...LIST_QUERY, status, isPublished: false }, { publicOnly: false })
        return { listQuery: findListQuery(queries), countQuery: findCountQuery(queries) }
    }

    test('published 는 공개 조건과 같다', async () => {
        const { countQuery } = await listByStatus('published')

        expect(countQuery.sql).toContain(PUBLIC_CONDITION_SQL)
        expect(countQuery.params.slice(0, 2)).toEqual([true, false])
    })

    test('scheduled 는 공개 대상이지만 발행 시각이 미래이거나 비어 있는 글이다(표시 상태와 같은 판정)', async () => {
        const { countQuery } = await listByStatus('scheduled')

        expect(countQuery.sql).toContain(
            '`posts`.`isPublished` = ? and `posts`.`isHide` = ? and (`posts`.`published_at` is null or `posts`.`published_at` > ?)',
        )
        expect(countQuery.params.slice(0, 2)).toEqual([true, false])
        expect(findBoundDatetimes(countQuery.params)).toHaveLength(1)
    })

    test('draft 는 미발행 글이고 수정 시각 내림차순으로 정렬한다', async () => {
        const { listQuery, countQuery } = await listByStatus('draft')

        expect(countQuery.sql).toBe('select COUNT(*) from `posts` where `posts`.`isPublished` = ?')
        expect(countQuery.params).toEqual([false])
        expect(listQuery.sql).toContain('order by `posts`.`updated_at` desc, `posts`.`postId` desc')
    })

    test('hidden 은 시각과 무관하게 발행 + 숨김 글이다', async () => {
        const { countQuery } = await listByStatus('hidden')

        expect(countQuery.sql).toContain('(`posts`.`isPublished` = ? and `posts`.`isHide` = ?)')
        expect(countQuery.sql).not.toContain('published_at')
        expect(countQuery.params).toEqual([true, true])
    })

    test('revising 은 작업본이 있는 글이고 작업본 저장 시각 내림차순으로 정렬한다', async () => {
        const { listQuery, countQuery } = await listByStatus('revising')

        expect(countQuery.sql).toContain('exists (select `post_id` from `post_drafts` where `post_drafts`.`post_id` = `posts`.`postId`)')
        expect(listQuery.sql).toContain(
            'order by (select `saved_at` from `post_drafts` where `post_drafts`.`post_id` = `posts`.`postId`) desc, `posts`.`postId` desc',
        )
    })

    test('all 은 상태 조건이 없고 레거시 불리언도 무시한다', async () => {
        const { countQuery } = await listByStatus('all')

        expect(countQuery.sql).toBe('select COUNT(*) from `posts`')
    })
})

describe('composeBlog postDb.getPostList 다중 태그 · 검색', () => {
    test('tagMatch=any 는 post_tags EXISTS 이고 목록 · COUNT 양쪽에 걸린다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list({ ...LIST_QUERY, tagIds: [3, 7] }, { publicOnly: true })
        const expected = 'exists (select `postId` from `post_tags` where (`post_tags`.`postId` = `posts`.`postId` and `post_tags`.`tagId` in (?, ?)))'

        expect(findListQuery(queries).sql).toContain(expected)
        expect(findCountQuery(queries).sql).toContain(expected)
        expect(findCountQuery(queries).sql).not.toContain('left join')
    })

    test('tagMatch=all 은 COUNT(DISTINCT) 가 태그 수와 같은 글만 고른다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list({ ...LIST_QUERY, tagIds: [3, 7], tagMatch: 'all' }, { publicOnly: true })
        const expected =
            '(select COUNT(DISTINCT `tagId`) from `post_tags` where (`post_tags`.`postId` = `posts`.`postId` and `post_tags`.`tagId` in (?, ?))) = ?'
        const countQuery = findCountQuery(queries)

        expect(findListQuery(queries).sql).toContain(expected)
        expect(countQuery.sql).toContain(expected)
        expect(countQuery.params.slice(-3)).toEqual([3, 7, 2])
    })

    test('레거시 tagId 는 tagIds 에 합쳐지고 중복은 한 번만 센다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list({ ...LIST_QUERY, tagIds: [3, 7], tagId: 3, tagMatch: 'all' }, { publicOnly: true })

        expect(findCountQuery(queries).params.slice(-3)).toEqual([3, 7, 2])
    })

    test('검색은 제목 · 본문 · 태그 이름 세 갈래 OR 이고 와일드카드를 이스케이프한다', async () => {
        const { composed, queries } = createRecordingCompose(respondPostList)

        await composed.postService.list({ ...LIST_QUERY, keyword: '50%_off' }, { publicOnly: true })
        const expected =
            '(`posts`.`title` like ? or `posts`.`description` like ? or exists (select `post_tags`.`postId` from `post_tags` inner join `tags` on `post_tags`.`tagId` = `tags`.`tagId` where (`post_tags`.`postId` = `posts`.`postId` and `tags`.`tag` like ?)))'
        const countQuery = findCountQuery(queries)

        expect(findListQuery(queries).sql).toContain(expected)
        expect(countQuery.sql).toContain(expected)
        expect(countQuery.params.filter((param) => param === '%50\\%\\_off%')).toHaveLength(3)
    })
})

const PAST_PUBLISHED_AT = '2026-11-01 09:00:00'
const FUTURE_PUBLISHED_AT = '2999-01-01 00:00:00'

const createDetailRow = (overrides: { description?: string; publishedAt?: string | null; isPublished?: number; isHide?: number } = {}) => [
    10,
    2,
    'Tech',
    'Detail',
    overrides.description ?? 'Body',
    '2026-11-02 09:00:00',
    '2026-10-30 09:00:00',
    overrides.publishedAt === undefined ? PAST_PUBLISHED_AT : overrides.publishedAt,
    5,
    overrides.isPublished ?? 1,
    overrides.isHide ?? 0,
    0,
    1,
    [],
    2,
    0,
    3,
]

const isDetailQuery = (sqlText: string) => sqlText.includes('`posts`.`revision`')
const isPrevQuery = (sqlText: string) => sqlText.includes('`posts`.`published_at` < ?')
const isNextQuery = (sqlText: string) => sqlText.includes('`posts`.`published_at` > ?')

const createDetailResponder =
    (detailRow: unknown[], options: { assets?: unknown[][]; draft?: unknown[] } = {}) =>
    (sqlText: string) => {
        if (sqlText.startsWith('update')) return [{ insertId: 0, affectedRows: 1 }]
        if (isDetailQuery(sqlText)) return [detailRow]
        if (isPrevQuery(sqlText)) return [[9, 'Older', 2, 'Tech', '2026-10-01 09:00:00']]
        if (isNextQuery(sqlText)) return [[11, 'Newer', null, null, '2026-11-20 09:00:00']]
        if (sqlText.includes('from `image_assets`')) return options.assets ?? []
        if (sqlText.includes('from `post_drafts`')) return options.draft ? [options.draft] : []
        return []
    }

describe('composeBlog postDb 상세 · 이웃 글', () => {
    test('공개 글은 이웃 글 두 쿼리를 공개 조건 + (발행 시각, postId) 기준으로 조회하고 조회수를 올린다', async () => {
        const { composed, queries } = createRecordingCompose(createDetailResponder(createDetailRow()))

        const result = await composed.postService.getById(10, { publicOnly: true })
        const prevQuery = queries.find((query) => isPrevQuery(query.sql))!
        const nextQuery = queries.find((query) => isNextQuery(query.sql))!

        expect(prevQuery.sql).toContain(PUBLIC_CONDITION_SQL)
        expect(prevQuery.sql).toContain('(`posts`.`published_at` < ? or (`posts`.`published_at` = ? and `posts`.`postId` < ?))')
        expect(prevQuery.sql).toContain('order by `posts`.`published_at` desc, `posts`.`postId` desc limit ?')
        expect(nextQuery.sql).toContain(PUBLIC_CONDITION_SQL)
        expect(nextQuery.sql).toContain('(`posts`.`published_at` > ? or (`posts`.`published_at` = ? and `posts`.`postId` > ?))')
        expect(nextQuery.sql).toContain('order by `posts`.`published_at` asc, `posts`.`postId` asc limit ?')
        expect(prevQuery.params).toContain('2026-11-01 09:00:00.000')
        expect(prevQuery.params).toContain(10)
        expect(queries.some((query) => query.sql.startsWith('update `posts` set `views`'))).toBe(true)
        expect(result!.prev).toEqual({
            postId: 9,
            title: 'Older',
            categoryId: 2,
            categoryName: 'Tech',
            publishedAt: new Date('2026-10-01T09:00:00Z'),
        })
        expect(result!.next).toEqual({
            postId: 11,
            title: 'Newer',
            categoryId: null,
            categoryName: null,
            publishedAt: new Date('2026-11-20T09:00:00Z'),
        })
        expect(result!.post).toMatchObject({ postId: 10, status: 'published', commentCount: 2, hasDraft: false })
        expect('revision' in result!.post).toBe(false)
    })

    test('비admin 에게 발행 시각이 미래인 글은 없는 글이고 이웃 · 조회수 쿼리를 보내지 않는다', async () => {
        const { composed, queries } = createRecordingCompose(createDetailResponder(createDetailRow({ publishedAt: FUTURE_PUBLISHED_AT })))

        const result = await composed.postService.getById(10, { publicOnly: true })

        expect(result).toBeNull()
        expect(queries).toHaveLength(1)
    })

    test('비admin 에게 초안 · 숨김 글은 없는 글이다', async () => {
        const draft = createRecordingCompose(createDetailResponder(createDetailRow({ isPublished: 0, publishedAt: null })))
        const hidden = createRecordingCompose(createDetailResponder(createDetailRow({ isHide: 1 })))

        expect(await draft.composed.postService.getById(10, { publicOnly: true })).toBeNull()
        expect(await hidden.composed.postService.getById(10, { publicOnly: true })).toBeNull()
        expect(draft.queries).toHaveLength(1)
        expect(hidden.queries).toHaveLength(1)
    })

    test('admin 은 예약 글을 보되 이웃은 비우고 조회수를 올리지 않는다', async () => {
        const { composed, queries } = createRecordingCompose(createDetailResponder(createDetailRow({ publishedAt: FUTURE_PUBLISHED_AT })))

        const result = await composed.postService.getById(10, { publicOnly: false })

        expect(result!.post.status).toBe('scheduled')
        expect(result!.prev).toBeNull()
        expect(result!.next).toBeNull()
        expect(queries).toHaveLength(1)
        expect(queries[0].sql).toContain('exists (select `post_id` from `post_drafts`')
    })

    test('본문 이미지는 공개 접두를 뗀 키로 image_assets 를 한 번에 찾고 크기를 아는 것만 돌려준다', async () => {
        const description = [
            '![a](https://cdn.test/a.webp)',
            '<img src="https://cdn.test/blog/b.webp">',
            '![c](https://other.test/c.webp)',
            '![d](https://cdn.test/d.webp)',
        ].join('\n')
        const assets = [
            ['a.webp', 800, 600],
            ['blog/b.webp', 1200, 900],
            ['d.webp', null, null],
        ]
        const { composed, queries } = createRecordingCompose(createDetailResponder(createDetailRow({ description }), { assets }))

        const result = await composed.postService.getById(10, { publicOnly: true })
        const assetQueries = queries.filter((query) => query.sql.includes('from `image_assets`'))

        expect(assetQueries).toHaveLength(1)
        expect(assetQueries[0].sql).toContain('`image_assets`.`r2_key` in (?, ?, ?)')
        expect(assetQueries[0].params).toEqual(['a.webp', 'blog/b.webp', 'd.webp'])
        expect(result!.post.images).toEqual([
            { url: 'https://cdn.test/a.webp', width: 800, height: 600 },
            { url: 'https://cdn.test/blog/b.webp', width: 1200, height: 900 },
        ])
    })

    test('본문에 공개 이미지가 없으면 image_assets 를 조회하지 않는다', async () => {
        const { composed, queries } = createRecordingCompose(
            createDetailResponder(createDetailRow({ description: '![x](https://other.test/x.png)' })),
        )

        const result = await composed.postService.getById(10, { publicOnly: true })

        expect(result!.post.images).toEqual([])
        expect(queries.some((query) => query.sql.includes('image_assets'))).toBe(false)
    })
})

describe('composeBlog postDb 피드 · 상태별 개수 · 편집 조회', () => {
    test('피드는 공개 조건 · 발행 시각 내림차순 · 본문 앞 4000자만 읽는다', async () => {
        const { composed, queries } = createRecordingCompose(() => [
            [5, 'Feed', 2, 'Tech', [{ tagId: 1, tag: 'TypeScript' }], '2026-11-02 09:00:00', '2026-11-01 09:00:00', '# Title\n\nBody text'],
        ])
        const before = new Date()

        const posts = await composed.postService.listFeed({ limit: 50 })
        const after = new Date()

        expect(queries).toHaveLength(1)
        expect(queries[0].sql).toContain('LEFT(`posts`.`description`, ?)')
        expect(queries[0].sql).not.toContain('`posts`.`description` from')
        expect(queries[0].sql).toContain(`where (${PUBLIC_CONDITION_SQL})`)
        expect(queries[0].sql).toContain('order by `posts`.`published_at` desc, `posts`.`postId` desc limit ?')
        expect(queries[0].params[0]).toBe(4000)
        expect(queries[0].params.slice(1, 3)).toEqual([true, false])
        expect(queries[0].params.at(-1)).toBe(50)
        expectBoundBetween(queries[0].params, before, after)
        expect(posts).toEqual([
            {
                postId: 5,
                title: 'Feed',
                excerpt: 'Title Body text',
                categoryId: 2,
                categoryName: 'Tech',
                tags: [{ tagId: 1, tag: 'TypeScript' }],
                updatedAt: new Date('2026-11-02T09:00:00Z'),
                publishedAt: new Date('2026-11-01T09:00:00Z'),
            },
        ])
    })

    test('상태별 개수는 한 쿼리의 조건부 COUNT 다섯 개로 센다', async () => {
        const { composed, queries } = createRecordingCompose(() => [[40, 2, 3, 1, 4]])
        const before = new Date()

        const counts = await composed.postService.countByStatus()
        const after = new Date()

        expect(queries).toHaveLength(1)
        expect(queries[0].sql.match(/COUNT\(CASE WHEN/g)).toHaveLength(5)
        expect(queries[0].sql).toContain('`posts`.`published_at` <= ?')
        expect(queries[0].sql).toContain('`posts`.`published_at` > ?')
        expect(queries[0].sql).toContain('exists (select `post_id` from `post_drafts`')
        expect(new Set(findBoundDatetimes(queries[0].params)).size).toBe(1)
        expectBoundBetween(queries[0].params, before, after)
        expect(counts).toEqual({ published: 40, scheduled: 2, draft: 3, hidden: 1, revising: 4 })
    })

    test('편집 조회는 작업본을 함께 읽고 조회수를 올리지 않는다', async () => {
        const draft = ['Draft title', 'Draft body', null, [3], 0, 0, 1, 4, 2, '2026-12-10 09:00:00']
        const { composed, queries } = createRecordingCompose(createDetailResponder(createDetailRow(), { draft }))

        const result = await composed.postService.getEditorState(10)

        expect(queries.some((query) => query.sql.startsWith('update'))).toBe(false)
        expect(queries.find((query) => query.sql.includes('from `post_drafts` where'))!.params).toContain(10)
        expect(result!.revision).toBe('3.4')
        expect(result!.draft).toEqual({
            title: 'Draft title',
            description: 'Draft body',
            categoryId: null,
            tagIds: [3],
            isNotice: false,
            isHide: false,
            isComment: true,
            savedAt: new Date('2026-12-10T09:00:00Z'),
            revision: 4,
            baseRevision: 2,
            isStale: true,
        })
    })
})

describe('composeBlog postDb.getPostById / getPostIdById', () => {
    test('상세 조회도 상관 서브쿼리 한 번으로 태그를 집계한다', async () => {
        const { composed, queries } = createRecordingCompose(() => [[...POST_LIST_ROW, 0]])

        const post = await composed.postService.getByIdWithoutView(1, { publicOnly: false })

        expect(queries).toHaveLength(1)
        expect(queries[0].sql).not.toContain('post_tags_agg')
        expect(queries[0].sql).toContain('WHERE `post_tags`.`postId` = `posts`.`postId`')
        expect(post!.tags).toEqual([{ tagId: 1, tag: 'TypeScript' }])
    })

    test('수정은 트랜잭션에서 글 행만 잠가 읽고 없으면 쓰지 않고 null 이다', async () => {
        const { composed, queries, stats } = createRecordingCompose(() => [])

        const result = await composed.postService.update(999, { title: 'Updated' })

        expect(result).toBeNull()
        expect(stats().transactionCalls).toBe(1)
        expect(queries).toHaveLength(1)
        expect(queries[0].sql).not.toContain('JSON_ARRAYAGG')
        expect(queries[0].sql).not.toContain('left join')
        expect(queries[0].sql).toContain('for update')
        expect(queries[0].params).toEqual([999, 1])
    })

    test('삭제 전 존재 확인도 경량 쿼리를 쓴다', async () => {
        const { composed, queries } = createRecordingCompose(() => [])

        const result = await composed.postService.delete(999)

        expect(result).toBeNull()
        expect(queries).toHaveLength(1)
        expect(queries[0].sql).not.toContain('JSON_ARRAYAGG')
    })
})

describe('composeBlog adminDb.getAllPosts', () => {
    test('발행 시각 · 작업본 여부를 읽고 상태를 파생해 기존 필드 뒤에 붙인다', async () => {
        const { composed, queries } = createRecordingCompose(() => [
            [1, 2, 'Tech', 'Public', 1, 0, '2026-10-01 09:00:00', '2026-10-01 09:00:00', 1],
            [2, null, null, 'Draft', 0, 0, '2026-12-01 09:00:00', null, 0],
            [3, 2, 'Tech', 'Scheduled', 1, 0, '2026-12-02 09:00:00', FUTURE_PUBLISHED_AT, 0],
        ])

        const posts = await composed.adminDb.getAllPosts()

        expect(queries[0].sql).toContain('`posts`.`published_at`')
        expect(queries[0].sql).toContain('exists (select `post_id` from `post_drafts`')
        expect(Object.keys(posts[0])).toEqual([
            'postId',
            'categoryId',
            'categoryName',
            'title',
            'isPublished',
            'isHide',
            'createdAt',
            'publishedAt',
            'hasDraft',
            'status',
        ])
        expect(posts.map((post) => [post.status, post.hasDraft])).toEqual([
            ['published', true],
            ['draft', false],
            ['scheduled', false],
        ])
    })
})

const respondMessages = (sqlText: string) => {
    if (sqlText.includes('COUNT(*)')) return [[2]]
    if (sqlText.includes('`message_images`'))
        return [
            ['m1', 'img-1', 'a.webp', 'image/webp', 10, 20],
            ['m2', 'img-2', 'b.webp', 'image/webp', null, null],
            ['m1', 'img-3', 'c.webp', 'image/webp', null, null],
        ]
    return [
        ['m1', 'u1', 'hello', null, null, null, null, null, 'User One', null],
        ['m2', 'u1', 'world', null, null, null, null, null, 'User One', null],
    ]
}

describe('composeBlog messageDb.getMessagesByUserId', () => {
    test('목록·총 개수는 병렬로, 이미지는 한 번의 IN 조회로 가져온다', async () => {
        const { composed, queries, stats } = createRecordingCompose(respondMessages)

        await composed.messageService.list('u1', 1, 10)

        expect(queries).toHaveLength(3)
        expect(stats().maxInFlight).toBe(2)
        const imageQueries = queries.filter((query) => query.sql.includes('`message_images`'))
        expect(imageQueries).toHaveLength(1)
        expect(imageQueries[0].sql).toContain('in (?, ?)')
        expect(imageQueries[0].params).toContain('m1')
        expect(imageQueries[0].params).toContain('m2')
    })

    test('일괄 조회 결과가 메시지별 이미지 배열로 그대로 매핑된다', async () => {
        const { composed } = createRecordingCompose(respondMessages)

        const result = await composed.messageService.list('u1', 1, 10)

        expect(Object.keys(result.content[0])).toEqual([
            'id',
            'userId',
            'body',
            'replyToId',
            'retweetOfId',
            'createdAt',
            'updatedAt',
            'deletedAt',
            'images',
            'user',
        ])
        expect(Object.keys(result.content[0].images[0])).toEqual(['id', 'url', 'mimeType', 'width', 'height'])
        expect(result.content[0].images).toEqual([
            { id: 'img-1', url: 'https://blogimg.gumyo.net/a.webp', mimeType: 'image/webp', width: 10, height: 20 },
            { id: 'img-3', url: 'https://blogimg.gumyo.net/c.webp', mimeType: 'image/webp', width: null, height: null },
        ])
        expect(result.content[1].images).toEqual([
            { id: 'img-2', url: 'https://blogimg.gumyo.net/b.webp', mimeType: 'image/webp', width: null, height: null },
        ])
        expect(result.totalElements).toBe(2)
        expect(result.totalPages).toBe(1)
        expect(result.prev).toBeNull()
        expect(result.next).toBeNull()
    })

    test('메시지가 없으면 이미지 쿼리를 보내지 않는다', async () => {
        const { composed, queries } = createRecordingCompose((sqlText) => (sqlText.includes('COUNT(*)') ? [[0]] : []))

        const result = await composed.messageService.list('u1', 1, 10)

        expect(result.content).toEqual([])
        expect(queries).toHaveLength(2)
        expect(queries.some((query) => query.sql.includes('`message_images`'))).toBe(false)
    })
})

describe('composeBlog categoryDb / tagDb 생성', () => {
    test('카테고리 생성은 재조회 없이 삽입된 행을 그대로 반환한다', async () => {
        const { composed, queries } = createRecordingCompose(() => [{ insertId: 7, affectedRows: 1 }])

        const result = await composed.categoryDb.createCategory('DevOps')

        expect(queries).toHaveLength(1)
        expect(Object.keys(result)).toEqual(['categoryId', 'category', 'isHide'])
        expect(result).toEqual({ categoryId: 7, category: 'DevOps', isHide: false })
    })

    test('태그 생성은 재조회 없이 삽입된 행을 그대로 반환한다', async () => {
        const { composed, queries } = createRecordingCompose(() => [{ insertId: 9, affectedRows: 1 }])

        const result = await composed.tagDb.createTag('TypeScript')

        expect(queries).toHaveLength(1)
        expect(Object.keys(result)).toEqual(['tagId', 'tag'])
        expect(result).toEqual({ tagId: 9, tag: 'TypeScript' })
    })
})

describe('composeBlog messageDb.getUserProfile', () => {
    test('공개 프로필 조회는 email 을 SELECT 하지 않고 서비스 결과에도 없다', async () => {
        const { composed, queries } = createRecordingCompose(() => [['user-1', 'Name', null, 2, 3]])

        const profile = await composed.messageService.getUserProfile('user-1')

        expect(queries[0].sql).not.toContain('email')
        expect(profile).toEqual({ id: 'user-1', name: 'Name', image: null, followersCount: 2, followingCount: 3 })
    })
})

describe('composeBlog categoryDb / tagDb 공개 글 수', () => {
    const PUBLIC_COUNT_CONDITION_SQL = '(`posts`.`isPublished` = ? and `posts`.`isHide` = ? and `posts`.`published_at` <= ?)'

    test('카테고리 글 수는 공개 조건과 요청 시각을 건 상관 서브쿼리이고 숨긴 카테고리는 빠진다', async () => {
        const { composed, queries } = createRecordingCompose(() => [
            [1, 'Tech', 0, 3],
            [2, 'Empty', 0, 0],
        ])
        const before = new Date()

        const result = await composed.categoryDb.getCategoryList()
        const after = new Date()

        expect(queries).toHaveLength(1)
        expect(queries[0].sql).toBe(
            `select \`categoryId\`, \`category\`, \`isHide\`, (select COUNT(*) from \`posts\` where (\`posts\`.\`categoryId\` = \`categories\`.\`categoryId\` and ${PUBLIC_COUNT_CONDITION_SQL})) from \`categories\` where \`categories\`.\`isHide\` = ?`,
        )
        expect(queries[0].params.slice(0, 2)).toEqual([true, false])
        expect(queries[0].params[3]).toBe(false)
        expectBoundBetween(queries[0].params, before, after)
        expect(Object.keys(result[0])).toEqual(['categoryId', 'category', 'isHide', 'postCount'])
        expect(result).toEqual([
            { categoryId: 1, category: 'Tech', isHide: false, postCount: 3 },
            { categoryId: 2, category: 'Empty', isHide: false, postCount: 0 },
        ])
    })

    test('태그 글 수는 post_tags ⨝ posts 를 공개 조건으로만 센다', async () => {
        const { composed, queries } = createRecordingCompose(() => [[1, 'TypeScript', 4]])
        const before = new Date()

        const result = await composed.tagDb.getTagList({ publicOnly: false })
        const after = new Date()

        expect(queries).toHaveLength(1)
        expect(queries[0].sql).toBe(
            `select \`tagId\`, \`tag\`, (select COUNT(*) from \`post_tags\` inner join \`posts\` on \`post_tags\`.\`postId\` = \`posts\`.\`postId\` where (\`post_tags\`.\`tagId\` = \`tags\`.\`tagId\` and ${PUBLIC_COUNT_CONDITION_SQL})) from \`tags\``,
        )
        expect(queries[0].params.slice(0, 2)).toEqual([true, false])
        expectBoundBetween(queries[0].params, before, after)
        expect(Object.keys(result[0])).toEqual(['tagId', 'tag', 'postCount'])
        expect(result).toEqual([{ tagId: 1, tag: 'TypeScript', postCount: 4 }])
    })

    test('공개 범위 태그 목록은 공개 글이 하나 이상 붙은 태그만 고르고 글 수와 같은 요청 시각을 쓴다', async () => {
        const { composed, queries } = createRecordingCompose(() => [[1, 'TypeScript', 4]])

        await composed.tagDb.getTagList({ publicOnly: true })

        const tagSubqueryCondition = `(\`post_tags\`.\`tagId\` = \`tags\`.\`tagId\` and ${PUBLIC_COUNT_CONDITION_SQL})`
        expect(queries[0].sql).toEndWith(
            `from \`tags\` where exists (select \`post_tags\`.\`postId\` from \`post_tags\` inner join \`posts\` on \`post_tags\`.\`postId\` = \`posts\`.\`postId\` where ${tagSubqueryCondition})`,
        )
        const [countBound, existsBound] = findBoundDatetimes(queries[0].params)
        expect(existsBound).toBe(countBound)
    })
})

const COMMENT_TARGET_PUBLIC_ROW = [1, 1, 0, PAST_PUBLISHED_AT]
const COMMENT_ROWS = [
    [1, 10, 'author-1', '비밀 원문', '2026-11-02 09:00:00', '2026-11-02 09:00:00', 1, 'Author', null],
    [2, 10, 'author-2', '공개 댓글', '2026-11-01 09:00:00', '2026-11-01 09:00:00', 0, null, null],
]

const respondComments = (targetRow: unknown[] | null) => (sqlText: string) => {
    if (sqlText.startsWith('insert')) return [{ insertId: 5, affectedRows: 1 }]
    if (sqlText.includes('from `comments`')) return COMMENT_ROWS
    if (sqlText.includes('from `posts`')) return targetRow ? [targetRow] : []
    return []
}

describe('composeBlog commentDb 공개 판정 · 마스킹', () => {
    test('댓글 대상 글은 isComment 와 공개 판정 컬럼을 한 쿼리로 읽는다', async () => {
        const { composed, queries } = createRecordingCompose(respondComments(COMMENT_TARGET_PUBLIC_ROW))

        const result = await composed.commentService.create(
            { userId: 'user-1', isAdmin: false },
            { postId: 10, comment: '안녕하세요', isHide: false },
        )

        expect(result).toEqual({ success: true, commentId: 5 })
        expect(queries[0].sql).toBe('select `isComment`, `isPublished`, `isHide`, `published_at` from `posts` where `posts`.`postId` = ? limit ?')
        expect(queries[0].params).toEqual([10, 1])
        expect(queries[1].sql.startsWith('insert into `comments`')).toBe(true)
    })

    test('게시글이 없으면 댓글 생성이 post_not_found 로 막힌다', async () => {
        const { composed, queries } = createRecordingCompose(respondComments(null))

        const result = await composed.commentService.create(
            { userId: 'user-1', isAdmin: false },
            { postId: 999, comment: '안녕하세요', isHide: false },
        )

        expect(result).toEqual({ success: false, reason: 'post_not_found' })
        expect(queries).toHaveLength(1)
    })

    test('발행 시각이 미래인 글은 비admin 의 댓글 작성 · 목록이 막히고 댓글을 읽거나 쓰지 않는다', async () => {
        const { composed, queries } = createRecordingCompose(respondComments([1, 1, 0, FUTURE_PUBLISHED_AT]))
        const viewer = { userId: 'user-1', isAdmin: false }

        const created = await composed.commentService.create(viewer, { postId: 10, comment: '안녕하세요', isHide: false })
        const listed = await composed.commentService.listByPostId(10, null)

        expect(created).toEqual({ success: false, reason: 'post_not_found' })
        expect(listed).toBeNull()
        expect(queries.every((query) => query.sql.startsWith('select `isComment`'))).toBe(true)
    })

    test('isComment 가 false 인 공개 글이면 comment_disabled 로 막힌다', async () => {
        const { composed } = createRecordingCompose(respondComments([0, 1, 0, PAST_PUBLISHED_AT]))

        const result = await composed.commentService.create(
            { userId: 'user-1', isAdmin: false },
            { postId: 10, comment: '안녕하세요', isHide: false },
        )

        expect(result).toEqual({ success: false, reason: 'comment_disabled' })
    })

    test('목록 쿼리는 원문을 읽고 서비스가 보는 사람 기준으로 비밀 댓글을 가린다', async () => {
        const guest = createRecordingCompose(respondComments(COMMENT_TARGET_PUBLIC_ROW))
        const author = createRecordingCompose(respondComments(COMMENT_TARGET_PUBLIC_ROW))

        const guestComments = await guest.composed.commentService.listByPostId(10, null)
        const authorComments = await author.composed.commentService.listByPostId(10, { userId: 'author-1', isAdmin: false })
        const commentQuery = guest.queries.find((query) => query.sql.includes('from `comments`'))!

        expect(commentQuery.sql).toContain('`comments`.`comment`')
        expect(commentQuery.sql).toContain('order by `comments`.`created_at` desc, `comments`.`commentId` desc')
        expect(guestComments!.map((comment) => comment.comment)).toEqual(['', '공개 댓글'])
        expect(authorComments!.map((comment) => comment.comment)).toEqual(['비밀 원문', '공개 댓글'])
        expect(guestComments![1].userName).toBe('')
    })

    test('admin 은 글 상태를 조회하지 않고 원문 목록을 받는다', async () => {
        const { composed, queries } = createRecordingCompose(respondComments(null))

        const comments = await composed.commentService.listByPostId(10, { userId: 'admin-1', isAdmin: true })

        expect(queries).toHaveLength(1)
        expect(comments!.map((comment) => comment.comment)).toEqual(['비밀 원문', '공개 댓글'])
    })
})

describe('composeBlog messageDb 이미지 작성 순서', () => {
    const MESSAGE_IMAGE_ORDER_SQL =
        'order by `message_images`.`messageId`, `message_images`.`order` IS NULL, `message_images`.`order`, `message_images`.`imageId`'

    test('목록의 이미지 일괄 조회는 메시지 · 작성 순서(order, NULL 은 뒤) · imageId 순으로 정렬한다', async () => {
        const { composed, queries } = createRecordingCompose(respondMessages)

        await composed.messageService.list('u1', 1, 10)
        const imageQuery = queries.find((query) => query.sql.includes('`message_images`'))!

        expect(imageQuery.sql).toContain(MESSAGE_IMAGE_ORDER_SQL)
        expect(imageQuery.sql).not.toContain('order by `message_images`.`messageId`, `message_images`.`imageId`')
    })

    test('단건 조회(getMessageById)도 같은 순서로 이미지를 읽는다', async () => {
        const { composed, queries } = createRecordingCompose((sqlText) => {
            if (sqlText.startsWith('update')) return [{ affectedRows: 1, insertId: 0 }]
            if (sqlText.includes('`message_images`')) return [['img-1', 'a.webp', 'image/webp', 10, 20]]
            return [['m1', 'u1', 'hello', null, null, '2026-11-01 09:00:00', '2026-11-01 09:00:00', null, 'User One', null]]
        })

        const result = await composed.messageService.delete('m1', 'u1')
        const imageQuery = queries.find((query) => query.sql.includes('`message_images`'))!

        expect(result).toEqual({ success: true, id: 'm1' })
        expect(imageQuery.sql).toContain(MESSAGE_IMAGE_ORDER_SQL)
    })
})

describe('composeBlog toolService', () => {
    test('숨기지 않은 TOOLS 를 sort_order · id 오름차순으로 읽는다', async () => {
        const { composed, queries } = createRecordingCompose(() => [
            [1, 'storage', '스토리지', 'https://storage.gumyo.net', 'box', 10],
            [2, 'mail', '개인 메일함', 'https://mail.gumyo.net', 'mail', 20],
        ])

        const tools = await composed.toolService.listPublic()

        expect(queries).toHaveLength(1)
        expect(queries[0].sql).toBe(
            'select `id`, `slug`, `label`, `href`, `icon`, `sort_order` from `site_tools` where (`site_tools`.`is_hide` = ? and `site_tools`.`section` = ?) order by `site_tools`.`sort_order` asc, `site_tools`.`id` asc',
        )
        expect(queries[0].params).toEqual([false, 'tools'])
        expect(tools).toEqual([
            { id: 1, slug: 'storage', label: '스토리지', href: 'https://storage.gumyo.net', icon: 'box', sortOrder: 10 },
            { id: 2, slug: 'mail', label: '개인 메일함', href: 'https://mail.gumyo.net', icon: 'mail', sortOrder: 20 },
        ])
    })
})

const SITE_LINK_COLUMNS_SQL = 'select `id`, `slug`, `section`, `label`, `href`, `icon`, `sort_order`, `is_hide` from `site_tools`'
const SITE_LINK_ORDER_SQL = 'order by `site_tools`.`sort_order` asc, `site_tools`.`id` asc'

describe('composeBlog siteLinkService', () => {
    test('공개 조회는 숨기지 않은 행을 구역 구분 없이 sort_order · id 오름차순으로 읽는다', async () => {
        const { composed, queries } = createRecordingCompose(() => [
            [1, 'github', 'about', '깃허브', 'https://github.com/B-HS', 'github', 10],
            [2, 'storage', 'tools', '스토리지', 'https://storage.gumyo.net', 'box', 10],
        ])

        const result = await composed.siteLinkService.listPublic()

        expect(queries).toHaveLength(1)
        expect(queries[0].sql).toBe(
            'select `id`, `slug`, `section`, `label`, `href`, `icon`, `sort_order` from `site_tools` where `site_tools`.`is_hide` = ? ' +
                SITE_LINK_ORDER_SQL,
        )
        expect(queries[0].params).toEqual([false])
        expect(result.about.map((link) => link.slug)).toEqual(['github'])
        expect(result.tools.map((link) => link.slug)).toEqual(['storage'])
    })

    test('관리자 조회는 숨김을 포함한 전체를 읽는다', async () => {
        const { composed, queries } = createRecordingCompose(() => [[1, 'github', 'about', '깃허브', 'https://github.com/B-HS', 'github', 10, 1]])

        const result = await composed.siteLinkService.getAdmin()

        expect(queries[0].sql).toBe(`${SITE_LINK_COLUMNS_SQL} ${SITE_LINK_ORDER_SQL}`)
        expect(result.about[0].isHide).toBe(true)
    })

    test('저장은 한 트랜잭션에서 전체 행을 FOR UPDATE 로 잠근 뒤 쓴다', async () => {
        const lockedRow = {
            id: 1,
            slug: 'github',
            section: 'about',
            label: '깃허브',
            href: 'https://github.com/B-HS',
            icon: 'github',
            sortOrder: 10,
            isHide: false,
        }
        const { composed, queries, stats } = createRecordingCompose((sqlText) => {
            if (sqlText.startsWith('select')) return [[1, 'github', 'about', '깃허브', 'https://github.com/B-HS', 'github', 10, 0]]
            return [{ affectedRows: 1, insertId: 0 }]
        })

        await composed.siteLinkService.replaceAll({
            version: createSiteLinkVersion([lockedRow]),
            about: [{ id: 1, label: '깃허브', href: 'https://github.com/B-HS', icon: 'github', isHide: true }],
            tools: [],
        })

        expect(stats().transactionCalls).toBe(1)
        expect(queries[0].sql).toBe(`${SITE_LINK_COLUMNS_SQL} ${SITE_LINK_ORDER_SQL} for update`)
        expect(queries[1].sql).toBe(
            'update `site_tools` set `section` = ?, `label` = ?, `href` = ?, `icon` = ?, `sort_order` = ?, `is_hide` = ?, `updated_at` = ? where `site_tools`.`id` = ?',
        )
        expect(queries[1].params.at(-1)).toBe(1)
        expect(queries[2].sql).toBe(`${SITE_LINK_COLUMNS_SQL} ${SITE_LINK_ORDER_SQL}`)
        expect(queries).toHaveLength(3)
    })
})

const SITE_PROFILE_SELECT_SQL =
    'select `name`, `handle`, `role_label`, `tagline`, `log_bio`, `started_on`, `location` from `site_profile` where `site_profile`.`id` = ?'
const SITE_PROFILE_DB_ROW = ['Hyunseok Byun', '@B-HS', 'Frontend Developer', '잡식성 개발자', 'テッテレー', '2023-04-01', 'South Korea @ Seoul']
const SITE_PROFILE_VALUES = {
    name: 'Hyunseok Byun',
    handle: '@B-HS',
    roleLabel: 'Frontend Developer',
    tagline: '잡식성 개발자',
    logBio: 'テッテレー',
    startedOn: '2023-04-01',
    location: 'South Korea @ Seoul',
}

describe('composeBlog siteSettingsService', () => {
    test('저장은 한 트랜잭션에서 site_profile, site_tools 순서로 FOR UPDATE 로 잠근 뒤 프로필을 고친다', async () => {
        const lockedLink = {
            id: 1,
            slug: 'github',
            section: 'about',
            label: '깃허브',
            href: 'https://github.com/B-HS',
            icon: 'github',
            sortOrder: 10,
            isHide: false,
        }
        const { composed, queries, stats } = createRecordingCompose((sqlText) => {
            if (sqlText.includes('from `site_profile`')) return [SITE_PROFILE_DB_ROW]
            if (sqlText.startsWith('select')) return [[1, 'github', 'about', '깃허브', 'https://github.com/B-HS', 'github', 10, 0]]
            return [{ affectedRows: 1, insertId: 0 }]
        })

        await composed.siteSettingsService.replaceAll({
            version: createSiteSettingsVersion(SITE_PROFILE_VALUES, [lockedLink]),
            profile: { ...SITE_PROFILE_VALUES, startedOn: null },
            about: [{ id: 1, label: '깃허브', href: 'https://github.com/B-HS', icon: 'github', isHide: false }],
            tools: [],
        })

        expect(stats().transactionCalls).toBe(1)
        expect(queries[0].sql).toBe(`${SITE_PROFILE_SELECT_SQL} for update`)
        expect(queries[0].params).toEqual([1])
        expect(queries[1].sql).toBe(`${SITE_LINK_COLUMNS_SQL} ${SITE_LINK_ORDER_SQL} for update`)
        expect(queries[2].sql).toBe(
            'update `site_profile` set `name` = ?, `handle` = ?, `role_label` = ?, `tagline` = ?, `log_bio` = ?, `started_on` = ?, `location` = ?, `updated_at` = ? where `site_profile`.`id` = ?',
        )
        expect(queries[2].params[5]).toBeNull()
        expect(queries[2].params.at(-1)).toBe(1)
        expect(queries.slice(3).map((query) => query.sql)).toEqual([SITE_PROFILE_SELECT_SQL, `${SITE_LINK_COLUMNS_SQL} ${SITE_LINK_ORDER_SQL}`])
    })

    test('프로필 행이 없으면 id 1 로 INSERT 한다', async () => {
        const { composed, queries } = createRecordingCompose((sqlText) => {
            if (sqlText.includes('from `site_profile`')) return []
            if (sqlText.startsWith('select')) return []
            return [{ affectedRows: 1, insertId: 0 }]
        })

        await composed.siteSettingsService.replaceAll({
            version: createSiteSettingsVersion(null, []),
            profile: SITE_PROFILE_VALUES,
            about: [],
            tools: [],
        })

        expect(queries[2].sql).toBe(
            'insert into `site_profile` (`id`, `name`, `handle`, `role_label`, `tagline`, `log_bio`, `started_on`, `location`, `created_at`, `updated_at`) values (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)',
        )
        expect(queries[2].params.slice(0, 8)).toEqual([1, ...SITE_PROFILE_DB_ROW])
    })
})

describe('composeBlog postService.getByIdWithoutView 공개 조회(썸네일)', () => {
    test('publicOnly 면 예약 · 초안 · 숨김 글은 null 이고 공개 글은 행을 준다', async () => {
        const rows = {
            published: createDetailRow(),
            scheduled: createDetailRow({ publishedAt: FUTURE_PUBLISHED_AT }),
            draft: createDetailRow({ isPublished: 0, publishedAt: null }),
            hidden: createDetailRow({ isHide: 1 }),
        }
        const lookup = async (row: unknown[]) =>
            createRecordingCompose(createDetailResponder(row)).composed.postService.getByIdWithoutView(10, { publicOnly: true })

        expect((await lookup(rows.published))!.title).toBe('Detail')
        expect(await lookup(rows.scheduled)).toBeNull()
        expect(await lookup(rows.draft)).toBeNull()
        expect(await lookup(rows.hidden)).toBeNull()
    })

    test('publicOnly: false 를 명시해야 상태와 무관하게 행을 주고 조회수를 올리지 않는다', async () => {
        const { composed, queries } = createRecordingCompose(createDetailResponder(createDetailRow({ publishedAt: FUTURE_PUBLISHED_AT })))

        const post = await composed.postService.getByIdWithoutView(10, { publicOnly: false })

        expect(post!.postId).toBe(10)
        expect(queries).toHaveLength(1)
    })
})

const LOCKED_DRAFT_POST_ROW = [7, '제목', '본문', 2, 0, 0, 0, 1, null, 3]
const LOCKED_SCHEDULED_POST_ROW = [7, '제목', '본문', 2, 1, 0, 0, 1, '2100-01-01 00:00:00', 3]
const LOCKED_PUBLISHED_POST_ROW = [7, '제목', '본문', 2, 1, 0, 0, 1, '2000-01-01 00:00:00', 3]
const LOCKED_DRAFT_ROW = ['작업본', '작업본 본문', 2, [3], 4]
const WRITE_CONTENT = { title: '새 제목', description: '새 본문', categoryId: 2, tagIds: [3, 5, 7], isNotice: false, isHide: false, isComment: true }
const IN_PLACE_GUARD_SQL = '(`posts`.`isPublished` = ? or `posts`.`published_at` is null or `posts`.`published_at` > ?)'

const respondLockedWrite =
    ({
        post,
        draft = null,
        affectedRows = 1,
        currentTagIds = [],
    }: {
        post: unknown[] | null
        draft?: unknown[] | null
        affectedRows?: number
        currentTagIds?: number[]
    }) =>
    (sqlText: string) => {
        if (sqlText.includes('for update')) return post ? [post] : []
        if (sqlText.startsWith('select') && sqlText.includes('from `post_drafts`')) return draft ? [draft] : []
        if (sqlText.startsWith('select') && sqlText.includes('from `post_tags`')) return currentTagIds.map((tagId) => [tagId])
        if (sqlText.startsWith('select') && sqlText.includes('from `categories`')) return [[2]]
        if (sqlText.startsWith('select') && sqlText.includes('from `tags`')) return [[3], [7]]
        return [{ affectedRows, insertId: 42 }]
    }

const findQuery = (queries: { sql: string; params: unknown[] }[], prefix: string) => queries.find((query) => query.sql.startsWith(prefix))

describe('composeBlog postDb 쓰기 경로 (잠금 · 조건부 갱신)', () => {
    test('저장 · 발행 · 발행 취소 · 버리기 · 레거시 수정은 트랜잭션에서 posts 행을 FOR UPDATE 로 먼저 읽는다', async () => {
        const writes = [
            (composed: ReturnType<typeof composeBlog>) => composed.postService.saveDraft(7, { ...WRITE_CONTENT, revision: '3.0', force: false }),
            (composed: ReturnType<typeof composeBlog>) => composed.postService.publish(7, { content: WRITE_CONTENT, revision: '3.0', force: false }),
            (composed: ReturnType<typeof composeBlog>) =>
                composed.postService.unpublish(7, { content: WRITE_CONTENT, revision: '3.0', force: false }),
            (composed: ReturnType<typeof composeBlog>) => composed.postService.discardDraft(7),
            (composed: ReturnType<typeof composeBlog>) => composed.postService.update(7, { isHide: true }),
        ]
        for (const write of writes) {
            const { composed, queries, stats } = createRecordingCompose(respondLockedWrite({ post: LOCKED_DRAFT_POST_ROW }))

            await write(composed)

            expect(stats().transactionCalls).toBe(1)
            expect(queries[0].sql).toStartWith('select `postId`, `title`, `description`, `categoryId`, `isPublished`')
            expect(queries[0].sql).toEndWith('from `posts` where `posts`.`postId` = ? limit ? for update')
            expect(queries[0].params).toEqual([7, 1])
            expect(queries[1].sql).toContain('from `post_drafts` where `post_drafts`.`post_id` = ?')
            expect(queries[1].sql).not.toContain('for update')
        }
    })

    test('초안 · 예약 글의 제자리 저장 UPDATE 는 잠근 revision 과 "아직 공개 전" 조건을 같은 now 로 건다', async () => {
        for (const post of [LOCKED_DRAFT_POST_ROW, LOCKED_SCHEDULED_POST_ROW]) {
            const { composed, queries } = createRecordingCompose(respondLockedWrite({ post }))

            const result = await composed.postService.saveDraft(7, { ...WRITE_CONTENT, revision: '3.0', force: false })

            expect(result!.target).toBe('post')
            const update = findQuery(queries, 'update `posts`')!
            expect(update.sql).toContain('`revision` = `posts`.`revision` + 1')
            expect(update.sql).toContain('where (`posts`.`postId` = ? and `posts`.`revision` = ? and ' + IN_PLACE_GUARD_SQL + ')')
            expect(update.sql).not.toContain('`published_at` = ?')
            expect(update.sql).not.toContain('`isPublished` = ?,')
            const [updatedAt] = findBoundDatetimes(update.params)
            expect(update.params.slice(-4)).toEqual([7, 3, false, updatedAt])
            expect(findQuery(queries, 'insert into `post_drafts`')).toBeUndefined()
            expect(findQuery(queries, 'insert into `post_tags`')!.params).toEqual([7, 3, 7, 7])
        }
    })

    test('공개 글 저장은 posts 를 고치지 않고 post_drafts 에 기준 리비전 · 리비전 1 로 넣는다', async () => {
        const { composed, queries } = createRecordingCompose(respondLockedWrite({ post: LOCKED_PUBLISHED_POST_ROW }))

        const result = await composed.postService.saveDraft(7, { ...WRITE_CONTENT, revision: '3.0', force: false })

        expect(result).toMatchObject({ target: 'draft', revision: '3.1' })
        expect(queries.some((query) => query.sql.startsWith('update `posts`'))).toBe(false)
        expect(queries.some((query) => query.sql.includes('`post_tags`'))).toBe(false)
        const insert = findQuery(queries, 'insert into `post_drafts`')!
        expect(insert.sql).toContain('`base_revision`')
        const [savedAt, createdAt] = findBoundDatetimes(insert.params)
        expect(insert.params).toEqual([7, '새 제목', '새 본문', 2, '[3,7]', false, false, true, 1, 3, savedAt, createdAt])
        expect(createdAt).toBe(savedAt)
    })

    test('작업본이 있으면 post_drafts 를 작업본 리비전 조건으로 갱신하고 1 올린다', async () => {
        const { composed, queries } = createRecordingCompose(respondLockedWrite({ post: LOCKED_PUBLISHED_POST_ROW, draft: LOCKED_DRAFT_ROW }))

        const result = await composed.postService.saveDraft(7, { ...WRITE_CONTENT, revision: '3.4', force: false })

        expect(result).toMatchObject({ target: 'draft', revision: '3.5' })
        const update = findQuery(queries, 'update `post_drafts`')!
        expect(update.sql).toContain('`revision` = `post_drafts`.`revision` + 1')
        expect(update.sql).toEndWith('where (`post_drafts`.`post_id` = ? and `post_drafts`.`revision` = ?)')
        expect(update.params.slice(-2)).toEqual([7, 4])
        expect(update.sql).not.toContain('base_revision')
    })

    test('플래그만 바꾸는 UPDATE 는 updated_at · published_at · 내용 컬럼을 건드리지 않는다', async () => {
        const { composed, queries } = createRecordingCompose(respondLockedWrite({ post: LOCKED_PUBLISHED_POST_ROW, draft: LOCKED_DRAFT_ROW }))

        const result = await composed.postService.update(7, { isNotice: true, isComment: false })

        expect(result).toMatchObject({ status: 'published', revision: '4.4' })
        const update = findQuery(queries, 'update `posts`')!
        expect(update.sql).toBe(
            'update `posts` set `revision` = `posts`.`revision` + 1, `isNotice` = ?, `isComment` = ? where (`posts`.`postId` = ? and `posts`.`revision` = ?)',
        )
        expect(update.params).toEqual([true, false, 7, 3])
        expect(queries.some((query) => query.sql.includes('`post_tags`') || query.sql.startsWith('delete from `post_drafts`'))).toBe(false)
    })

    test('변경 발행은 본행을 쓰고 작업본을 지우며 존재하는 태그만 다시 건다(빠진 태그만 지우고 새 태그만 넣는다)', async () => {
        const { composed, queries } = createRecordingCompose(
            respondLockedWrite({ post: LOCKED_PUBLISHED_POST_ROW, draft: LOCKED_DRAFT_ROW, currentTagIds: [3, 9] }),
        )

        const result = await composed.postService.publish(7, { content: WRITE_CONTENT, revision: '3.4', force: false })

        expect(result).toMatchObject({ status: 'published', publishedAt: new Date('2000-01-01T00:00:00Z'), revision: '4.0' })
        const update = findQuery(queries, 'update `posts`')!
        expect(update.sql).toContain('`isPublished` = ?')
        expect(update.sql).toContain('`published_at` = ?')
        expect(update.sql).toContain('`updated_at` = ?')
        expect(update.sql).not.toContain(IN_PLACE_GUARD_SQL)
        expect(update.params).toContain('2000-01-01 00:00:00.000')
        expect(findQuery(queries, 'delete from `post_drafts`')!.params).toEqual([7])
        const tagDelete = findQuery(queries, 'delete from `post_tags`')!
        expect(tagDelete.sql).toBe('delete from `post_tags` where (`post_tags`.`postId` = ? and `post_tags`.`tagId` in (?))')
        expect(tagDelete.params).toEqual([7, 9])
        expect(findQuery(queries, 'insert into `post_tags`')!.params).toEqual([7, 7])
    })

    test('태그가 그대로인 저장은 post_tags 를 읽기만 하고 지우거나 넣지 않는다(자동 저장의 잠금 경합 축소)', async () => {
        const { composed, queries } = createRecordingCompose(respondLockedWrite({ post: LOCKED_DRAFT_POST_ROW, currentTagIds: [3, 7] }))

        await composed.postService.saveDraft(7, { ...WRITE_CONTENT, revision: '3.0', force: false })

        const tagQueries = queries.filter((query) => query.sql.includes('`post_tags`'))
        expect(tagQueries.map((query) => query.sql)).toEqual(['select `tagId` from `post_tags` where `post_tags`.`postId` = ?'])
    })

    test('예약 취소는 published_at 을 NULL 로 쓴다', async () => {
        const { composed, queries } = createRecordingCompose(respondLockedWrite({ post: LOCKED_SCHEDULED_POST_ROW }))

        await composed.postService.unpublish(7, { content: WRITE_CONTENT, revision: '3.0', force: false })

        const update = findQuery(queries, 'update `posts`')!
        expect(update.sql).toContain('`published_at` = ?')
        expect(update.params).toContain(null)
    })

    test('작업본 버리기는 post_drafts 를 지우고 posts 는 revision 만 올린다', async () => {
        const { composed, queries } = createRecordingCompose(respondLockedWrite({ post: LOCKED_PUBLISHED_POST_ROW, draft: LOCKED_DRAFT_ROW }))

        const result = await composed.postService.discardDraft(7)

        expect(result).toEqual({ postId: 7, discarded: true, revision: '4.0' })
        expect(findQuery(queries, 'delete from `post_drafts`')!.params).toEqual([7])
        const update = findQuery(queries, 'update `posts`')!
        expect(update.sql).toBe('update `posts` set `revision` = `posts`.`revision` + 1 where (`posts`.`postId` = ? and `posts`.`revision` = ?)')
        expect(update.params).toEqual([7, 3])
    })

    test('잠근 뒤의 조건부 갱신이 0행이면 409 BLOG_POST_CONFLICT 로 끝나고 태그를 건드리지 않는다', async () => {
        const { composed, queries } = createRecordingCompose(respondLockedWrite({ post: LOCKED_DRAFT_POST_ROW, affectedRows: 0 }))

        await expect(composed.postService.saveDraft(7, { ...WRITE_CONTENT, revision: '3.0', force: false })).rejects.toMatchObject({
            code: 'BLOG_POST_CONFLICT',
        })
        expect(queries.some((query) => query.sql.includes('`post_tags`'))).toBe(false)
    })

    test('revision 이 다르면 잠금 읽기 뒤 아무것도 쓰지 않는다', async () => {
        const { composed, queries } = createRecordingCompose(respondLockedWrite({ post: LOCKED_PUBLISHED_POST_ROW, draft: LOCKED_DRAFT_ROW }))

        await expect(composed.postService.publish(7, { content: WRITE_CONTENT, revision: '3.0', force: false })).rejects.toMatchObject({
            code: 'BLOG_POST_CONFLICT',
        })
        expect(queries).toHaveLength(2)
    })

    test('생성은 트랜잭션에서 posts 를 넣고 존재하는 태그만 건다(초안은 published_at NULL, 발행은 생성 시각)', async () => {
        const draft = createRecordingCompose(respondLockedWrite({ post: null }))
        const created = await draft.composed.postService.create({ title: '', tagIds: [3, 5], isPublished: false })
        expect(created).toMatchObject({ postId: 42, status: 'draft', publishedAt: null, revision: '0.0' })
        expect(draft.stats().transactionCalls).toBe(1)
        const draftInsert = findQuery(draft.queries, 'insert into `posts`')!
        expect(draftInsert.params).toEqual([null, '', '', ...findBoundDatetimes(draftInsert.params), null, false, false, false, true])
        expect(findQuery(draft.queries, 'insert into `post_tags`')!.params).toEqual([42, 3])

        const published = createRecordingCompose(respondLockedWrite({ post: null }))
        await published.composed.postService.create({ title: '제목', description: '본문', categoryId: 2, tagIds: [], isPublished: true })
        const [updatedAt, createdAt, publishedAt] = findBoundDatetimes(findQuery(published.queries, 'insert into `posts`')!.params)
        expect(publishedAt).toBe(createdAt)
        expect(updatedAt).toBe(createdAt)
        expect(published.queries.some((query) => query.sql.includes('`post_tags`'))).toBe(false)
    })
})

describe('composeBlog 레이트 리밋', () => {
    test('검색 한도는 분당 30회다', async () => {
        const { blogSearchCheckLimit } = createServices({})

        const results = []
        for (let i = 0; i < 31; i += 1) results.push(await blogSearchCheckLimit('203.0.113.7', 'blog:search'))

        expect(results[29].allowed).toBe(true)
        expect(results[30].allowed).toBe(false)
        expect((await blogSearchCheckLimit('203.0.113.8', 'blog:search')).allowed).toBe(true)
    })

    test('댓글 한도는 분당 5회이고 넘으면 분 단위 결과를 돌려준다', async () => {
        const { blogCommentCheckLimit } = createServices({})

        const results = []
        for (let i = 0; i < 6; i += 1) results.push(await blogCommentCheckLimit('user-1', 'blog:comment'))

        expect(results[4]).toMatchObject({ allowed: true, limit: 50 })
        expect(results[5]).toMatchObject({ allowed: false, limit: 5 })
    })
})
