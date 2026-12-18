import { and, asc, desc, eq, exists, gt, inArray, isNull, like, lt, notInArray, or, sql } from 'drizzle-orm'
import { QueryBuilder } from 'drizzle-orm/mysql-core'
import * as schema from '../db/schema'
import { escapeLikePattern } from '../lib/sql-utils'
import { createRateLimiter } from '../lib/rate-limit'
import {
    createLegacyPublishedCondition,
    createNotPublishedCondition,
    createPostStatusCondition,
    createPublicPostCondition,
    createHasDraftExpression,
    derivePostStatus,
    type PostListStatus,
} from '../lib/post-visibility'
import type { PostListQuery } from '../dto/blog/post'
import { createPostService, type PostListSort, type PostListVisibility, type PostWriteStore } from '../service/domain/blog/post'
import { createCommentService } from '../service/domain/blog/comment'
import { createMessageService } from '../service/domain/blog/message'
import { createBlogImageService } from '../service/domain/blog/blog-image'
import { createToolService } from '../service/domain/blog/tool'
import { createSiteLinkService, type SiteLinkWriteStore } from '../service/domain/blog/site-link'
import { createSiteSettingsService, SITE_PROFILE_ID, type SiteSettingsWriteStore } from '../service/domain/blog/site-settings'
import type { SiteLinkSection } from '../lib/site-link-section'
import type { ComposeBlogArgs, Db } from './types'

type DbTransaction = Parameters<Parameters<Db['transaction']>[0]>[0]

const FEED_DESCRIPTION_HEAD_LENGTH = 4000
const ADJACENT_POST_LIMIT = 1
const SITE_TOOLS_SECTION = 'tools' satisfies SiteLinkSection
const SITE_LINK_SLUG_SUFFIX_LENGTH = 8
const MINUTE_MS = 60_000
const DAY_MS = 86_400_000
const BLOG_SEARCH_RATE_LIMIT = { windowMs: MINUTE_MS, maxRequests: 30 }
const BLOG_COMMENT_MINUTE_RATE_LIMIT = { windowMs: MINUTE_MS, maxRequests: 5 }
const BLOG_COMMENT_DAY_RATE_LIMIT = { windowMs: DAY_MS, maxRequests: 50 }

const createPostTagsJsonExpression = () =>
    sql<
        { tagId: number; tag: string }[]
    >`(SELECT COALESCE(JSON_ARRAYAGG(JSON_OBJECT('tagId', ${schema.tags.tagId}, 'tag', ${schema.tags.tag})), JSON_ARRAY()) FROM ${schema.postTags} LEFT JOIN ${schema.tags} ON ${schema.postTags.tagId} = ${schema.tags.tagId} WHERE ${schema.postTags.postId} = ${schema.posts.postId})`

const toBooleanFlag = (value: number | string | boolean) => Number(value) === 1

const createCommentCountExpression = () =>
    sql<number>`${new QueryBuilder()
        .select({ count: sql`COUNT(*)` })
        .from(schema.comments)
        .where(eq(schema.comments.postId, schema.posts.postId))}`.mapWith(Number)

const createHasDraftSelection = (isIncluded: boolean) => (isIncluded ? createHasDraftExpression() : sql`FALSE`.mapWith(toBooleanFlag))

const createDraftSavedAtExpression = () =>
    sql`${new QueryBuilder().select({ savedAt: schema.postDrafts.savedAt }).from(schema.postDrafts).where(eq(schema.postDrafts.postId, schema.posts.postId))}`

const createPostListSelection = (includeDraftFlag: boolean) => {
    const { posts, categories } = schema
    return {
        postId: posts.postId,
        categoryId: posts.categoryId,
        categoryName: categories.category,
        title: posts.title,
        description: posts.description,
        updatedAt: posts.updatedAt,
        createdAt: posts.createdAt,
        publishedAt: posts.publishedAt,
        views: posts.views,
        isPublished: posts.isPublished,
        isHide: posts.isHide,
        isNotice: posts.isNotice,
        isComment: posts.isComment,
        tags: createPostTagsJsonExpression(),
        commentCount: createCommentCountExpression(),
        hasDraft: createHasDraftSelection(includeDraftFlag),
    }
}

const createListVisibilityCondition = (visibility: PostListVisibility, now: Date) => {
    const { posts } = schema
    if (visibility.scope === 'public') return createPublicPostCondition(now)
    if (visibility.scope === 'status') return createPostStatusCondition(visibility.status, now)

    return and(
        visibility.isPublished !== undefined ? createLegacyPublishedCondition(visibility.isPublished, now) : undefined,
        visibility.isHide !== undefined ? eq(posts.isHide, visibility.isHide) : undefined,
    )
}

const createKeywordCondition = (keyword: string) => {
    const { posts, postTags, tags } = schema
    const pattern = `%${escapeLikePattern(keyword)}%`
    const tagNameMatch = new QueryBuilder()
        .select({ postId: postTags.postId })
        .from(postTags)
        .innerJoin(tags, eq(postTags.tagId, tags.tagId))
        .where(and(eq(postTags.postId, posts.postId), like(tags.tag, pattern)))

    return or(like(posts.title, pattern), like(posts.description, pattern), exists(tagNameMatch))
}

const createTagCondition = (tagIds: number[], tagMatch: PostListQuery['tagMatch']) => {
    const { posts, postTags } = schema
    const postTagMatch = and(eq(postTags.postId, posts.postId), inArray(postTags.tagId, tagIds))
    if (tagMatch === 'all') {
        const matchedTagCount = new QueryBuilder()
            .select({ count: sql`COUNT(DISTINCT ${postTags.tagId})` })
            .from(postTags)
            .where(postTagMatch)
        return sql`${matchedTagCount} = ${tagIds.length}`
    }

    return exists(new QueryBuilder().select({ postId: postTags.postId }).from(postTags).where(postTagMatch))
}

const createListOrder = (sort: PostListSort) => {
    const { posts } = schema
    if (sort === 'updatedAt') return [desc(posts.updatedAt), desc(posts.postId)]
    if (sort === 'draftSavedAt') return [desc(createDraftSavedAtExpression()), desc(posts.postId)]

    return [desc(posts.publishedAt), desc(posts.postId)]
}

const createStatusCountExpression = (status: PostListStatus, now: Date) => {
    const condition = createPostStatusCondition(status, now)
    if (!condition) return sql<number>`COUNT(*)`.mapWith(Number)

    return sql<number>`COUNT(CASE WHEN ${condition} THEN 1 END)`.mapWith(Number)
}

const createCategoryPostCountExpression = (now: Date) => {
    const { posts, categories } = schema
    return sql<number>`${new QueryBuilder()
        .select({ count: sql`COUNT(*)` })
        .from(posts)
        .where(and(eq(posts.categoryId, categories.categoryId), createPublicPostCondition(now)))}`.mapWith(Number)
}

const createTagPublicPostCondition = (now: Date) => and(eq(schema.postTags.tagId, schema.tags.tagId), createPublicPostCondition(now))

const createTagPostCountExpression = (now: Date) => {
    const { posts, postTags } = schema
    return sql<number>`${new QueryBuilder()
        .select({ count: sql`COUNT(*)` })
        .from(postTags)
        .innerJoin(posts, eq(postTags.postId, posts.postId))
        .where(createTagPublicPostCondition(now))}`.mapWith(Number)
}

const createTagHasPublicPostCondition = (now: Date) => {
    const { posts, postTags } = schema
    return exists(
        new QueryBuilder()
            .select({ postId: postTags.postId })
            .from(postTags)
            .innerJoin(posts, eq(postTags.postId, posts.postId))
            .where(createTagPublicPostCondition(now)),
    )
}

const createMessageImageOrder = () => {
    const { messageImages } = schema
    return [messageImages.messageId, sql`${messageImages.order} IS NULL`, messageImages.order, messageImages.imageId]
}

const selectSiteLinks = (executor: Pick<Db, 'select'>) => {
    const { siteTools } = schema
    return executor
        .select({
            id: siteTools.id,
            slug: siteTools.slug,
            section: siteTools.section,
            label: siteTools.label,
            href: siteTools.href,
            icon: siteTools.icon,
            sortOrder: siteTools.sortOrder,
            isHide: siteTools.isHide,
        })
        .from(siteTools)
        .orderBy(asc(siteTools.sortOrder), asc(siteTools.id))
}

const selectSiteProfile = (executor: Pick<Db, 'select'>) => {
    const { siteProfile } = schema
    return executor
        .select({
            name: siteProfile.name,
            handle: siteProfile.handle,
            roleLabel: siteProfile.roleLabel,
            tagline: siteProfile.tagline,
            logBio: siteProfile.logBio,
            startedOn: siteProfile.startedOn,
            location: siteProfile.location,
        })
        .from(siteProfile)
        .where(eq(siteProfile.id, SITE_PROFILE_ID))
}

const createSiteLinkWriteStore = (tx: DbTransaction) => {
    const { siteTools } = schema

    return {
        deleteSiteLinks: async (ids) => {
            await tx.delete(siteTools).where(inArray(siteTools.id, ids))
        },

        updateSiteLink: async (id, values) => {
            await tx.update(siteTools).set(values).where(eq(siteTools.id, id))
        },

        insertSiteLinks: async (values) => {
            await tx.insert(siteTools).values(values)
        },

        listSiteLinks: async () => selectSiteLinks(tx),
    } satisfies SiteLinkWriteStore
}

const createSiteSettingsWriteStore = (tx: DbTransaction) => {
    const { siteProfile } = schema

    return {
        ...createSiteLinkWriteStore(tx),

        getSiteProfile: async () => {
            const [profile] = await selectSiteProfile(tx)
            return profile ?? null
        },

        insertSiteProfile: async (values) => {
            await tx.insert(siteProfile).values(values)
        },

        updateSiteProfile: async (values) => {
            await tx.update(siteProfile).set(values).where(eq(siteProfile.id, SITE_PROFILE_ID))
        },
    } satisfies SiteSettingsWriteStore
}

const createPostWriteStore = (tx: DbTransaction) => {
    const { posts, postDrafts, postTags, tags, categories } = schema

    return {
        findExistingTagIds: async (tagIds) => {
            if (tagIds.length === 0) return []
            const rows = await tx.select({ tagId: tags.tagId }).from(tags).where(inArray(tags.tagId, tagIds))
            const existingTagIds = new Set(rows.map((row) => row.tagId))
            return tagIds.filter((tagId) => existingTagIds.has(tagId))
        },

        hasCategory: async (categoryId) => {
            const [category] = await tx
                .select({ categoryId: categories.categoryId })
                .from(categories)
                .where(eq(categories.categoryId, categoryId))
                .limit(1)
            return category !== undefined
        },

        insertPost: async (values) => {
            const [post] = await tx.insert(posts).values(values).$returningId()
            return post
        },

        updatePost: async ({ postId, revision, changes, notPublishedAt }) => {
            const [result] = await tx
                .update(posts)
                .set({ ...changes, revision: sql`${posts.revision} + 1` })
                .where(
                    and(
                        eq(posts.postId, postId),
                        eq(posts.revision, revision),
                        notPublishedAt ? createNotPublishedCondition(notPublishedAt) : undefined,
                    ),
                )
            return result.affectedRows > 0
        },

        replacePostTags: async (postId, tagIds) => {
            const currentRows = await tx.select({ tagId: postTags.tagId }).from(postTags).where(eq(postTags.postId, postId))
            const currentTagIds = new Set(currentRows.map((row) => row.tagId))
            const nextTagIds = new Set(tagIds)
            const removedTagIds = [...currentTagIds].filter((tagId) => !nextTagIds.has(tagId))
            const addedTagIds = [...nextTagIds].filter((tagId) => !currentTagIds.has(tagId))
            if (removedTagIds.length > 0) await tx.delete(postTags).where(and(eq(postTags.postId, postId), inArray(postTags.tagId, removedTagIds)))
            if (addedTagIds.length > 0) await tx.insert(postTags).values(addedTagIds.map((tagId) => ({ postId, tagId })))
        },

        insertPostDraft: async (values) => {
            await tx.insert(postDrafts).values({ ...values, createdAt: values.savedAt })
        },

        updatePostDraft: async ({ postId, revision, changes }) => {
            const [result] = await tx
                .update(postDrafts)
                .set({ ...changes, revision: sql`${postDrafts.revision} + 1` })
                .where(and(eq(postDrafts.postId, postId), eq(postDrafts.revision, revision)))
            return result.affectedRows > 0
        },

        deletePostDraft: async (postId) => {
            await tx.delete(postDrafts).where(eq(postDrafts.postId, postId))
        },
    } satisfies PostWriteStore
}

export const composeBlog = ({ db, env, storageService, imageProcessor, rateLimitStore }: ComposeBlogArgs) => {
    const now = () => new Date()

    const blogSearchRateLimiter = createRateLimiter(BLOG_SEARCH_RATE_LIMIT, rateLimitStore)
    const blogCommentMinuteRateLimiter = createRateLimiter(BLOG_COMMENT_MINUTE_RATE_LIMIT, rateLimitStore)
    const blogCommentDayRateLimiter = createRateLimiter(BLOG_COMMENT_DAY_RATE_LIMIT, rateLimitStore)

    const blogSearchCheckLimit = (key: string, path: string) => blogSearchRateLimiter.checkLimit(`blog-search:${key}:${path}`)

    const blogCommentCheckLimit = async (key: string, path: string) => {
        const [minute, day] = await Promise.all([
            blogCommentMinuteRateLimiter.checkLimit(`blog-comment-minute:${key}:${path}`),
            blogCommentDayRateLimiter.checkLimit(`blog-comment-day:${key}:${path}`),
        ])
        return minute.allowed ? day : minute
    }

    const postService = createPostService({
        now,
        imagePublicBaseUrl: storageService.getUrl(''),
        db: {
            getPostList: async (params) => {
                const { posts, categories } = schema
                const where = and(
                    createListVisibilityCondition(params.visibility, params.now),
                    params.keyword ? createKeywordCondition(params.keyword) : undefined,
                    params.categoryId ? eq(posts.categoryId, params.categoryId) : undefined,
                    params.tagIds.length > 0 ? createTagCondition(params.tagIds, params.tagMatch) : undefined,
                    params.isNotice !== undefined ? eq(posts.isNotice, params.isNotice) : undefined,
                )

                const listQuery = db
                    .select(createPostListSelection(params.includeDraftFlag))
                    .from(posts)
                    .leftJoin(categories, eq(posts.categoryId, categories.categoryId))
                    .where(where)
                    .orderBy(...createListOrder(params.sort))
                    .limit(params.limit)
                    .offset(params.offset)

                const countQuery = db
                    .select({ count: sql<number>`COUNT(*)` })
                    .from(posts)
                    .where(where)

                const [data, [{ count }]] = await Promise.all([listQuery, countQuery])

                return { data, total: count }
            },

            getPostById: async (id, options) => {
                const { posts, categories } = schema

                const [post] = await db
                    .select({ ...createPostListSelection(options.includeDraftFlag), revision: posts.revision })
                    .from(posts)
                    .leftJoin(categories, eq(posts.categoryId, categories.categoryId))
                    .where(eq(posts.postId, id))
                    .limit(1)

                return post ?? null
            },

            getAdjacentPosts: async ({ postId, publishedAt, now: requestedAt }) => {
                const { posts, categories } = schema
                const selection = {
                    postId: posts.postId,
                    title: posts.title,
                    categoryId: posts.categoryId,
                    categoryName: categories.category,
                    publishedAt: posts.publishedAt,
                }
                const publicCondition = createPublicPostCondition(requestedAt)

                const prevQuery = db
                    .select(selection)
                    .from(posts)
                    .leftJoin(categories, eq(posts.categoryId, categories.categoryId))
                    .where(
                        and(
                            publicCondition,
                            or(lt(posts.publishedAt, publishedAt), and(eq(posts.publishedAt, publishedAt), lt(posts.postId, postId))),
                        ),
                    )
                    .orderBy(desc(posts.publishedAt), desc(posts.postId))
                    .limit(ADJACENT_POST_LIMIT)

                const nextQuery = db
                    .select(selection)
                    .from(posts)
                    .leftJoin(categories, eq(posts.categoryId, categories.categoryId))
                    .where(
                        and(
                            publicCondition,
                            or(gt(posts.publishedAt, publishedAt), and(eq(posts.publishedAt, publishedAt), gt(posts.postId, postId))),
                        ),
                    )
                    .orderBy(asc(posts.publishedAt), asc(posts.postId))
                    .limit(ADJACENT_POST_LIMIT)

                const [[prev], [next]] = await Promise.all([prevQuery, nextQuery])

                return { prev: prev ?? null, next: next ?? null }
            },

            getFeedPosts: async ({ limit, now: requestedAt }) => {
                const { posts, categories } = schema
                return db
                    .select({
                        postId: posts.postId,
                        title: posts.title,
                        categoryId: posts.categoryId,
                        categoryName: categories.category,
                        tags: createPostTagsJsonExpression(),
                        updatedAt: posts.updatedAt,
                        publishedAt: posts.publishedAt,
                        descriptionHead: sql<string>`LEFT(${posts.description}, ${FEED_DESCRIPTION_HEAD_LENGTH})`,
                    })
                    .from(posts)
                    .leftJoin(categories, eq(posts.categoryId, categories.categoryId))
                    .where(createPublicPostCondition(requestedAt))
                    .orderBy(desc(posts.publishedAt), desc(posts.postId))
                    .limit(limit)
            },

            getPostDraft: async (postId) => {
                const { postDrafts } = schema
                const [draft] = await db
                    .select({
                        title: postDrafts.title,
                        description: postDrafts.description,
                        categoryId: postDrafts.categoryId,
                        tagIds: postDrafts.tagIds,
                        isNotice: postDrafts.isNotice,
                        isHide: postDrafts.isHide,
                        isComment: postDrafts.isComment,
                        revision: postDrafts.revision,
                        baseRevision: postDrafts.baseRevision,
                        savedAt: postDrafts.savedAt,
                    })
                    .from(postDrafts)
                    .where(eq(postDrafts.postId, postId))
                    .limit(1)
                return draft ?? null
            },

            getImageAssetDimensions: async (r2Keys) => {
                const { imageAssets } = schema
                return db
                    .select({ r2Key: imageAssets.r2Key, width: imageAssets.width, height: imageAssets.height })
                    .from(imageAssets)
                    .where(inArray(imageAssets.r2Key, r2Keys))
            },

            countPostsByStatus: async (requestedAt) => {
                const [counts] = await db
                    .select({
                        published: createStatusCountExpression('published', requestedAt),
                        scheduled: createStatusCountExpression('scheduled', requestedAt),
                        draft: createStatusCountExpression('draft', requestedAt),
                        hidden: createStatusCountExpression('hidden', requestedAt),
                        revising: createStatusCountExpression('revising', requestedAt),
                    })
                    .from(schema.posts)
                return counts
            },

            getPostIdById: async (id) => {
                const [post] = await db.select({ postId: schema.posts.postId }).from(schema.posts).where(eq(schema.posts.postId, id)).limit(1)
                return post ?? null
            },

            runPostInsert: async (write) => db.transaction(async (tx) => write(createPostWriteStore(tx))),

            runLockedPostWrite: async (postId, write) =>
                db.transaction(async (tx) => {
                    const { posts, postDrafts } = schema
                    const [post] = await tx
                        .select({
                            postId: posts.postId,
                            title: posts.title,
                            description: posts.description,
                            categoryId: posts.categoryId,
                            isPublished: posts.isPublished,
                            isHide: posts.isHide,
                            isNotice: posts.isNotice,
                            isComment: posts.isComment,
                            publishedAt: posts.publishedAt,
                            revision: posts.revision,
                        })
                        .from(posts)
                        .where(eq(posts.postId, postId))
                        .limit(1)
                        .for('update')
                    if (!post) return null

                    const [draft] = await tx
                        .select({
                            title: postDrafts.title,
                            description: postDrafts.description,
                            categoryId: postDrafts.categoryId,
                            tagIds: postDrafts.tagIds,
                            revision: postDrafts.revision,
                        })
                        .from(postDrafts)
                        .where(eq(postDrafts.postId, postId))
                        .limit(1)

                    return write({ post, draft: draft ?? null }, createPostWriteStore(tx))
                }),

            deletePost: async (postId) => {
                const { posts, comments } = schema
                await db.transaction(async (tx) => {
                    await tx.delete(comments).where(eq(comments.postId, postId))
                    await tx.delete(posts).where(eq(posts.postId, postId))
                })
                return { postId }
            },

            incrementViews: async (postId) => {
                await db
                    .update(schema.posts)
                    .set({ views: sql`${schema.posts.views} + 1` })
                    .where(eq(schema.posts.postId, postId))
            },
        },
    })

    const commentService = createCommentService({
        now,
        db: {
            getCommentTargetPost: async (postId) => {
                const { posts } = schema
                const [post] = await db
                    .select({ isComment: posts.isComment, isPublished: posts.isPublished, isHide: posts.isHide, publishedAt: posts.publishedAt })
                    .from(posts)
                    .where(eq(posts.postId, postId))
                    .limit(1)
                return post ?? null
            },

            getCommentsByPostId: async (postId) => {
                const { comments, user } = schema
                const data = await db
                    .select({
                        commentId: comments.commentId,
                        postId: comments.postId,
                        userId: comments.userId,
                        comment: comments.comment,
                        updatedAt: comments.updatedAt,
                        createdAt: comments.createdAt,
                        isHide: comments.isHide,
                        userName: user.name,
                        userImage: user.image,
                    })
                    .from(comments)
                    .leftJoin(user, eq(comments.userId, user.id))
                    .where(eq(comments.postId, postId))
                    .orderBy(desc(comments.createdAt), desc(comments.commentId))

                return data.map((c) => ({
                    ...c,
                    userName: c.userName ?? '',
                }))
            },

            getCommentById: async (commentId) => {
                const { comments, user } = schema
                const [comment] = await db
                    .select({
                        commentId: comments.commentId,
                        postId: comments.postId,
                        userId: comments.userId,
                        comment: comments.comment,
                        updatedAt: comments.updatedAt,
                        createdAt: comments.createdAt,
                        isHide: comments.isHide,
                        userName: user.name,
                        userImage: user.image,
                    })
                    .from(comments)
                    .leftJoin(user, eq(comments.userId, user.id))
                    .where(eq(comments.commentId, commentId))
                    .limit(1)

                if (!comment) return null
                return { ...comment, userName: comment.userName ?? '' }
            },

            insertComment: async (data) => {
                const [comment] = await db
                    .insert(schema.comments)
                    .values({
                        postId: data.postId,
                        userId: data.userId,
                        comment: data.comment,
                        isHide: data.isHide,
                        updatedAt: new Date(),
                        createdAt: new Date(),
                    })
                    .$returningId()
                return comment
            },

            updateComment: async (commentId, data) => {
                const updateData: Record<string, unknown> = { updatedAt: new Date() }
                if (data.comment !== undefined) updateData.comment = data.comment
                if (data.isHide !== undefined) updateData.isHide = data.isHide
                await db.update(schema.comments).set(updateData).where(eq(schema.comments.commentId, commentId))
            },

            deleteComment: async (commentId) => {
                await db.delete(schema.comments).where(eq(schema.comments.commentId, commentId))
            },
        },
    })

    const messageService = createMessageService({
        db: {
            getUserProfile: async (userId) => {
                const { user, follows } = schema
                const [result] = await db
                    .select({
                        id: user.id,
                        name: user.name,
                        image: user.image,
                        followersCount: sql<number>`(SELECT COUNT(*) FROM ${follows} WHERE ${follows.followingId} = ${user.id})`,
                        followingCount: sql<number>`(SELECT COUNT(*) FROM ${follows} WHERE ${follows.followerId} = ${user.id})`,
                    })
                    .from(user)
                    .where(eq(user.id, userId))
                    .limit(1)

                return result ?? null
            },

            getMessagesByUserId: async ({ userId, page, size }) => {
                const { messages, user, messageImages, imageAssets } = schema
                const offset = (page - 1) * size

                const listQuery = db
                    .select({
                        id: messages.id,
                        userId: messages.userId,
                        body: messages.body,
                        replyToId: messages.replyToId,
                        retweetOfId: messages.retweetOfId,
                        createdAt: messages.createdAt,
                        updatedAt: messages.updatedAt,
                        deletedAt: messages.deletedAt,
                        userName: user.name,
                        userImage: user.image,
                    })
                    .from(messages)
                    .leftJoin(user, eq(messages.userId, user.id))
                    .where(and(eq(messages.userId, userId), isNull(messages.deletedAt)))
                    .orderBy(desc(messages.createdAt), desc(messages.id))
                    .limit(size)
                    .offset(offset)

                const countQuery = db
                    .select({ total: sql<number>`COUNT(*)` })
                    .from(messages)
                    .where(and(eq(messages.userId, userId), isNull(messages.deletedAt)))

                const [data, [{ total }]] = await Promise.all([listQuery, countQuery])

                const totalPages = Math.ceil(total / size)

                const messageIds = data.map((msg) => msg.id)
                const imageRows =
                    messageIds.length === 0
                        ? []
                        : await db
                              .select({
                                  messageId: messageImages.messageId,
                                  id: imageAssets.id,
                                  r2Key: imageAssets.r2Key,
                                  mimeType: imageAssets.mimeType,
                                  width: imageAssets.width,
                                  height: imageAssets.height,
                              })
                              .from(messageImages)
                              .leftJoin(imageAssets, eq(messageImages.imageId, imageAssets.id))
                              .where(inArray(messageImages.messageId, messageIds))
                              .orderBy(...createMessageImageOrder())

                const imagesByMessageId = new Map<
                    string,
                    { id: string; url: string; mimeType: string; width: number | null; height: number | null }[]
                >()
                for (const row of imageRows) {
                    const images = imagesByMessageId.get(row.messageId) ?? []
                    images.push({
                        id: row.id!,
                        url: `https://blogimg.gumyo.net/${row.r2Key}`,
                        mimeType: row.mimeType!,
                        width: row.width,
                        height: row.height,
                    })
                    imagesByMessageId.set(row.messageId, images)
                }

                const content = data.map((msg) => ({
                    id: msg.id,
                    userId: msg.userId,
                    body: msg.body,
                    replyToId: msg.replyToId,
                    retweetOfId: msg.retweetOfId,
                    createdAt: msg.createdAt,
                    updatedAt: msg.updatedAt,
                    deletedAt: msg.deletedAt,
                    images: imagesByMessageId.get(msg.id) ?? [],
                    user: {
                        id: msg.userId,
                        name: msg.userName ?? '',
                        image: msg.userImage,
                    },
                }))

                return {
                    content,
                    totalElements: total,
                    totalPages,
                    prev: page > 1 ? page - 1 : null,
                    next: page < totalPages ? page + 1 : null,
                }
            },

            insertMessage: async (data) => {
                const messageId = crypto.randomUUID()
                const now = new Date()
                await db.transaction(async (tx) => {
                    await tx.insert(schema.messages).values({
                        id: messageId,
                        userId: data.userId,
                        body: data.body,
                        replyToId: data.replyToId,
                        retweetOfId: data.retweetOfId,
                        createdAt: now,
                        updatedAt: now,
                    })
                    if (data.imageIds.length === 0) return
                    await tx.insert(schema.messageImages).values(
                        data.imageIds.map((imageId, index) => ({
                            messageId,
                            imageId,
                            order: index,
                            createdAt: now,
                        })),
                    )
                })
                return { id: messageId }
            },

            deleteMessage: async (messageId) => {
                await db.update(schema.messages).set({ deletedAt: new Date() }).where(eq(schema.messages.id, messageId))
                return { id: messageId }
            },

            getMessageById: async (messageId) => {
                const { messages, user, messageImages, imageAssets } = schema
                const [msg] = await db
                    .select({
                        id: messages.id,
                        userId: messages.userId,
                        body: messages.body,
                        replyToId: messages.replyToId,
                        retweetOfId: messages.retweetOfId,
                        createdAt: messages.createdAt,
                        updatedAt: messages.updatedAt,
                        deletedAt: messages.deletedAt,
                        userName: user.name,
                        userImage: user.image,
                    })
                    .from(messages)
                    .leftJoin(user, eq(messages.userId, user.id))
                    .where(eq(messages.id, messageId))
                    .limit(1)

                if (!msg) return null

                const imgs = await db
                    .select({
                        id: imageAssets.id,
                        r2Key: imageAssets.r2Key,
                        mimeType: imageAssets.mimeType,
                        width: imageAssets.width,
                        height: imageAssets.height,
                    })
                    .from(messageImages)
                    .leftJoin(imageAssets, eq(messageImages.imageId, imageAssets.id))
                    .where(eq(messageImages.messageId, messageId))
                    .orderBy(...createMessageImageOrder())

                return {
                    id: msg.id,
                    userId: msg.userId,
                    body: msg.body,
                    replyToId: msg.replyToId,
                    retweetOfId: msg.retweetOfId,
                    createdAt: msg.createdAt,
                    updatedAt: msg.updatedAt,
                    deletedAt: msg.deletedAt,
                    images: imgs.map((i) => ({
                        id: i.id!,
                        url: `https://blogimg.gumyo.net/${i.r2Key}`,
                        mimeType: i.mimeType!,
                        width: i.width,
                        height: i.height,
                    })),
                    user: {
                        id: msg.userId,
                        name: msg.userName ?? '',
                        image: msg.userImage,
                    },
                }
            },
        },
    })

    const blogImageService = createBlogImageService({
        storage: {
            getUrl: storageService.getUrl,
            delete: storageService.del,
        },
        db: {
            insertImageAsset: async (data) => {
                await db.insert(schema.imageAssets).values({
                    ...data,
                    createdAt: new Date(),
                    updatedAt: new Date(),
                })
            },
            getImageAssetById: async (id: string) => {
                const [row] = await db
                    .select({ r2Key: schema.imageAssets.r2Key })
                    .from(schema.imageAssets)
                    .where(eq(schema.imageAssets.id, id))
                    .limit(1)
                return row ?? null
            },
            deleteImageAsset: async (id: string) => {
                await db.delete(schema.imageAssets).where(eq(schema.imageAssets.id, id))
            },
            getImageList: async () => {
                const usedInMessages = db.select({ imageId: schema.messageImages.imageId }).from(schema.messageImages)
                const rows = await db
                    .select({
                        id: schema.imageAssets.id,
                        r2Key: schema.imageAssets.r2Key,
                        mimeType: schema.imageAssets.mimeType,
                        sizeBytes: schema.imageAssets.sizeBytes,
                        width: schema.imageAssets.width,
                        height: schema.imageAssets.height,
                        createdAt: schema.imageAssets.createdAt,
                    })
                    .from(schema.imageAssets)
                    .where(notInArray(schema.imageAssets.id, usedInMessages))
                    .orderBy(desc(schema.imageAssets.createdAt))
                return rows.map((row) => ({
                    id: row.id,
                    r2Key: row.r2Key,
                    url: storageService.getUrl(row.r2Key),
                    mimeType: row.mimeType,
                    sizeBytes: row.sizeBytes,
                    width: row.width,
                    height: row.height,
                    createdAt: row.createdAt.toISOString(),
                }))
            },
        },
        bucket: env.R2_BUCKET ?? 'blog-cloud',
        generateId: () => crypto.randomUUID(),
        tokenSecret: env.UPLOAD_SERVER_SECRET ?? '',
        uploadServerUrl: env.UPLOAD_SERVER_URL ?? '',
    })

    const categoryDb = {
        getCategoryList: async () => {
            const { categories } = schema
            return db
                .select({
                    categoryId: categories.categoryId,
                    category: categories.category,
                    isHide: categories.isHide,
                    postCount: createCategoryPostCountExpression(now()),
                })
                .from(categories)
                .where(eq(categories.isHide, false))
        },
        createCategory: async (category: string) => {
            const [result] = await db.insert(schema.categories).values({ category, isHide: false }).$returningId()
            return { categoryId: result.categoryId, category, isHide: false }
        },
    }

    const tagDb = {
        getTagList: async ({ publicOnly }: { publicOnly: boolean }) => {
            const { tags } = schema
            const requestedAt = now()
            return db
                .select({ tagId: tags.tagId, tag: tags.tag, postCount: createTagPostCountExpression(requestedAt) })
                .from(tags)
                .where(publicOnly ? createTagHasPublicPostCondition(requestedAt) : undefined)
        },
        createTag: async (tag: string) => {
            const [result] = await db.insert(schema.tags).values({ tag }).$returningId()
            return { tagId: result.tagId, tag }
        },
    }

    const toolService = createToolService({
        db: {
            getVisibleSiteTools: async () => {
                const { siteTools } = schema
                return db
                    .select({
                        id: siteTools.id,
                        slug: siteTools.slug,
                        label: siteTools.label,
                        href: siteTools.href,
                        icon: siteTools.icon,
                        sortOrder: siteTools.sortOrder,
                    })
                    .from(siteTools)
                    .where(and(eq(siteTools.isHide, false), eq(siteTools.section, SITE_TOOLS_SECTION)))
                    .orderBy(asc(siteTools.sortOrder), asc(siteTools.id))
            },
        },
    })

    const getVisibleSiteLinks = async () => {
        const { siteTools } = schema
        return db
            .select({
                id: siteTools.id,
                slug: siteTools.slug,
                section: siteTools.section,
                label: siteTools.label,
                href: siteTools.href,
                icon: siteTools.icon,
                sortOrder: siteTools.sortOrder,
            })
            .from(siteTools)
            .where(eq(siteTools.isHide, false))
            .orderBy(asc(siteTools.sortOrder), asc(siteTools.id))
    }
    const createSlugSuffix = () => crypto.randomUUID().replaceAll('-', '').slice(0, SITE_LINK_SLUG_SUFFIX_LENGTH)

    const siteLinkService = createSiteLinkService({
        db: {
            getVisibleSiteLinks,
            listSiteLinks: async () => selectSiteLinks(db),
            runLockedSiteLinkWrite: async (write) =>
                db.transaction(async (tx) => {
                    const rows = await selectSiteLinks(tx).for('update')
                    return write(rows, createSiteLinkWriteStore(tx))
                }),
        },
        now,
        createSlugSuffix,
    })

    const siteSettingsService = createSiteSettingsService({
        db: {
            getSiteProfile: async () => {
                const [profile] = await selectSiteProfile(db)
                return profile ?? null
            },
            getVisibleSiteLinks,
            listSiteLinks: async () => selectSiteLinks(db),
            runLockedSiteSettingsWrite: async (write) =>
                db.transaction(async (tx) => {
                    const [profile] = await selectSiteProfile(tx).for('update')
                    const links = await selectSiteLinks(tx).for('update')
                    return write({ profile: profile ?? null, links }, createSiteSettingsWriteStore(tx))
                }),
        },
        now,
        createSlugSuffix,
    })

    const adminDb = {
        getAllUsers: async () => {
            const { user: u, posts, comments } = schema
            return db
                .select({
                    id: u.id,
                    name: u.name,
                    email: u.email,
                    image: u.image,
                    role: u.role,
                    createdAt: u.createdAt,
                    postsCount: sql<number>`0`,
                    commentsCount: sql<number>`(SELECT COUNT(*) FROM ${comments} WHERE ${comments.userId} = ${u.id})`,
                })
                .from(u)
                .orderBy(desc(u.createdAt))
        },
        getAllPosts: async () => {
            const { posts, categories } = schema
            const requestedAt = now()
            const rows = await db
                .select({
                    postId: posts.postId,
                    categoryId: posts.categoryId,
                    categoryName: categories.category,
                    title: posts.title,
                    isPublished: posts.isPublished,
                    isHide: posts.isHide,
                    createdAt: posts.createdAt,
                    publishedAt: posts.publishedAt,
                    hasDraft: createHasDraftExpression(),
                })
                .from(posts)
                .leftJoin(categories, eq(posts.categoryId, categories.categoryId))
                .orderBy(desc(posts.createdAt))
            return rows.map((row) => ({ ...row, status: derivePostStatus(row, requestedAt) }))
        },
        getAllComments: async () => {
            const { comments, posts, user } = schema
            const data = await db
                .select({
                    commentId: comments.commentId,
                    postId: comments.postId,
                    postTitle: posts.title,
                    userId: comments.userId,
                    userName: user.name,
                    comment: comments.comment,
                    isHide: comments.isHide,
                    createdAt: comments.createdAt,
                })
                .from(comments)
                .leftJoin(posts, eq(comments.postId, posts.postId))
                .leftJoin(user, eq(comments.userId, user.id))
                .orderBy(desc(comments.createdAt))
            return data.map((c) => ({
                ...c,
                postTitle: c.postTitle ?? '',
                userName: c.userName ?? '',
            }))
        },
        deleteUser: async (userId: string) => {
            await db.delete(schema.user).where(eq(schema.user.id, userId))
            return { id: userId }
        },
    }

    return {
        postService,
        commentService,
        messageService,
        blogImageService,
        toolService,
        siteLinkService,
        siteSettingsService,
        categoryDb,
        tagDb,
        adminDb,
        blogSearchCheckLimit,
        blogCommentCheckLimit,
    }
}
