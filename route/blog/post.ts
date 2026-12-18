import { Hono } from 'hono'
import { describeRoute, validator } from 'hono-openapi'
import { z } from 'zod'
import { withErrorHandling } from '../../lib/with-error-handling'
import { createAppError } from '../../lib/error'
import { successResponse, paginatedResponse } from '../../lib/api-response'
import { errorResponses } from '../../dto/error-response'
import { getClientIp } from '../../lib/client-ip'
import { enforceRateLimit, type CheckLimitFn } from '../../lib/with-rate-limit'
import {
    postListQuerySchema,
    postFeedQuerySchema,
    postCreateSchema,
    postUpdateSchema,
    postDraftSaveSchema,
    postPublishSchema,
    postUnpublishSchema,
} from '../../dto/blog/post'
import type { PostService } from '../../service/domain/blog/post'

type SessionContext = { req: { raw: { headers: Headers } } }

type PostRouteDeps = {
    postService: PostService
    getSession: (c: SessionContext) => Promise<{ user: { id: string; role: string | null } } | null>
    searchCheckLimit?: CheckLimitFn
}

const BLOG_SEARCH_RATE_LIMIT_PATH = 'blog:search'

const parsePostId = (rawId: string | undefined) => {
    const id = Number(rawId)
    if (isNaN(id)) throw createAppError('BLOG_POST_NOT_FOUND')
    return id
}

const requirePostResult = <T>(result: T | null) => {
    if (!result) throw createAppError('BLOG_POST_NOT_FOUND')
    return result
}

export const createPostRoute = (deps: PostRouteDeps) => {
    const route = new Hono()

    const requireAdmin = async (c: SessionContext) => {
        const session = await deps.getSession(c)
        if (!session) throw createAppError('UNAUTHORIZED')
        if (session.user.role !== 'admin') throw createAppError('FORBIDDEN')
    }

    route.get(
        '/',
        describeRoute({
            tags: ['Blog'],
            summary: '게시글 목록 조회',
            responses: {
                200: { description: '게시글 목록' },
                ...errorResponses(['RATE_LIMIT_EXCEEDED']),
            },
        }),
        validator('query', postListQuerySchema),
        withErrorHandling(async (c) => {
            const query = c.req.valid('query' as never) as z.infer<typeof postListQuerySchema>
            const session = await deps.getSession(c)
            const isAdmin = session?.user.role === 'admin'
            if (query.keyword && !isAdmin && deps.searchCheckLimit) {
                await enforceRateLimit(c, deps.searchCheckLimit, getClientIp(c), BLOG_SEARCH_RATE_LIMIT_PATH)
            }
            const result = await deps.postService.list(query, { publicOnly: !isAdmin })
            return c.json(
                paginatedResponse(result.data, {
                    page: result.page,
                    limit: result.limit,
                    total: result.total,
                }),
            )
        }),
    )

    route.get(
        '/feed',
        describeRoute({
            tags: ['Blog'],
            summary: '공개 게시글 피드 조회 (사이트맵 · RSS 용)',
            responses: { 200: { description: '공개 게시글 경량 목록' } },
        }),
        validator('query', postFeedQuerySchema),
        withErrorHandling(async (c) => {
            const query = c.req.valid('query' as never) as z.infer<typeof postFeedQuerySchema>
            const posts = await deps.postService.listFeed(query)
            return c.json(successResponse({ posts }))
        }),
    )

    route.get(
        '/:id',
        describeRoute({
            tags: ['Blog'],
            summary: '게시글 상세 조회',
            responses: {
                200: { description: '게시글 상세' },
                ...errorResponses(['BLOG_POST_NOT_FOUND']),
            },
        }),
        withErrorHandling(async (c) => {
            const id = parsePostId(c.req.param('id'))
            const session = await deps.getSession(c)
            const detail = await deps.postService.getById(id, { publicOnly: session?.user.role !== 'admin' })
            if (!detail) throw createAppError('BLOG_POST_NOT_FOUND')

            return c.json(successResponse(detail))
        }),
    )

    route.post(
        '/',
        describeRoute({
            tags: ['Blog'],
            summary: '게시글 생성 (기본 초안, isPublished 면 발행 · 예약)',
            responses: {
                200: { description: '생성 결과 (postId · status · publishedAt · revision)' },
                ...errorResponses(['VALIDATION_ERROR', 'UNAUTHORIZED', 'FORBIDDEN', 'BLOG_CATEGORY_NOT_FOUND']),
            },
        }),
        validator('json', postCreateSchema),
        withErrorHandling(async (c) => {
            await requireAdmin(c)

            const input = c.req.valid('json' as never) as z.infer<typeof postCreateSchema>
            const result = await deps.postService.create(input)
            return c.json(successResponse(result))
        }),
    )

    route.put(
        '/:id',
        describeRoute({
            tags: ['Blog'],
            summary: '게시글 수정 (레거시 경로 · 플래그 변경)',
            responses: {
                200: { description: '수정 결과 (postId · status · publishedAt · revision)' },
                ...errorResponses([
                    'VALIDATION_ERROR',
                    'UNAUTHORIZED',
                    'FORBIDDEN',
                    'BLOG_POST_NOT_FOUND',
                    'BLOG_CATEGORY_NOT_FOUND',
                    'BLOG_POST_CONFLICT',
                ]),
            },
        }),
        validator('json', postUpdateSchema),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const id = parsePostId(c.req.param('id'))

            const input = c.req.valid('json' as never) as z.infer<typeof postUpdateSchema>
            const result = requirePostResult(await deps.postService.update(id, input))
            return c.json(successResponse(result))
        }),
    )

    route.put(
        '/:id/draft',
        describeRoute({
            tags: ['Blog'],
            summary: '임시저장 (초안 · 예약은 본행, 공개본이 있으면 작업본)',
            responses: {
                200: { description: '저장 결과 (postId · target · revision · savedAt)' },
                ...errorResponses([
                    'VALIDATION_ERROR',
                    'UNAUTHORIZED',
                    'FORBIDDEN',
                    'BLOG_POST_NOT_FOUND',
                    'BLOG_CATEGORY_NOT_FOUND',
                    'BLOG_POST_CONFLICT',
                ]),
            },
        }),
        validator('json', postDraftSaveSchema),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const id = parsePostId(c.req.param('id'))

            const input = c.req.valid('json' as never) as z.infer<typeof postDraftSaveSchema>
            const result = requirePostResult(await deps.postService.saveDraft(id, input))
            return c.json(successResponse(result))
        }),
    )

    route.delete(
        '/:id/draft',
        describeRoute({
            tags: ['Blog'],
            summary: '작업본 버리기 (멱등)',
            responses: {
                200: { description: '버리기 결과 (postId · discarded · revision)' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN', 'BLOG_POST_NOT_FOUND']),
            },
        }),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const id = parsePostId(c.req.param('id'))

            const result = requirePostResult(await deps.postService.discardDraft(id))
            return c.json(successResponse(result))
        }),
    )

    route.post(
        '/:id/publish',
        describeRoute({
            tags: ['Blog'],
            summary: '발행 · 예약 · 예약 변경 · 변경 발행',
            responses: {
                200: { description: '발행 결과 (postId · status · publishedAt · revision)' },
                ...errorResponses([
                    'VALIDATION_ERROR',
                    'UNAUTHORIZED',
                    'FORBIDDEN',
                    'BLOG_POST_NOT_FOUND',
                    'BLOG_CATEGORY_NOT_FOUND',
                    'BLOG_POST_CONFLICT',
                ]),
            },
        }),
        validator('json', postPublishSchema),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const id = parsePostId(c.req.param('id'))

            const input = c.req.valid('json' as never) as z.infer<typeof postPublishSchema>
            const result = requirePostResult(await deps.postService.publish(id, input))
            return c.json(successResponse(result))
        }),
    )

    route.post(
        '/:id/unpublish',
        describeRoute({
            tags: ['Blog'],
            summary: '발행 취소 · 예약 취소 (초안으로)',
            responses: {
                200: { description: '발행 취소 결과 (postId · status · revision)' },
                ...errorResponses([
                    'VALIDATION_ERROR',
                    'UNAUTHORIZED',
                    'FORBIDDEN',
                    'BLOG_POST_NOT_FOUND',
                    'BLOG_CATEGORY_NOT_FOUND',
                    'BLOG_POST_CONFLICT',
                ]),
            },
        }),
        validator('json', postUnpublishSchema),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const id = parsePostId(c.req.param('id'))

            const input = c.req.valid('json' as never) as z.infer<typeof postUnpublishSchema>
            const result = requirePostResult(await deps.postService.unpublish(id, input))
            return c.json(successResponse(result))
        }),
    )

    return route
}
