import { and, eq, exists, gt, isNull, lte, or, type SQL } from 'drizzle-orm'
import { QueryBuilder } from 'drizzle-orm/mysql-core'
import { postDrafts, posts } from '../db/schema'

export const POST_LIST_STATUSES = ['all', 'published', 'scheduled', 'draft', 'hidden', 'revising'] as const

export type PostListStatus = (typeof POST_LIST_STATUSES)[number]

export const POST_STATUSES = ['draft', 'scheduled', 'published'] as const

export type PostStatus = (typeof POST_STATUSES)[number]

type PostPublishState = { isPublished: boolean; publishedAt: Date | null }

const DATETIME_PRECISION_MS = 1000
const DAY_MS = 24 * 60 * 60 * 1000
const PUBLISHED_AT_MIN = new Date('2000-01-01T00:00:00.000Z')
const PUBLISHED_AT_MAX_LEAD_DAYS = 366
const DRAFT_REVISION_NONE = 0

const toBooleanFlag = (value: number | string | boolean) => Number(value) === 1

const isPublishTimeReached = (publishedAt: Date | null, now: Date) => publishedAt !== null && publishedAt.getTime() <= now.getTime()

const truncateToDatetimePrecision = (date: Date) => new Date(Math.floor(date.getTime() / DATETIME_PRECISION_MS) * DATETIME_PRECISION_MS)

const isPublishedAtInRange = (requested: Date, now: Date) =>
    requested.getTime() >= PUBLISHED_AT_MIN.getTime() && requested.getTime() <= now.getTime() + PUBLISHED_AT_MAX_LEAD_DAYS * DAY_MS

export const createPublicPostCondition = (now: Date) => and(eq(posts.isPublished, true), eq(posts.isHide, false), lte(posts.publishedAt, now))

const createDraftCondition = () => eq(posts.isPublished, false)

export const createLegacyPublishedCondition = (isPublished: boolean, now: Date) => {
    if (!isPublished) return createDraftCondition()

    return and(eq(posts.isPublished, true), lte(posts.publishedAt, now))
}

export const createNotPublishedCondition = (now: Date) => or(createDraftCondition(), isNull(posts.publishedAt), gt(posts.publishedAt, now))

export const createRevisingCondition = () =>
    exists(new QueryBuilder().select({ postId: postDrafts.postId }).from(postDrafts).where(eq(postDrafts.postId, posts.postId)))

export const createHasDraftExpression = () => createRevisingCondition().mapWith(toBooleanFlag)

const POST_STATUS_CONDITIONS = {
    all: () => undefined,
    published: createPublicPostCondition,
    scheduled: (now) => and(eq(posts.isPublished, true), eq(posts.isHide, false), or(isNull(posts.publishedAt), gt(posts.publishedAt, now))),
    draft: createDraftCondition,
    hidden: () => and(eq(posts.isPublished, true), eq(posts.isHide, true)),
    revising: createRevisingCondition,
} satisfies Record<PostListStatus, (now: Date) => SQL | undefined>

export const createPostStatusCondition = (status: PostListStatus, now: Date) => POST_STATUS_CONDITIONS[status](now)

export const derivePostStatus = (row: PostPublishState, now: Date) => {
    if (!row.isPublished) return 'draft' as const satisfies PostStatus
    if (isPublishTimeReached(row.publishedAt, now)) return 'published' as const satisfies PostStatus

    return 'scheduled' as const satisfies PostStatus
}

export const isPublicPost = (row: PostPublishState & { isHide: boolean }, now: Date) => !row.isHide && derivePostStatus(row, now) === 'published'

export const resolvePublishedAtOnPublish = ({
    current,
    requested,
    now,
}: {
    current: PostPublishState | null
    requested?: Date | null
    now: Date
}) => {
    if (requested) {
        if (!isPublishedAtInRange(requested, now)) return { success: false as const, reason: 'out_of_range' as const }

        const isCurrentlyPublished = current !== null && derivePostStatus(current, now) === 'published'
        if (isCurrentlyPublished && requested.getTime() > now.getTime()) return { success: false as const, reason: 'future_on_published' as const }

        return { success: true as const, publishedAt: truncateToDatetimePrecision(requested) }
    }

    const currentPublishedAt = current?.publishedAt ?? null
    if (currentPublishedAt && isPublishTimeReached(currentPublishedAt, now)) return { success: true as const, publishedAt: currentPublishedAt }

    return { success: true as const, publishedAt: truncateToDatetimePrecision(now) }
}

export const resolvePublishedAtOnUnpublish = ({ current, now }: { current: Pick<PostPublishState, 'publishedAt'>; now: Date }) => {
    if (current.publishedAt && current.publishedAt.getTime() > now.getTime()) return null

    return current.publishedAt
}

export const formatRevision = (postRevision: number, draftRevision: number | null) => `${postRevision}.${draftRevision ?? DRAFT_REVISION_NONE}`
