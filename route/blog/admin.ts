import { Hono } from 'hono'
import { describeRoute, validator } from 'hono-openapi'
import { z } from 'zod'
import { withErrorHandling } from '../../lib/with-error-handling'
import { createAppError } from '../../lib/error'
import { successResponse } from '../../lib/api-response'
import { errorResponses } from '../../dto/error-response'
import type { PostService } from '../../service/domain/blog/post'
import type { CommentService } from '../../service/domain/blog/comment'
import type { SiteLinkService } from '../../service/domain/blog/site-link'
import type { SiteSettingsService } from '../../service/domain/blog/site-settings'
import { siteLinkReplaceSchema, type SiteLinkReplaceInput } from '../../dto/blog/site-link'
import { siteSettingsReplaceSchema, type SiteSettingsReplaceInput } from '../../dto/blog/site-settings'
import type { PostStatus } from '../../lib/post-visibility'
import type { Post } from '../../db/schema'

type AdminUser = {
    id: string
    name: string | null
    email: string
    image: string | null
    role: string | null
    createdAt: Date
    postsCount: number
    commentsCount: number
}

type PostWithCategory = Pick<Post, 'postId' | 'categoryId' | 'title' | 'isPublished' | 'isHide' | 'createdAt' | 'publishedAt'> & {
    categoryName: string | null
    hasDraft: boolean
    status: PostStatus
}

type CommentWithPost = {
    commentId: number
    postId: number
    postTitle: string
    userId: string
    userName: string
    comment: string
    isHide: boolean
    createdAt: Date
}

type AdminRouteDeps = {
    postService: PostService
    commentService: CommentService
    siteLinkService: SiteLinkService
    siteSettingsService: SiteSettingsService
    getSession: (c: { req: { raw: { headers: Headers } } }) => Promise<{ user: { id: string; role: string | null } } | null>
    db: {
        getAllUsers: () => Promise<AdminUser[]>
        getAllPosts: () => Promise<PostWithCategory[]>
        getAllComments: () => Promise<CommentWithPost[]>
        deleteUser: (userId: string) => Promise<{ id: string }>
    }
}

const hideSchema = z.object({
    isHide: z.boolean(),
})

export const createAdminRoute = (deps: AdminRouteDeps) => {
    const route = new Hono()

    const requireAdmin = async (c: { req: { raw: { headers: Headers } } }) => {
        const session = await deps.getSession(c)
        if (!session) throw createAppError('UNAUTHORIZED')
        if (session.user.role !== 'admin') throw createAppError('FORBIDDEN')
        return session
    }

    route.get(
        '/users',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '전체 사용자 조회',
            responses: {
                200: { description: '사용자 목록' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN']),
            },
        }),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const users = await deps.db.getAllUsers()
            return c.json(successResponse({ users }))
        }),
    )

    route.delete(
        '/users/:id',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '사용자 삭제',
            responses: {
                200: { description: '삭제 결과' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN']),
            },
        }),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const userId = c.req.param('id')!
            const result = await deps.db.deleteUser(userId)
            return c.json(successResponse(result))
        }),
    )

    route.get(
        '/posts',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '전체 게시글 조회 (관리자)',
            responses: {
                200: { description: '게시글 목록' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN']),
            },
        }),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const posts = await deps.db.getAllPosts()
            return c.json(successResponse({ posts }))
        }),
    )

    route.get(
        '/posts/counts',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '상태별 게시글 수 (관리자)',
            responses: {
                200: { description: '공개 · 예약 · 초안 · 숨김 · 작업본 개수' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN']),
            },
        }),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const counts = await deps.postService.countByStatus()
            return c.json(successResponse(counts))
        }),
    )

    route.get(
        '/posts/:id',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '편집용 게시글 조회 (관리자)',
            responses: {
                200: { description: '게시글 · 작업본 · revision' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN', 'BLOG_POST_NOT_FOUND']),
            },
        }),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const id = Number(c.req.param('id'))
            if (isNaN(id)) throw createAppError('BLOG_POST_NOT_FOUND')

            const editorState = await deps.postService.getEditorState(id)
            if (!editorState) throw createAppError('BLOG_POST_NOT_FOUND')

            return c.json(successResponse(editorState))
        }),
    )

    route.delete(
        '/posts/:id',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '게시글 삭제 (관리자)',
            responses: {
                200: { description: '삭제 결과' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN', 'BLOG_POST_NOT_FOUND']),
            },
        }),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const id = Number(c.req.param('id'))
            if (isNaN(id)) throw createAppError('BLOG_POST_NOT_FOUND')

            const result = await deps.postService.delete(id)
            if (!result) throw createAppError('BLOG_POST_NOT_FOUND')

            return c.json(successResponse(result))
        }),
    )

    route.patch(
        '/posts/:id',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '게시글 숨김 토글 (관리자)',
            responses: {
                200: { description: '수정 결과' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN', 'BLOG_POST_NOT_FOUND']),
            },
        }),
        validator('json', hideSchema),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const id = Number(c.req.param('id'))
            if (isNaN(id)) throw createAppError('BLOG_POST_NOT_FOUND')

            const input = c.req.valid('json' as never) as z.infer<typeof hideSchema>
            const result = await deps.postService.update(id, {
                isHide: input.isHide,
            })
            if (!result) throw createAppError('BLOG_POST_NOT_FOUND')

            return c.json(successResponse(result))
        }),
    )

    route.get(
        '/comments',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '전체 댓글 조회 (관리자)',
            responses: {
                200: { description: '댓글 목록' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN']),
            },
        }),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const comments = await deps.db.getAllComments()
            return c.json(successResponse({ comments }))
        }),
    )

    route.delete(
        '/comments/:id',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '댓글 삭제 (관리자)',
            responses: {
                200: { description: '삭제 결과' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN', 'BLOG_COMMENT_NOT_FOUND']),
            },
        }),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const id = Number(c.req.param('id'))
            if (isNaN(id)) throw createAppError('BLOG_COMMENT_NOT_FOUND')

            const result = await deps.commentService.adminDelete(id)
            if (!result) throw createAppError('BLOG_COMMENT_NOT_FOUND')

            return c.json(successResponse(result))
        }),
    )

    route.patch(
        '/comments/:id',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '댓글 숨김 토글 (관리자)',
            responses: {
                200: { description: '수정 결과' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN', 'BLOG_COMMENT_NOT_FOUND']),
            },
        }),
        validator('json', hideSchema),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const id = Number(c.req.param('id'))
            if (isNaN(id)) throw createAppError('BLOG_COMMENT_NOT_FOUND')

            const input = c.req.valid('json' as never) as z.infer<typeof hideSchema>
            const result = await deps.commentService.adminUpdateHide(id, input.isHide)
            if (!result) throw createAppError('BLOG_COMMENT_NOT_FOUND')

            return c.json(successResponse(result))
        }),
    )

    route.get(
        '/site-links',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '사이트 링크 편집용 조회 (관리자)',
            responses: {
                200: { description: '소개 · TOOLS 전체(숨김 포함)와 version' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN']),
            },
        }),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const siteLinks = await deps.siteLinkService.getAdmin()
            return c.json(successResponse(siteLinks))
        }),
    )

    route.put(
        '/site-links',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '사이트 링크 전체 저장 (관리자)',
            responses: {
                200: { description: '저장 뒤 소개 · TOOLS 전체와 새 version' },
                ...errorResponses(['VALIDATION_ERROR', 'UNAUTHORIZED', 'FORBIDDEN', 'BLOG_SITE_LINK_CONFLICT']),
            },
        }),
        validator('json', siteLinkReplaceSchema),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const input = c.req.valid('json' as never) as SiteLinkReplaceInput
            const siteLinks = await deps.siteLinkService.replaceAll(input)
            return c.json(successResponse(siteLinks))
        }),
    )

    route.get(
        '/site-settings',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '사이트 설정 편집용 조회 (관리자)',
            responses: {
                200: { description: 'version · 프로필(없으면 null) · 소개 · TOOLS 전체(숨김 포함)' },
                ...errorResponses(['UNAUTHORIZED', 'FORBIDDEN']),
            },
        }),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const siteSettings = await deps.siteSettingsService.getAdmin()
            return c.json(successResponse(siteSettings))
        }),
    )

    route.put(
        '/site-settings',
        describeRoute({
            tags: ['Blog Admin'],
            summary: '사이트 설정 전체 저장 (관리자)',
            responses: {
                200: { description: '저장 뒤 새 version · 프로필 · 소개 · TOOLS 전체' },
                ...errorResponses(['VALIDATION_ERROR', 'UNAUTHORIZED', 'FORBIDDEN', 'BLOG_SITE_LINK_CONFLICT']),
            },
        }),
        validator('json', siteSettingsReplaceSchema),
        withErrorHandling(async (c) => {
            await requireAdmin(c)
            const input = c.req.valid('json' as never) as SiteSettingsReplaceInput
            const siteSettings = await deps.siteSettingsService.replaceAll(input)
            return c.json(successResponse(siteSettings))
        }),
    )

    return route
}
