import type { CommentCreateInput, CommentUpdateInput } from '../../../dto/blog/comment'
import { isPublicPost } from '../../../lib/post-visibility'

type CommentWithUser = {
    commentId: number
    postId: number
    userId: string
    userName: string
    userImage: string | null
    comment: string
    updatedAt: Date
    createdAt: Date
    isHide: boolean
}

type CommentTargetPost = {
    isComment: boolean
    isPublished: boolean
    isHide: boolean
    publishedAt: Date | null
}

type CommentViewer = { userId: string; isAdmin: boolean }

type CommentServiceDb = {
    getCommentTargetPost: (postId: number) => Promise<CommentTargetPost | null>
    getCommentsByPostId: (postId: number) => Promise<CommentWithUser[]>
    getCommentById: (commentId: number) => Promise<CommentWithUser | null>
    insertComment: (data: { postId: number; userId: string; comment: string; isHide: boolean }) => Promise<{ commentId: number }>
    updateComment: (commentId: number, data: { comment?: string; isHide?: boolean }) => Promise<void>
    deleteComment: (commentId: number) => Promise<void>
}

type CommentServiceDeps = {
    db: CommentServiceDb
    now: () => Date
}

const HIDDEN_COMMENT_TEXT = ''

const canReadHiddenComment = (comment: CommentWithUser, viewer: CommentViewer | null) =>
    viewer !== null && (viewer.isAdmin || viewer.userId === comment.userId)

const toVisibleComment = (comment: CommentWithUser, viewer: CommentViewer | null) =>
    comment.isHide && !canReadHiddenComment(comment, viewer) ? { ...comment, comment: HIDDEN_COMMENT_TEXT } : comment

export const createCommentService = (deps: CommentServiceDeps) => {
    const isPostOpenTo = (post: CommentTargetPost | null, viewer: CommentViewer | null): post is CommentTargetPost =>
        post !== null && (viewer?.isAdmin === true || isPublicPost(post, deps.now()))

    const findOwnComment = async (commentId: number, viewer: CommentViewer) => {
        const existing = await deps.db.getCommentById(commentId)
        if (!existing) return { success: false as const, reason: 'not_found' as const }
        if (existing.userId !== viewer.userId) return { success: false as const, reason: 'not_owner' as const }
        if (!viewer.isAdmin && !isPostOpenTo(await deps.db.getCommentTargetPost(existing.postId), viewer)) {
            return { success: false as const, reason: 'post_not_found' as const }
        }
        return { success: true as const, comment: existing }
    }

    return {
        listByPostId: async (postId: number, viewer: CommentViewer | null) => {
            const isListable = viewer?.isAdmin || isPostOpenTo(await deps.db.getCommentTargetPost(postId), viewer)
            if (!isListable) return null

            const comments = await deps.db.getCommentsByPostId(postId)
            return comments.map((comment) => toVisibleComment(comment, viewer))
        },

        create: async (viewer: CommentViewer, input: CommentCreateInput) => {
            const post = await deps.db.getCommentTargetPost(input.postId)
            if (!isPostOpenTo(post, viewer)) return { success: false as const, reason: 'post_not_found' as const }
            if (!post.isComment) return { success: false as const, reason: 'comment_disabled' as const }

            const created = await deps.db.insertComment({
                postId: input.postId,
                userId: viewer.userId,
                comment: input.comment,
                isHide: input.isHide,
            })
            return { success: true as const, commentId: created.commentId }
        },

        update: async (commentId: number, viewer: CommentViewer, input: CommentUpdateInput) => {
            const found = await findOwnComment(commentId, viewer)
            if (!found.success) return found
            await deps.db.updateComment(commentId, input)
            return { success: true as const, postId: found.comment.postId }
        },

        delete: async (commentId: number, viewer: CommentViewer) => {
            const found = await findOwnComment(commentId, viewer)
            if (!found.success) return found
            await deps.db.deleteComment(commentId)
            return { success: true as const, postId: found.comment.postId }
        },

        adminDelete: async (commentId: number) => {
            const existing = await deps.db.getCommentById(commentId)
            if (!existing) return null
            await deps.db.deleteComment(commentId)
            return { commentId, postId: existing.postId }
        },

        adminUpdateHide: async (commentId: number, isHide: boolean) => {
            const existing = await deps.db.getCommentById(commentId)
            if (!existing) return null
            await deps.db.updateComment(commentId, { isHide })
            return { commentId, isHide, postId: existing.postId }
        },
    }
}

export type CommentService = ReturnType<typeof createCommentService>
