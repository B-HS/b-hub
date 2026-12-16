import type {
    PostContentInput,
    PostCreateInput,
    PostDraftSaveInput,
    PostFeedQuery,
    PostListQuery,
    PostPublishInput,
    PostUnpublishInput,
    PostUpdateInput,
} from '../../../dto/blog/post'
import { createAppError } from '../../../lib/error'
import { countReadingMinutes, createExcerpt } from '../../../lib/markdown-text'
import { extractMarkdownImageUrls, toR2Key } from '../../../lib/markdown-images'
import {
    derivePostStatus,
    formatRevision,
    isPublicPost,
    resolvePublishedAtOnPublish,
    resolvePublishedAtOnUnpublish,
    type PostListStatus,
} from '../../../lib/post-visibility'

type PostTag = { tagId: number; tag: string }

type PostListRow = {
    postId: number
    categoryId: number | null
    categoryName: string | null
    title: string
    description: string
    updatedAt: Date
    createdAt: Date
    publishedAt: Date | null
    views: number
    isPublished: boolean
    isHide: boolean
    isNotice: boolean
    isComment: boolean
    tags: PostTag[]
    commentCount: number
    hasDraft: boolean
}

type PostDetailRow = PostListRow & { revision: number }

type AdjacentPostRow = {
    postId: number
    title: string
    categoryId: number | null
    categoryName: string | null
    publishedAt: Date | null
}

type FeedPostRow = Pick<PostListRow, 'postId' | 'title' | 'categoryId' | 'categoryName' | 'tags' | 'updatedAt' | 'publishedAt'> & {
    descriptionHead: string
}

type PostDraftRow = {
    title: string
    description: string
    categoryId: number | null
    tagIds: number[] | null
    isNotice: boolean
    isHide: boolean
    isComment: boolean
    revision: number
    baseRevision: number
    savedAt: Date
}

type ImageAssetDimensionRow = { r2Key: string; width: number | null; height: number | null }

type LockedPostRow = {
    postId: number
    title: string
    description: string
    categoryId: number | null
    isPublished: boolean
    isHide: boolean
    isNotice: boolean
    isComment: boolean
    publishedAt: Date | null
    revision: number
}

type LockedPost = {
    post: LockedPostRow
    draft: Pick<PostDraftRow, 'title' | 'description' | 'categoryId' | 'tagIds' | 'revision'> | null
}

type PostContentValues = Omit<PostContentInput, 'tagIds'>

type PostRowChanges = Partial<PostContentValues & { isPublished: boolean; publishedAt: Date | null; updatedAt: Date }>

type PostDraftValues = PostContentValues & { tagIds: number[]; savedAt: Date }

export type PostWriteStore = {
    findExistingTagIds: (tagIds: number[]) => Promise<number[]>
    hasCategory: (categoryId: number) => Promise<boolean>
    insertPost: (
        values: PostContentValues & { isPublished: boolean; publishedAt: Date | null; createdAt: Date; updatedAt: Date },
    ) => Promise<{ postId: number }>
    updatePost: (params: { postId: number; revision: number; changes: PostRowChanges; notPublishedAt?: Date }) => Promise<boolean>
    replacePostTags: (postId: number, tagIds: number[]) => Promise<void>
    insertPostDraft: (values: PostDraftValues & { postId: number; revision: number; baseRevision: number }) => Promise<void>
    updatePostDraft: (params: { postId: number; revision: number; changes: PostDraftValues }) => Promise<boolean>
    deletePostDraft: (postId: number) => Promise<void>
}

export type PostListVisibility =
    { scope: 'public' } | { scope: 'status'; status: PostListStatus } | { scope: 'flags'; isPublished?: boolean; isHide?: boolean }

export type PostListSort = 'publishedAt' | 'updatedAt' | 'draftSavedAt'

type PostServiceDb = {
    getPostList: (params: {
        offset: number
        limit: number
        now: Date
        visibility: PostListVisibility
        sort: PostListSort
        includeDraftFlag: boolean
        keyword?: string
        categoryId?: number
        tagIds: number[]
        tagMatch: PostListQuery['tagMatch']
        isNotice?: boolean
    }) => Promise<{ data: PostListRow[]; total: number }>
    getPostById: (id: number, options: { includeDraftFlag: boolean }) => Promise<PostDetailRow | null>
    getAdjacentPosts: (params: {
        postId: number
        publishedAt: Date
        now: Date
    }) => Promise<{ prev: AdjacentPostRow | null; next: AdjacentPostRow | null }>
    getFeedPosts: (params: { limit: number; now: Date }) => Promise<FeedPostRow[]>
    getPostDraft: (postId: number) => Promise<PostDraftRow | null>
    getImageAssetDimensions: (r2Keys: string[]) => Promise<ImageAssetDimensionRow[]>
    countPostsByStatus: (now: Date) => Promise<{ published: number; scheduled: number; draft: number; hidden: number; revising: number }>
    getPostIdById: (id: number) => Promise<{ postId: number } | null>
    runPostInsert: <T>(write: (store: PostWriteStore) => Promise<T>) => Promise<T>
    runLockedPostWrite: <T>(postId: number, write: (locked: LockedPost, store: PostWriteStore) => Promise<T>) => Promise<T | null>
    deletePost: (postId: number) => Promise<{ postId: number }>
    incrementViews: (postId: number) => Promise<void>
}

type PostServiceDeps = {
    db: PostServiceDb
    now: () => Date
    imagePublicBaseUrl: string
}

const EMPTY_ADJACENT_POSTS = { prev: null, next: null }
const MS_PER_SECOND = 1000
const NEW_POST_REVISION = 0
const FIRST_DRAFT_REVISION = 1
const EMPTY_POST_TEXT = ''
const DEFAULT_POST_FLAGS = { isNotice: false, isHide: false, isComment: true } as const

const resolveListVisibility = (query: PostListQuery, publicOnly: boolean) => {
    if (publicOnly) return { scope: 'public' as const }
    if (query.status) return { scope: 'status' as const, status: query.status }

    return { scope: 'flags' as const, isPublished: query.isPublished, isHide: query.isHide }
}

const resolveListSort = (visibility: PostListVisibility) => {
    if (visibility.scope !== 'status') return 'publishedAt' as const
    if (visibility.status === 'draft') return 'updatedAt' as const
    if (visibility.status === 'revising') return 'draftSavedAt' as const

    return 'publishedAt' as const
}

const mergeTagIds = (query: PostListQuery) => [...new Set([...(query.tagIds ?? []), ...(query.tagId ? [query.tagId] : [])])]

const toPostListItem = (row: PostListRow, now: Date) => ({
    postId: row.postId,
    categoryId: row.categoryId,
    categoryName: row.categoryName,
    title: row.title,
    description: row.description,
    updatedAt: row.updatedAt,
    createdAt: row.createdAt,
    views: row.views,
    isPublished: row.isPublished,
    isHide: row.isHide,
    isNotice: row.isNotice,
    isComment: row.isComment,
    tags: row.tags,
    publishedAt: row.publishedAt,
    status: derivePostStatus(row, now),
    excerpt: createExcerpt(row.description),
    readingMinutes: countReadingMinutes(row.description),
    commentCount: row.commentCount,
    hasDraft: row.hasDraft,
})

const toPostSummary = ({ description: _description, ...summary }: ReturnType<typeof toPostListItem>) => summary

const toAdjacentPost = (row: AdjacentPostRow | null) => {
    if (!row?.publishedAt) return null

    return { postId: row.postId, title: row.title, categoryId: row.categoryId, categoryName: row.categoryName, publishedAt: row.publishedAt }
}

const toFeedPost = (row: FeedPostRow, publishedAt: Date) => ({
    postId: row.postId,
    title: row.title,
    excerpt: createExcerpt(row.descriptionHead),
    categoryId: row.categoryId,
    categoryName: row.categoryName,
    tags: row.tags,
    updatedAt: row.updatedAt,
    publishedAt,
})

const toPostDraft = (draft: PostDraftRow, postRevision: number) => ({
    title: draft.title,
    description: draft.description,
    categoryId: draft.categoryId,
    tagIds: draft.tagIds ?? [],
    isNotice: draft.isNotice,
    isHide: draft.isHide,
    isComment: draft.isComment,
    savedAt: draft.savedAt,
    revision: draft.revision,
    baseRevision: draft.baseRevision,
    isStale: draft.baseRevision !== postRevision,
})

const truncateToSecond = (date: Date) => new Date(Math.floor(date.getTime() / MS_PER_SECOND) * MS_PER_SECOND)

const toPostContentValues = ({ tagIds: _tagIds, ...values }: PostContentInput) => values

const toCreateContent = (input: PostCreateInput) => ({
    title: input.title ?? EMPTY_POST_TEXT,
    description: input.description ?? EMPTY_POST_TEXT,
    categoryId: input.categoryId ?? null,
    tagIds: input.tagIds,
    isNotice: input.isNotice ?? DEFAULT_POST_FLAGS.isNotice,
    isHide: input.isHide ?? DEFAULT_POST_FLAGS.isHide,
    isComment: input.isComment ?? DEFAULT_POST_FLAGS.isComment,
})

const toLegacyContentChanges = (input: PostUpdateInput, mergedDraft: LockedPost['draft']) => ({
    title: input.title ?? mergedDraft?.title,
    description: input.description ?? mergedDraft?.description,
    categoryId: input.categoryId ?? mergedDraft?.categoryId,
    tagIds: input.tagIds ?? mergedDraft?.tagIds ?? undefined,
})

const assertPublishable = (content: Pick<PostContentInput, 'title' | 'description' | 'categoryId'>) => {
    const isComplete = content.title.trim().length > 0 && content.description.trim().length > 0 && content.categoryId !== null
    if (!isComplete) throw createAppError('VALIDATION_ERROR')
}

const assertRevisionMatches = ({ post, draft }: LockedPost, request: { revision?: string; force?: boolean }) => {
    if (request.revision === undefined || request.force) return
    if (request.revision !== formatRevision(post.revision, draft?.revision ?? null)) throw createAppError('BLOG_POST_CONFLICT')
}

const assertRowWritten = (isWritten: boolean) => {
    if (!isWritten) throw createAppError('BLOG_POST_CONFLICT')
}

const resolvePublishedAt = (params: Parameters<typeof resolvePublishedAtOnPublish>[0]) => {
    const resolved = resolvePublishedAtOnPublish(params)
    if (!resolved.success) throw createAppError('VALIDATION_ERROR')
    return resolved.publishedAt
}

const resolveCreatePublishedAt = (input: PostCreateInput, content: PostContentInput, now: Date) => {
    if (!input.isPublished) return null
    assertPublishable(content)
    return resolvePublishedAt({ current: null, requested: input.publishedAt ?? null, now })
}

const resolveLegacyPublishedAt = (post: LockedPostRow, input: PostUpdateInput, now: Date) => {
    if (!(input.isPublished ?? post.isPublished)) return resolvePublishedAtOnUnpublish({ current: post, now })
    if (post.isPublished && input.publishedAt === undefined) return post.publishedAt

    return resolvePublishedAt({ current: post, requested: input.publishedAt ?? null, now })
}

const assertCategoryExists = async (store: PostWriteStore, categoryId: number | null | undefined) => {
    const targetCategoryId = categoryId ?? null
    if (targetCategoryId === null) return
    if (!(await store.hasCategory(targetCategoryId))) throw createAppError('BLOG_CATEGORY_NOT_FOUND')
}

const findExistingTagIds = (store: PostWriteStore, tagIds: number[]) => store.findExistingTagIds([...new Set(tagIds)])

const prepareContent = async (store: PostWriteStore, content: PostContentInput) => {
    await assertCategoryExists(store, content.categoryId)
    return { values: toPostContentValues(content), tagIds: await findExistingTagIds(store, content.tagIds) }
}

const overwritePost = async (
    store: PostWriteStore,
    { post, draft }: LockedPost,
    params: { content: Awaited<ReturnType<typeof prepareContent>>; changes: PostRowChanges; notPublishedAt?: Date },
) => {
    assertRowWritten(
        await store.updatePost({
            postId: post.postId,
            revision: post.revision,
            changes: { ...params.content.values, ...params.changes },
            notPublishedAt: params.notPublishedAt,
        }),
    )
    await store.replacePostTags(post.postId, params.content.tagIds)
    if (draft) await store.deletePostDraft(post.postId)

    return formatRevision(post.revision + 1, null)
}

const writePostDraft = async (store: PostWriteStore, { post, draft }: LockedPost, changes: PostDraftValues) => {
    if (!draft) {
        await store.insertPostDraft({ ...changes, postId: post.postId, revision: FIRST_DRAFT_REVISION, baseRevision: post.revision })
        return formatRevision(post.revision, FIRST_DRAFT_REVISION)
    }

    assertRowWritten(await store.updatePostDraft({ postId: post.postId, revision: draft.revision, changes }))
    return formatRevision(post.revision, draft.revision + 1)
}

export const createPostService = (deps: PostServiceDeps) => {
    const findBodyImages = async (description: string) => {
        const imageRefs = extractMarkdownImageUrls(description).flatMap((url) => {
            const r2Key = toR2Key(url, deps.imagePublicBaseUrl)
            return r2Key ? [{ url, r2Key }] : []
        })
        if (imageRefs.length === 0) return []

        const assets = await deps.db.getImageAssetDimensions([...new Set(imageRefs.map((ref) => ref.r2Key))])
        const assetByKey = new Map(assets.map((asset) => [asset.r2Key, asset]))

        return imageRefs.flatMap(({ url, r2Key }) => {
            const asset = assetByKey.get(r2Key)
            if (!asset || asset.width === null || asset.height === null) return []
            return [{ url, width: asset.width, height: asset.height }]
        })
    }

    const toPostDetail = async (row: PostDetailRow, now: Date) => ({
        ...toPostListItem(row, now),
        images: await findBodyImages(row.description),
    })

    return {
        list: async (query: PostListQuery, options: { publicOnly: boolean }) => {
            const now = deps.now()
            const visibility = resolveListVisibility(query, options.publicOnly)
            const result = await deps.db.getPostList({
                offset: (query.page - 1) * query.limit,
                limit: query.limit,
                now,
                visibility,
                sort: resolveListSort(visibility),
                includeDraftFlag: !options.publicOnly,
                keyword: query.keyword,
                categoryId: query.categoryId,
                tagIds: mergeTagIds(query),
                tagMatch: query.tagMatch,
                isNotice: query.isNotice,
            })
            const items = result.data.map((row) => toPostListItem(row, now))

            return {
                data: query.view === 'summary' ? items.map(toPostSummary) : items,
                total: result.total,
                page: query.page,
                limit: query.limit,
            }
        },

        getById: async (id: number, options?: { publicOnly?: boolean; shouldCountView?: boolean }) => {
            const now = deps.now()
            const isPublicOnly = options?.publicOnly ?? false
            const row = await deps.db.getPostById(id, { includeDraftFlag: !isPublicOnly })
            if (!row) return null

            const isPublic = isPublicPost(row, now)
            if (isPublicOnly && !isPublic) return null

            const [post, adjacent] = await Promise.all([
                toPostDetail(row, now),
                isPublic && row.publishedAt
                    ? deps.db.getAdjacentPosts({ postId: row.postId, publishedAt: row.publishedAt, now })
                    : EMPTY_ADJACENT_POSTS,
                isPublic && (options?.shouldCountView ?? true) ? deps.db.incrementViews(id) : undefined,
            ])

            return { post, prev: toAdjacentPost(adjacent.prev), next: toAdjacentPost(adjacent.next) }
        },

        getByIdWithoutView: async (id: number, options?: { publicOnly?: boolean }) => {
            const row = await deps.db.getPostById(id, { includeDraftFlag: false })
            if (!row) return null
            if (options?.publicOnly && !isPublicPost(row, deps.now())) return null

            return row
        },

        listFeed: async (query: PostFeedQuery) => {
            const rows = await deps.db.getFeedPosts({ limit: query.limit, now: deps.now() })
            return rows.flatMap((row) => (row.publishedAt ? [toFeedPost(row, row.publishedAt)] : []))
        },

        countByStatus: async () => deps.db.countPostsByStatus(deps.now()),

        getEditorState: async (id: number) => {
            const [row, draft] = await Promise.all([deps.db.getPostById(id, { includeDraftFlag: true }), deps.db.getPostDraft(id)])
            if (!row) return null

            return {
                post: await toPostDetail(row, deps.now()),
                draft: draft ? toPostDraft(draft, row.revision) : null,
                revision: formatRevision(row.revision, draft?.revision ?? null),
            }
        },

        create: async (input: PostCreateInput) => {
            const now = truncateToSecond(deps.now())
            const content = toCreateContent(input)
            const publishedAt = resolveCreatePublishedAt(input, content, now)

            return deps.db.runPostInsert(async (store) => {
                const { values, tagIds } = await prepareContent(store, content)
                const { postId } = await store.insertPost({ ...values, isPublished: input.isPublished, publishedAt, createdAt: now, updatedAt: now })
                if (tagIds.length > 0) await store.replacePostTags(postId, tagIds)

                return {
                    postId,
                    status: derivePostStatus({ isPublished: input.isPublished, publishedAt }, now),
                    publishedAt,
                    revision: formatRevision(NEW_POST_REVISION, null),
                }
            })
        },

        update: async (postId: number, input: PostUpdateInput) => {
            const now = truncateToSecond(deps.now())

            return deps.db.runLockedPostWrite(postId, async (locked, store) => {
                assertRevisionMatches(locked, input)
                const { post } = locked
                const isPublishedAfter = input.isPublished ?? post.isPublished
                const mergedDraft = post.isPublished && !isPublishedAfter ? locked.draft : null
                const content = toLegacyContentChanges(input, mergedDraft)
                const isContentWritten = Object.values(content).some((value) => value !== undefined)
                if (isPublishedAfter && (isContentWritten || !post.isPublished)) {
                    assertPublishable({
                        title: content.title ?? post.title,
                        description: content.description ?? post.description,
                        categoryId: content.categoryId === undefined ? post.categoryId : content.categoryId,
                    })
                }
                const publishedAt = resolveLegacyPublishedAt(post, input, now)
                const isPublishedAtChanged = publishedAt?.getTime() !== post.publishedAt?.getTime()
                await assertCategoryExists(store, content.categoryId)
                const tagIds = content.tagIds && (await findExistingTagIds(store, content.tagIds))

                assertRowWritten(
                    await store.updatePost({
                        postId,
                        revision: post.revision,
                        changes: {
                            title: content.title,
                            description: content.description,
                            categoryId: content.categoryId,
                            isNotice: input.isNotice,
                            isHide: input.isHide,
                            isComment: input.isComment,
                            isPublished: isPublishedAfter === post.isPublished ? undefined : isPublishedAfter,
                            publishedAt: isPublishedAtChanged ? publishedAt : undefined,
                            updatedAt: isContentWritten ? now : undefined,
                        },
                    }),
                )
                if (tagIds) await store.replacePostTags(postId, tagIds)
                if (mergedDraft) await store.deletePostDraft(postId)

                return {
                    postId,
                    status: derivePostStatus({ isPublished: isPublishedAfter, publishedAt }, now),
                    publishedAt,
                    revision: formatRevision(post.revision + 1, mergedDraft ? null : (locked.draft?.revision ?? null)),
                }
            })
        },

        saveDraft: async (postId: number, input: PostDraftSaveInput) => {
            const now = truncateToSecond(deps.now())
            const { revision: _revision, force: _force, ...content } = input

            return deps.db.runLockedPostWrite(postId, async (locked, store) => {
                assertRevisionMatches(locked, input)
                const prepared = await prepareContent(store, content)
                if (derivePostStatus(locked.post, now) === 'published') {
                    const revision = await writePostDraft(store, locked, { ...prepared.values, tagIds: prepared.tagIds, savedAt: now })
                    return { postId, target: 'draft' as const, revision, savedAt: now }
                }

                const revision = await overwritePost(store, locked, { content: prepared, changes: { updatedAt: now }, notPublishedAt: now })
                return { postId, target: 'post' as const, revision, savedAt: now }
            })
        },

        discardDraft: async (postId: number) =>
            deps.db.runLockedPostWrite(postId, async ({ post, draft }, store) => {
                if (!draft) return { postId, discarded: false, revision: formatRevision(post.revision, null) }

                await store.deletePostDraft(postId)
                assertRowWritten(await store.updatePost({ postId, revision: post.revision, changes: {} }))
                return { postId, discarded: true, revision: formatRevision(post.revision + 1, null) }
            }),

        publish: async (postId: number, input: PostPublishInput) => {
            const now = truncateToSecond(deps.now())

            return deps.db.runLockedPostWrite(postId, async (locked, store) => {
                assertRevisionMatches(locked, input)
                assertPublishable(input.content)
                const publishedAt = resolvePublishedAt({ current: locked.post, requested: input.publishedAt ?? null, now })
                const content = await prepareContent(store, input.content)
                const revision = await overwritePost(store, locked, { content, changes: { isPublished: true, publishedAt, updatedAt: now } })

                return { postId, status: derivePostStatus({ isPublished: true, publishedAt }, now), publishedAt, revision }
            })
        },

        unpublish: async (postId: number, input: PostUnpublishInput) => {
            const now = truncateToSecond(deps.now())

            return deps.db.runLockedPostWrite(postId, async (locked, store) => {
                assertRevisionMatches(locked, input)
                const content = await prepareContent(store, input.content)
                const publishedAt = resolvePublishedAtOnUnpublish({ current: locked.post, now })
                const revision = await overwritePost(store, locked, { content, changes: { isPublished: false, publishedAt, updatedAt: now } })

                return { postId, status: 'draft' as const, revision }
            })
        },

        delete: async (postId: number) => {
            const existing = await deps.db.getPostIdById(postId)
            if (!existing) return null
            return deps.db.deletePost(postId)
        },
    }
}

export type PostService = ReturnType<typeof createPostService>
