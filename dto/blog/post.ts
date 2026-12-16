import { z } from 'zod'
import { POST_LIST_STATUSES } from '../../lib/post-visibility'

export const POST_LIST_VIEWS = ['full', 'summary'] as const
export const POST_TAG_MATCHES = ['any', 'all'] as const
export const POST_TITLE_MAX_LENGTH = 255
export const POST_DESCRIPTION_MAX_LENGTH = 300_000
export const POST_TAG_IDS_MAX_COUNT = 50

const POST_STATUSES = ['draft', 'scheduled', 'published'] as const
const KEYWORD_MAX_LENGTH = 100
const TAG_IDS_MAX_COUNT = 10
const TAG_IDS_SEPARATOR = ','
const FEED_LIMIT_MAX = 5000

const tagIdsQuerySchema = z
    .union([z.string(), z.array(z.string())])
    .transform((value) =>
        (Array.isArray(value) ? value : [value])
            .flatMap((part) => part.split(TAG_IDS_SEPARATOR))
            .map((part) => part.trim())
            .filter((part) => part.length > 0)
            .map(Number),
    )
    .pipe(z.array(z.number().int().positive()).max(TAG_IDS_MAX_COUNT))

export const postListQuerySchema = z.object({
    page: z.coerce.number().int().positive().default(1),
    limit: z.coerce.number().int().min(1).max(100).default(20),
    view: z.enum(POST_LIST_VIEWS).default('full'),
    keyword: z.string().trim().max(KEYWORD_MAX_LENGTH).optional(),
    categoryId: z.coerce.number().int().positive().optional(),
    tagId: z.coerce.number().int().positive().optional(),
    tagIds: tagIdsQuerySchema.optional(),
    tagMatch: z.enum(POST_TAG_MATCHES).default('any'),
    isPublished: z
        .enum(['true', 'false'])
        .transform((v) => v === 'true')
        .optional(),
    isHide: z
        .enum(['true', 'false'])
        .transform((v) => v === 'true')
        .optional(),
    isNotice: z
        .enum(['true', 'false'])
        .transform((v) => v === 'true')
        .optional(),
    status: z.enum(POST_LIST_STATUSES).optional(),
})

export const postFeedQuerySchema = z.object({
    limit: z.coerce.number().int().min(1).max(FEED_LIMIT_MAX).default(FEED_LIMIT_MAX),
})

export const postIdParamSchema = z.object({
    id: z.coerce.number().int().positive(),
})

const postTitleSchema = z.string().max(POST_TITLE_MAX_LENGTH)
const postDescriptionSchema = z.string().max(POST_DESCRIPTION_MAX_LENGTH)
const postCategoryIdSchema = z.number().int().positive()
const postTagIdSchema = z.number().int().positive()
const postTagIdsSchema = z.array(postTagIdSchema).max(POST_TAG_IDS_MAX_COUNT)
const postPublishedAtSchema = z.iso
    .datetime({ offset: true })
    .transform((value) => new Date(value))
    .nullable()
    .optional()
const postRevisionSchema = z.string()

export const postContentSchema = z.object({
    title: postTitleSchema,
    description: postDescriptionSchema,
    categoryId: postCategoryIdSchema.nullable(),
    tagIds: postTagIdsSchema,
    isNotice: z.boolean(),
    isHide: z.boolean(),
    isComment: z.boolean(),
})

export const postCreateSchema = z.object({
    title: postTitleSchema.optional(),
    description: postDescriptionSchema.optional(),
    categoryId: postCategoryIdSchema.nullable().optional(),
    tagIds: postTagIdsSchema.default([]),
    isNotice: z.boolean().optional(),
    isHide: z.boolean().optional(),
    isComment: z.boolean().optional(),
    isPublished: z.boolean().default(false),
    publishedAt: postPublishedAtSchema,
})

export const postUpdateSchema = z.object({
    title: postTitleSchema.min(1).optional(),
    description: postDescriptionSchema.min(1).optional(),
    categoryId: postCategoryIdSchema.optional(),
    tagIds: z.array(postTagIdSchema).optional(),
    isPublished: z.boolean().optional(),
    isHide: z.boolean().optional(),
    isNotice: z.boolean().optional(),
    isComment: z.boolean().optional(),
    publishedAt: postPublishedAtSchema,
    revision: postRevisionSchema.optional(),
})

export const postDraftSaveSchema = postContentSchema.extend({
    revision: postRevisionSchema,
    force: z.boolean().default(false),
})

export const postPublishSchema = z.object({
    content: postContentSchema,
    publishedAt: postPublishedAtSchema,
    revision: postRevisionSchema,
    force: z.boolean().default(false),
})

export const postUnpublishSchema = z.object({
    content: postContentSchema,
    revision: postRevisionSchema,
    force: z.boolean().default(false),
})

const postTagResponseSchema = z.object({ tagId: z.number(), tag: z.string() })

export const postResponseSchema = z.object({
    postId: z.number(),
    categoryId: z.number().nullable(),
    categoryName: z.string().nullable(),
    title: z.string(),
    description: z.string(),
    updatedAt: z.string(),
    createdAt: z.string(),
    views: z.number(),
    isPublished: z.boolean(),
    isHide: z.boolean(),
    isNotice: z.boolean(),
    isComment: z.boolean(),
    tags: z.array(postTagResponseSchema),
    publishedAt: z.string().nullable(),
    status: z.enum(POST_STATUSES),
    excerpt: z.string(),
    readingMinutes: z.number(),
    commentCount: z.number(),
    hasDraft: z.boolean(),
})

export type PostListQuery = z.infer<typeof postListQuerySchema>
export type PostFeedQuery = z.infer<typeof postFeedQuerySchema>
export type PostContentInput = z.infer<typeof postContentSchema>
export type PostCreateInput = z.infer<typeof postCreateSchema>
export type PostUpdateInput = z.infer<typeof postUpdateSchema>
export type PostDraftSaveInput = z.infer<typeof postDraftSaveSchema>
export type PostPublishInput = z.infer<typeof postPublishSchema>
export type PostUnpublishInput = z.infer<typeof postUnpublishSchema>
