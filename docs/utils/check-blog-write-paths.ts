import { createHash } from 'node:crypto'
import { S3Client } from '@aws-sdk/client-s3'
import { asc, eq } from 'drizzle-orm'
import { drizzle } from 'drizzle-orm/mysql2'
import mysql from 'mysql2/promise'
import sharp from 'sharp'
import { composeBlog } from '../../compose/blog'
import type { Database } from '../../db/index'
import * as schema from '../../db/schema'
import { isAppError } from '../../lib/error'
import { getEnv } from '../../lib/env'
import { createImageProcessor } from '../../service/shared/image-processor'
import { createStorageService } from '../../service/shared/storage'

const LOG_PREFIX = '[check-blog-write-paths]'
const CONFIRM_FLAG = '--write-one-hidden-post'
const POOL_CONNECTION_LIMIT = 3
const DEFAULT_CDN_DOMAIN = 'https://blogimg.gumyo.net'
const DEFAULT_R2_BUCKET = 'blog-cloud'
const TITLE = '[쓰기 경로 시험] 자동으로 지워지는 숨김 글'
const DAY_MS = 24 * 60 * 60 * 1000
const SCHEDULE_LEAD_DAYS = 2
const BODY_MAX_LENGTH = 300_000
const LONG_BODY = '가'.repeat(BODY_MAX_LENGTH)
const SAMPLE_TAG_COUNT = 2
const MISSING_CATEGORY_ID = 2_000_000_000
const READ_STATEMENT_PATTERN = /^\s*select\s/i
const TRANSACTION_STATEMENT_PATTERN = /^\s*(begin|commit|rollback|start transaction|set transaction)\b/i
const INSERT_POST_PATTERN = /^\s*insert into `posts`/i
const ROW_WRITE_PATTERN = /^\s*(?:insert into|update|delete from) `(?:posts|post_tags|post_drafts|comments)`/i

type CheckResult = { name: string; ok: boolean; detail: unknown }

const createWriteGuard = () => {
    const state: { postId: number | null; insertedPosts: number } = { postId: null, insertedPosts: 0 }

    const logQuery = (statement: string, params: unknown[]) => {
        if (READ_STATEMENT_PATTERN.test(statement) || TRANSACTION_STATEMENT_PATTERN.test(statement)) return
        if (INSERT_POST_PATTERN.test(statement) && state.insertedPosts === 0) {
            state.insertedPosts += 1
            return
        }
        if (ROW_WRITE_PATTERN.test(statement) && !INSERT_POST_PATTERN.test(statement) && state.postId !== null && params.includes(state.postId))
            return

        throw new Error(`${LOG_PREFIX} 시험 글이 아닌 행을 쓰려는 문장을 막았습니다: ${statement.slice(0, 120)}`)
    }

    return { state, logger: { logQuery } }
}

const hashRows = (rows: unknown[]) => createHash('sha256').update(JSON.stringify(rows)).digest('hex')

const takeSnapshot = async (db: Database) => {
    const { posts, postTags, postDrafts, comments } = schema
    const [postRows, tagRows, draftRows, commentRows] = await Promise.all([
        db.select().from(posts).orderBy(asc(posts.postId)),
        db.select({ postId: postTags.postId, tagId: postTags.tagId }).from(postTags).orderBy(asc(postTags.postId), asc(postTags.tagId)),
        db.select().from(postDrafts).orderBy(asc(postDrafts.postId)),
        db.select().from(comments).orderBy(asc(comments.commentId)),
    ])

    return {
        posts: { count: postRows.length, hash: hashRows(postRows.map(({ views: _views, ...row }) => row)) },
        postTags: { count: tagRows.length, hash: hashRows(tagRows) },
        postDrafts: { count: draftRows.length, hash: hashRows(draftRows) },
        comments: { count: commentRows.length, hash: hashRows(commentRows) },
    }
}

const readErrorCode = async (run: () => Promise<unknown>) => {
    try {
        await run()
        return null
    } catch (error) {
        if (isAppError(error)) return error.code
        throw error
    }
}

const run = async () => {
    if (!process.argv.includes(CONFIRM_FLAG)) {
        console.error(`${LOG_PREFIX} 실제 DB 에 숨김 글 1편을 만들고 지웁니다. 실행하려면 ${CONFIRM_FLAG} 를 붙이십시오`)
        process.exit(1)
    }

    const env = getEnv()
    const pool = mysql.createPool({ uri: env.DATABASE_URL, connectionLimit: POOL_CONNECTION_LIMIT })
    const guard = createWriteGuard()
    const db: Database = drizzle(pool, { schema, mode: 'default', logger: guard.logger })
    const storageService = createStorageService({
        s3: new S3Client({ region: 'auto', endpoint: env.R2_END_POINT }),
        bucket: env.R2_BUCKET ?? DEFAULT_R2_BUCKET,
        cdnDomain: env.R2_CUSTOM_DOMAIN ?? env.R2_CUSTOME_DOMAIN ?? DEFAULT_CDN_DOMAIN,
    })
    const { postService } = composeBlog({ db, env, storageService, imageProcessor: createImageProcessor({ sharp }) })

    const results: CheckResult[] = []
    const check = (name: string, ok: boolean, detail: unknown = null) => {
        results.push({ name, ok, detail })
        console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : ` ${JSON.stringify(detail)}`}`)
    }

    const before = await takeSnapshot(db)
    const [category] = await db.select({ categoryId: schema.categories.categoryId }).from(schema.categories).limit(1)
    const tagRows = await db.select({ tagId: schema.tags.tagId }).from(schema.tags).orderBy(asc(schema.tags.tagId)).limit(SAMPLE_TAG_COUNT)
    const tagIds = tagRows.map((row) => row.tagId)
    const flags = { isNotice: false, isHide: true, isComment: false }
    const createContent = (description: string, categoryId: number | null = category.categoryId) => ({
        title: TITLE,
        description,
        categoryId,
        tagIds,
        ...flags,
    })
    const readRow = async (postId: number) => {
        const [row] = await db.select().from(schema.posts).where(eq(schema.posts.postId, postId))
        return row
    }
    const readTagIds = async (postId: number) =>
        (
            await db
                .select({ tagId: schema.postTags.tagId })
                .from(schema.postTags)
                .where(eq(schema.postTags.postId, postId))
                .orderBy(asc(schema.postTags.tagId))
        ).map((row) => row.tagId)
    const readDraft = async (postId: number) => {
        const [row] = await db.select().from(schema.postDrafts).where(eq(schema.postDrafts.postId, postId))
        return row ?? null
    }

    try {
        const created = await postService.create({ title: TITLE, description: '', categoryId: null, tagIds: [], ...flags, isPublished: false })
        const { postId } = created
        guard.state.postId = postId
        const createdRow = await readRow(postId)
        check('초안 생성: 숨김 · 미발행 · 카테고리 없음', createdRow.isHide && !createdRow.isPublished && createdRow.categoryId === null, createdRow)

        const saved = await postService.saveDraft(postId, { ...createContent('첫 저장'), revision: created.revision, force: false })
        const savedRow = await readRow(postId)
        check('초안 저장: 본행에 쓰임', saved?.target === 'post' && savedRow.description === '첫 저장', saved)
        check('초안 저장: 태그 연결', hashRows(await readTagIds(postId)) === hashRows(tagIds), await readTagIds(postId))

        const staleCode = await readErrorCode(() =>
            postService.saveDraft(postId, { ...createContent('옛 화면의 저장'), revision: created.revision, force: false }),
        )
        check(
            '옛 revision 저장은 409 이고 내용이 그대로',
            staleCode === 'BLOG_POST_CONFLICT' && (await readRow(postId)).description === '첫 저장',
            staleCode,
        )

        const editor = await postService.getEditorState(postId)
        const revision = editor?.revision ?? ''
        const race = await Promise.allSettled(
            ['동시 저장 A', '동시 저장 B'].map((description) =>
                postService.saveDraft(postId, { ...createContent(description), revision, force: false }),
            ),
        )
        const fulfilled = race.filter((result) => result.status === 'fulfilled').length
        const conflicts = race.filter(
            (result) => result.status === 'rejected' && isAppError(result.reason) && result.reason.code === 'BLOG_POST_CONFLICT',
        ).length
        check('동시 저장 2건: 하나만 성공하고 하나는 409', fulfilled === 1 && conflicts === 1, { fulfilled, conflicts })

        const readRevision = async () => (await postService.getEditorState(postId))?.revision ?? ''

        const missingCategoryCode = await readErrorCode(async () =>
            postService.publish(postId, {
                content: createContent('없는 카테고리', MISSING_CATEGORY_ID),
                revision: await readRevision(),
                force: false,
            }),
        )
        check(
            '없는 카테고리 발행은 거절되고 미발행 유지',
            missingCategoryCode === 'BLOG_CATEGORY_NOT_FOUND' && !(await readRow(postId)).isPublished,
            {
                missingCategoryCode,
            },
        )

        const scheduledAt = new Date(Math.floor((Date.now() + SCHEDULE_LEAD_DAYS * DAY_MS) / 1000) * 1000)
        const scheduled = await postService.publish(postId, {
            content: createContent('예약 본문'),
            publishedAt: scheduledAt,
            revision: await readRevision(),
            force: false,
        })
        const scheduledRow = await readRow(postId)
        check(
            '예약: 상태 scheduled, 시각이 초 단위까지 같음',
            scheduled?.status === 'scheduled' && scheduledRow.publishedAt?.getTime() === scheduledAt.getTime(),
            {
                status: scheduled?.status,
                publishedAt: scheduledRow.publishedAt,
                scheduledAt,
            },
        )
        check('예약 글은 공개 조회에서 없음', (await postService.getById(postId, { publicOnly: true })) === null)

        const emptyCode = await readErrorCode(async () =>
            postService.saveDraft(postId, { ...createContent(''), revision: await readRevision(), force: false }),
        )
        check(
            '예약 글의 빈 본문 저장은 거절되고 내용 유지',
            emptyCode === 'VALIDATION_ERROR' && (await readRow(postId)).description === '예약 본문',
            emptyCode,
        )

        const unscheduled = await postService.unpublish(postId, {
            content: createContent('예약 취소 본문'),
            revision: await readRevision(),
            force: false,
        })
        const unscheduledRow = await readRow(postId)
        check(
            '예약 취소: 초안이고 발행 시각이 비워짐',
            unscheduled?.status === 'draft' && unscheduledRow.publishedAt === null && !unscheduledRow.isPublished,
            {
                publishedAt: unscheduledRow.publishedAt,
            },
        )

        const published = await postService.publish(postId, { content: createContent('공개본 본문'), revision: await readRevision(), force: false })
        check('숨김 상태로 발행: published', published?.status === 'published' && (await readRow(postId)).isHide, published)
        check('숨김 글은 공개 조회에서 없음', (await postService.getById(postId, { publicOnly: true })) === null)

        const draftSaved = await postService.saveDraft(postId, { ...createContent(LONG_BODY), revision: await readRevision(), force: false })
        const draft = await readDraft(postId)
        check('발행 글 저장: 작업본에 300,000자가 손실 없이 쓰임', draftSaved?.target === 'draft' && draft?.description === LONG_BODY, {
            target: draftSaved?.target,
            length: draft?.description.length,
        })
        check('작업본 저장이 공개본을 바꾸지 않음', (await readRow(postId)).description === '공개본 본문')

        const discarded = await postService.discardDraft(postId)
        check('작업본 버리기', discarded?.discarded === true && (await readDraft(postId)) === null, discarded)

        await postService.saveDraft(postId, { ...createContent('다시 쓴 작업본'), revision: await readRevision(), force: false })
        const firstPublishedAt = (await readRow(postId)).publishedAt?.getTime()
        const republished = await postService.publish(postId, { content: createContent(LONG_BODY), revision: await readRevision(), force: false })
        const republishedRow = await readRow(postId)
        check(
            '변경 발행: 본행 300,000자 · 작업본 삭제 · 첫 공개 시각 유지',
            republished?.status === 'published' &&
                republishedRow.description === LONG_BODY &&
                (await readDraft(postId)) === null &&
                republishedRow.publishedAt?.getTime() === firstPublishedAt,
            { length: republishedRow.description.length, publishedAt: republishedRow.publishedAt },
        )

        await postService.toggleFlag(postId, 'isNotice')
        check('어드민 토글: 공지 켜짐, 숨김 유지', (await readRow(postId)).isNotice && (await readRow(postId)).isHide)

        await postService.saveDraft(postId, { ...createContent('삭제 때 함께 지워질 작업본'), revision: await readRevision(), force: false })
        await postService.delete(postId)
        check(
            '삭제: 글 · 태그 연결 · 작업본이 함께 사라짐',
            !(await readRow(postId)) && (await readDraft(postId)) === null && (await readTagIds(postId)).length === 0,
        )
    } finally {
        const { postId } = guard.state
        const leftover = postId === null ? undefined : await readRow(postId)
        if (postId !== null && leftover?.title === TITLE) {
            await postService.delete(postId)
            console.error(`${LOG_PREFIX} 중간에 멈춰 시험 글 ${postId} 을 지웠습니다`)
        }
        const after = await takeSnapshot(db)
        check('기존 글 · 태그 연결 · 작업본 · 댓글이 시험 전과 같음(조회수 제외)', JSON.stringify(before) === JSON.stringify(after), {
            before,
            after,
        })
        console.log(
            JSON.stringify({
                postId,
                counts: { before: before.posts.count, after: after.posts.count },
                failed: results.filter((result) => !result.ok).length,
            }),
        )
        await pool.end()
    }

    if (results.some((result) => !result.ok)) process.exitCode = 1
}

if (import.meta.main) {
    run().catch((error) => {
        console.error(error)
        process.exit(1)
    })
}
