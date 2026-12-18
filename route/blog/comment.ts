import { Hono, type Context } from 'hono'
import { describeRoute, validator } from 'hono-openapi'
import { z } from 'zod'
import { withErrorHandling } from '../../lib/with-error-handling'
import { createAppError } from '../../lib/error'
import { successResponse } from '../../lib/api-response'
import { errorResponses } from '../../dto/error-response'
import { enforceRateLimit, type CheckLimitFn } from '../../lib/with-rate-limit'
import { commentListQuerySchema, commentCreateSchema, commentUpdateSchema } from '../../dto/blog/comment'
import type { CommentService } from '../../service/domain/blog/comment'

type SessionUser = { id: string; role: string | null }

type CommentRouteDeps = {
    commentService: CommentService
    getSession: (c: { req: { raw: { headers: Headers } } }) => Promise<{ user: SessionUser } | null>
    writeCheckLimit?: CheckLimitFn
}

const BLOG_COMMENT_RATE_LIMIT_PATH = 'blog:comment'

const toCommentViewer = (user: SessionUser) => ({ userId: user.id, isAdmin: user.role === 'admin' })

export const createCommentRoute = (deps: CommentRouteDeps) => {
    const route = new Hono()

    const enforceWriteLimit = async (c: Context, user: SessionUser) => {
        if (user.role === 'admin' || !deps.writeCheckLimit) return
        await enforceRateLimit(c, deps.writeCheckLimit, user.id, BLOG_COMMENT_RATE_LIMIT_PATH)
    }

    route.get(
        '/',
        describeRoute({
            tags: ['Blog'],
            summary: '댓글 목록 조회',
            responses: {
                200: { description: '댓글 목록' },
                ...errorResponses(['BLOG_POST_NOT_FOUND']),
            },
        }),
        validator('query', commentListQuerySchema),
        withErrorHandling(async (c) => {
            const query = c.req.valid('query' as never) as z.infer<typeof commentListQuerySchema>
            const session = await deps.getSession(c)
            const comments = await deps.commentService.listByPostId(query.postId, session ? toCommentViewer(session.user) : null)
            if (!comments) throw createAppError('BLOG_POST_NOT_FOUND')

            return c.json(successResponse({ comments }))
        }),
    )

    route.post(
        '/',
        describeRoute({
            tags: ['Blog'],
            summary: '댓글 작성',
            responses: {
                200: { description: '생성된 댓글' },
                ...errorResponses(['UNAUTHORIZED', 'BLOG_POST_NOT_FOUND', 'FORBIDDEN', 'RATE_LIMIT_EXCEEDED']),
            },
        }),
        validator('json', commentCreateSchema),
        withErrorHandling(async (c) => {
            const session = await deps.getSession(c)
            if (!session) throw createAppError('UNAUTHORIZED')
            await enforceWriteLimit(c, session.user)

            const input = c.req.valid('json' as never) as z.infer<typeof commentCreateSchema>
            const result = await deps.commentService.create(toCommentViewer(session.user), input)
            if (!result.success) throw createAppError(result.reason === 'post_not_found' ? 'BLOG_POST_NOT_FOUND' : 'FORBIDDEN')

            return c.json(successResponse({ commentId: result.commentId }))
        }),
    )

    route.patch(
        '/:id',
        describeRoute({
            tags: ['Blog'],
            summary: '댓글 수정',
            responses: {
                200: { description: '수정 결과' },
                ...errorResponses(['UNAUTHORIZED', 'BLOG_COMMENT_NOT_FOUND', 'RATE_LIMIT_EXCEEDED']),
            },
        }),
        validator('json', commentUpdateSchema),
        withErrorHandling(async (c) => {
            const session = await deps.getSession(c)
            if (!session) throw createAppError('UNAUTHORIZED')
            await enforceWriteLimit(c, session.user)

            const id = Number(c.req.param('id'))
            if (isNaN(id)) throw createAppError('BLOG_COMMENT_NOT_FOUND')

            const input = c.req.valid('json' as never) as z.infer<typeof commentUpdateSchema>
            const result = await deps.commentService.update(id, toCommentViewer(session.user), input)
            if (!result.success) throw createAppError('BLOG_COMMENT_NOT_FOUND')

            return c.json(successResponse({ success: true, postId: result.postId }))
        }),
    )

    route.delete(
        '/:id',
        describeRoute({
            tags: ['Blog'],
            summary: '댓글 삭제',
            responses: {
                200: { description: '삭제 결과' },
                ...errorResponses(['UNAUTHORIZED', 'BLOG_COMMENT_NOT_FOUND']),
            },
        }),
        withErrorHandling(async (c) => {
            const session = await deps.getSession(c)
            if (!session) throw createAppError('UNAUTHORIZED')

            const id = Number(c.req.param('id'))
            if (isNaN(id)) throw createAppError('BLOG_COMMENT_NOT_FOUND')

            const result = await deps.commentService.delete(id, toCommentViewer(session.user))
            if (!result.success) throw createAppError('BLOG_COMMENT_NOT_FOUND')

            return c.json(successResponse({ success: true, postId: result.postId }))
        }),
    )

    return route
}
