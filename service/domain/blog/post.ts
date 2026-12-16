import type { PostCreateInput, PostUpdateInput, PostListQuery, PostFeedQuery } from '../../../dto/blog/post'
import { countReadingMinutes, createExcerpt } from '../../../lib/markdown-text'
import { extractMarkdownImageUrls, toR2Key } from '../../../lib/markdown-images'
import { derivePostStatus, formatRevision, isPublicPost, type PostListStatus } from '../../../lib/post-visibility'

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
    insertPost: (data: {
        title: string
        description: string
        categoryId: number
        tagIds: number[]
        isPublished: boolean
    }) => Promise<{ postId: number }>
    updatePost: (
        postId: number,
        data: {
            title?: string
            description?: string
            categoryId?: number
            tagIds?: number[]
            isPublished?: boolean
            isHide?: boolean
            isNotice?: boolean
            isComment?: boolean
        },
    ) => Promise<{ postId: number }>
    deletePost: (postId: number) => Promise<{ postId: number }>
    incrementViews: (postId: number) => Promise<void>
}

type PostServiceDeps = {
    db: PostServiceDb
    now: () => Date
    imagePublicBaseUrl: string
}

const EMPTY_ADJACENT_POSTS = { prev: null, next: null }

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

        getById: async (id: number, options?: { publicOnly?: boolean }) => {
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
                isPublic ? deps.db.incrementViews(id) : undefined,
            ])

            return { post, prev: toAdjacentPost(adjacent.prev), next: toAdjacentPost(adjacent.next) }
        },

        getByIdWithoutView: async (id: number) => deps.db.getPostById(id, { includeDraftFlag: false }),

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
            return deps.db.insertPost({
                title: input.title,
                description: input.description,
                categoryId: input.categoryId,
                tagIds: input.tagIds,
                isPublished: input.isPublished,
            })
        },

        update: async (postId: number, input: PostUpdateInput) => {
            const existing = await deps.db.getPostIdById(postId)
            if (!existing) return null
            return deps.db.updatePost(postId, input)
        },

        delete: async (postId: number) => {
            const existing = await deps.db.getPostIdById(postId)
            if (!existing) return null
            return deps.db.deletePost(postId)
        },
    }
}

export type PostService = ReturnType<typeof createPostService>
