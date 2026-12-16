import { Hono } from 'hono'
import { describeRoute, validator } from 'hono-openapi'
import { z } from 'zod'
import { withErrorHandling } from '../../lib/with-error-handling'
import { createAppError } from '../../lib/error'
import { successResponse, paginatedResponse } from '../../lib/api-response'
import { errorResponses } from '../../dto/error-response'
import { postListQuerySchema, postFeedQuerySchema, postCreateSchema, postUpdateSchema } from '../../dto/blog/post'
import type { PostService } from '../../service/domain/blog/post'

type PostRouteDeps = {
    postService: PostService
    getSession: (c: { req: { raw: { headers: Headers } } }) => Promise<{ user: { id: string; role: string | null } } | null>
}

export const createPostRoute = (deps: PostRouteDeps) => {
    const route = new Hono()

    route.get(
        '/',
        describeRoute({
            tags: ['Blog'],
            summary: '게시글 목록 조회',
            responses: { 200: { description: '게시글 목록' } },
        }),
        validator('query', postListQuerySchema),
        withErrorHandling(async (c) => {
            const query = c.req.valid('query' as never) as z.infer<typeof postListQuerySchema>
            const session = await deps.getSession(c)
            const isAdmin = session?.user.role === 'admin'
            const result = await deps.postService.list(isAdmin ? query : { ...query, isPublished: undefined, isHide: undefined, status: undefined }, {
                publicOnly: !isAdmin,
            })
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
            const id = Number(c.req.param('id'))
            if (isNaN(id)) throw createAppError('BLOG_POST_NOT_FOUND')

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
            summary: '게시글 생성',
            responses: {
                200: { description: '생성된 게시글' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN']),
            },
        }),
        validator('json', postCreateSchema),
        withErrorHandling(async (c) => {
            const session = await deps.getSession(c)
            if (!session) throw createAppError('UNAUTHORIZED')
            if (session.user.role !== 'admin') throw createAppError('FORBIDDEN')

            const input = c.req.valid('json' as never) as z.infer<typeof postCreateSchema>
            const result = await deps.postService.create(input)
            return c.json(successResponse(result))
        }),
    )

    route.put(
        '/:id',
        describeRoute({
            tags: ['Blog'],
            summary: '게시글 수정',
            responses: {
                200: { description: '수정된 게시글' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN', 'BLOG_POST_NOT_FOUND']),
            },
        }),
        validator('json', postUpdateSchema),
        withErrorHandling(async (c) => {
            const session = await deps.getSession(c)
            if (!session) throw createAppError('UNAUTHORIZED')
            if (session.user.role !== 'admin') throw createAppError('FORBIDDEN')

            const id = Number(c.req.param('id'))
            if (isNaN(id)) throw createAppError('BLOG_POST_NOT_FOUND')

            const input = c.req.valid('json' as never) as z.infer<typeof postUpdateSchema>
            const result = await deps.postService.update(id, input)
            if (!result) throw createAppError('BLOG_POST_NOT_FOUND')

            return c.json(successResponse(result))
        }),
    )

    return route
}
