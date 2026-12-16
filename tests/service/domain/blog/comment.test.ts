import { describe, expect, test, mock } from 'bun:test'
import { createCommentService } from '../../../../service/domain/blog/comment'

const NOW = new Date('2026-12-16T00:00:00.000Z')
const PAST = new Date('2026-12-01T00:00:00.000Z')
const FUTURE = new Date('2026-12-31T00:00:00.000Z')

const PUBLIC_POST_ID = 1
const SCHEDULED_POST_ID = 2
const DRAFT_POST_ID = 3
const HIDDEN_POST_ID = 4
const CLOSED_POST_ID = 5
const CLOSED_DRAFT_POST_ID = 6

const TARGET_POSTS = new Map([
    [PUBLIC_POST_ID, { isComment: true, isPublished: true, isHide: false, publishedAt: PAST }],
    [SCHEDULED_POST_ID, { isComment: true, isPublished: true, isHide: false, publishedAt: FUTURE }],
    [DRAFT_POST_ID, { isComment: true, isPublished: false, isHide: false, publishedAt: null }],
    [HIDDEN_POST_ID, { isComment: true, isPublished: true, isHide: true, publishedAt: PAST }],
    [CLOSED_POST_ID, { isComment: false, isPublished: true, isHide: false, publishedAt: PAST }],
    [CLOSED_DRAFT_POST_ID, { isComment: false, isPublished: false, isHide: false, publishedAt: null }],
])

const NON_PUBLIC_POST_IDS = [SCHEDULED_POST_ID, DRAFT_POST_ID, HIDDEN_POST_ID]

const mockComment = {
    commentId: 1,
    postId: 1,
    userId: 'user-1',
    userName: 'Test User',
    userImage: null,
    comment: 'Great post!',
    updatedAt: new Date(),
    createdAt: new Date(),
    isHide: false,
}

const secretComment = { ...mockComment, commentId: 2, userId: 'author-1', comment: '비밀 원문', isHide: true }

const GUEST = null
const AUTHOR = { userId: 'author-1', isAdmin: false }
const OTHER_USER = { userId: 'user-9', isAdmin: false }
const ADMIN = { userId: 'admin-1', isAdmin: true }
const COMMENT_OWNER = { userId: 'user-1', isAdmin: false }
const NON_OWNER = { userId: 'other-user', isAdmin: false }

const createMockDb = () => ({
    getCommentTargetPost: mock((postId: number) => Promise.resolve(TARGET_POSTS.get(postId) ?? null)),
    getCommentsByPostId: mock(() => Promise.resolve([mockComment])),
    getCommentById: mock((id: number) => Promise.resolve(id === 1 ? mockComment : null)),
    insertComment: mock(() => Promise.resolve({ commentId: 2 })),
    updateComment: mock(() => Promise.resolve()),
    deleteComment: mock(() => Promise.resolve()),
})

const createService = (db = createMockDb()) => ({ db, service: createCommentService({ db, now: () => NOW }) })

describe('createCommentService', () => {
    test('listByPostId는 댓글 목록을 반환한다', async () => {
        const { db, service } = createService()

        const result = await service.listByPostId(1, GUEST)
        expect(result).toHaveLength(1)
        expect(db.getCommentsByPostId).toHaveBeenCalledWith(1)
    })

    test('create는 댓글을 생성한다', async () => {
        const { db, service } = createService()

        const result = await service.create(
            { userId: 'user-1', isAdmin: false },
            {
                postId: 1,
                comment: 'New comment',
                isHide: false,
            },
        )
        expect(result.success).toBe(true)
        expect(result.success && result.commentId).toBe(2)
        expect(db.insertComment).toHaveBeenCalledWith({
            postId: 1,
            userId: 'user-1',
            comment: 'New comment',
            isHide: false,
        })
    })

    test('create는 게시글이 없으면 post_not_found를 반환한다', async () => {
        const { db, service } = createService()

        const result = await service.create(OTHER_USER, { postId: 999, comment: 'New comment', isHide: false })
        expect(result.success).toBe(false)
        expect(!result.success && result.reason).toBe('post_not_found')
        expect(db.insertComment).not.toHaveBeenCalled()
    })

    test('create는 댓글이 비활성화된 게시글이면 comment_disabled를 반환한다', async () => {
        const { db, service } = createService()

        const result = await service.create(OTHER_USER, { postId: CLOSED_POST_ID, comment: 'New comment', isHide: false })
        expect(result.success).toBe(false)
        expect(!result.success && result.reason).toBe('comment_disabled')
        expect(db.insertComment).not.toHaveBeenCalled()
    })

    test('update는 자신의 댓글을 수정한다', async () => {
        const { db, service } = createService()

        const result = await service.update(1, COMMENT_OWNER, { comment: 'Updated' })
        expect(result.success).toBe(true)
        expect(db.updateComment).toHaveBeenCalledWith(1, { comment: 'Updated' })
    })

    test('update는 존재하지 않는 댓글에 not_found를 반환한다', async () => {
        const { service } = createService()

        const result = await service.update(999, COMMENT_OWNER, { comment: 'Updated' })
        expect(result.success).toBe(false)
        expect(!result.success && result.reason).toBe('not_found')
    })

    test('update는 다른 사용자의 댓글에 not_owner를 반환한다', async () => {
        const { service } = createService()

        const result = await service.update(1, NON_OWNER, { comment: 'Hack' })
        expect(result.success).toBe(false)
        expect(!result.success && result.reason).toBe('not_owner')
    })

    test('delete는 자신의 댓글을 삭제한다', async () => {
        const { db, service } = createService()

        const result = await service.delete(1, COMMENT_OWNER)
        expect(result.success).toBe(true)
        expect(db.deleteComment).toHaveBeenCalledWith(1)
    })

    test('delete는 존재하지 않는 댓글에 not_found를 반환한다', async () => {
        const { service } = createService()

        const result = await service.delete(999, COMMENT_OWNER)
        expect(result.success).toBe(false)
        expect(!result.success && result.reason).toBe('not_found')
    })

    test('delete는 다른 사용자의 댓글에 not_owner를 반환한다', async () => {
        const { service } = createService()

        const result = await service.delete(1, NON_OWNER)
        expect(result.success).toBe(false)
        expect(!result.success && result.reason).toBe('not_owner')
    })

    test('adminDelete는 댓글을 삭제한다', async () => {
        const { service } = createService()

        const result = await service.adminDelete(1)
        expect(result).not.toBeNull()
        expect(result!.commentId).toBe(1)
    })

    test('adminDelete는 존재하지 않는 댓글에 null을 반환한다', async () => {
        const { service } = createService()

        const result = await service.adminDelete(999)
        expect(result).toBeNull()
    })

    test('adminUpdateHide는 댓글 숨김을 토글한다', async () => {
        const { db, service } = createService()

        const result = await service.adminUpdateHide(1, true)
        expect(result).not.toBeNull()
        expect(result!.isHide).toBe(true)
        expect(db.updateComment).toHaveBeenCalledWith(1, { isHide: true })
    })

    test('adminUpdateHide는 존재하지 않는 댓글에 null을 반환한다', async () => {
        const { service } = createService()

        const result = await service.adminUpdateHide(999, true)
        expect(result).toBeNull()
    })

    test('listByPostId가 빈 배열을 반환한다', async () => {
        const db = createMockDb()
        db.getCommentsByPostId = mock(() => Promise.resolve([]))
        const { service } = createService(db)

        const result = await service.listByPostId(PUBLIC_POST_ID, GUEST)
        expect(result).toHaveLength(0)
        expect(db.getCommentsByPostId).toHaveBeenCalledWith(PUBLIC_POST_ID)
    })

    test('adminUpdateHide가 isHide 값을 올바르게 전달한다', async () => {
        const { db, service } = createService()

        await service.adminUpdateHide(1, false)
        expect(db.updateComment).toHaveBeenCalledWith(1, { isHide: false })

        const result = await service.adminUpdateHide(1, false)
        expect(result).not.toBeNull()
        expect(result!.isHide).toBe(false)
    })
})

describe('createCommentService 비밀 댓글 원문 (API-07)', () => {
    const createSecretService = () => {
        const db = createMockDb()
        db.getCommentsByPostId = mock(() => Promise.resolve([secretComment, mockComment]))
        return createService(db).service
    }

    test('작성자 본인은 자신의 비밀 댓글 원문을 받는다', async () => {
        const result = await createSecretService().listByPostId(PUBLIC_POST_ID, AUTHOR)

        expect(result!.map((comment) => comment.comment)).toEqual(['비밀 원문', 'Great post!'])
    })

    test('admin 은 모든 비밀 댓글 원문을 받는다', async () => {
        const result = await createSecretService().listByPostId(PUBLIC_POST_ID, ADMIN)

        expect(result!.map((comment) => comment.comment)).toEqual(['비밀 원문', 'Great post!'])
    })

    test('다른 로그인 사용자와 손님은 비밀 댓글을 빈 문자열로 받는다', async () => {
        const service = createSecretService()

        const asOther = await service.listByPostId(PUBLIC_POST_ID, OTHER_USER)
        const asGuest = await service.listByPostId(PUBLIC_POST_ID, GUEST)

        expect(asOther!.map((comment) => comment.comment)).toEqual(['', 'Great post!'])
        expect(asGuest!.map((comment) => comment.comment)).toEqual(['', 'Great post!'])
    })

    test('가린 댓글도 모양(키 · 순서)과 isHide 는 그대로다', async () => {
        const [masked] = (await createSecretService().listByPostId(PUBLIC_POST_ID, GUEST))!

        expect(Object.keys(masked)).toEqual(Object.keys(secretComment))
        expect(masked).toEqual({ ...secretComment, comment: '' })
    })
})

describe('createCommentService 공개가 아닌 글의 댓글 (누출 방지)', () => {
    test.each(NON_PUBLIC_POST_IDS)(
        '예약 · 초안 · 숨김 글(postId %d)의 목록은 손님 · 일반 사용자에게 null 이고 댓글을 읽지 않는다',
        async (postId) => {
            const { db, service } = createService()

            expect(await service.listByPostId(postId, GUEST)).toBeNull()
            expect(await service.listByPostId(postId, AUTHOR)).toBeNull()
            expect(db.getCommentsByPostId).not.toHaveBeenCalled()
        },
    )

    test.each(NON_PUBLIC_POST_IDS)('예약 · 초안 · 숨김 글(postId %d)에 일반 사용자가 쓰면 post_not_found 이고 저장하지 않는다', async (postId) => {
        const { db, service } = createService()

        const result = await service.create(OTHER_USER, { postId, comment: 'leak', isHide: false })

        expect(result).toEqual({ success: false, reason: 'post_not_found' })
        expect(db.insertComment).not.toHaveBeenCalled()
    })

    test('없는 글의 목록은 일반 사용자에게 null 이다', async () => {
        const { service } = createService()

        expect(await service.listByPostId(999, OTHER_USER)).toBeNull()
    })

    test('발행 시각이 정확히 지금인 글은 공개라 목록 · 작성이 된다', async () => {
        const db = createMockDb()
        db.getCommentTargetPost = mock(() => Promise.resolve({ isComment: true, isPublished: true, isHide: false, publishedAt: NOW }))
        const { service } = createService(db)

        expect(await service.listByPostId(7, GUEST)).toHaveLength(1)
        expect((await service.create(OTHER_USER, { postId: 7, comment: 'hi', isHide: false })).success).toBe(true)
    })

    test('admin 은 공개가 아닌 글의 목록을 글 상태 조회 없이 받는다', async () => {
        const { db, service } = createService()

        const result = await service.listByPostId(SCHEDULED_POST_ID, ADMIN)

        expect(result).toHaveLength(1)
        expect(db.getCommentTargetPost).not.toHaveBeenCalled()
    })

    test('admin 은 공개가 아닌 글에도 댓글을 쓸 수 있다', async () => {
        const { db, service } = createService()

        const result = await service.create(ADMIN, { postId: DRAFT_POST_ID, comment: 'memo', isHide: true })

        expect(result).toEqual({ success: true, commentId: 2 })
        expect(db.insertComment).toHaveBeenCalledWith({ postId: DRAFT_POST_ID, userId: 'admin-1', comment: 'memo', isHide: true })
    })

    test('댓글이 닫힌 초안에 일반 사용자가 쓰면 존재를 알리지 않도록 403 이 아니라 post_not_found 다', async () => {
        const { service } = createService()

        const result = await service.create(OTHER_USER, { postId: CLOSED_DRAFT_POST_ID, comment: 'hi', isHide: false })

        expect(result).toEqual({ success: false, reason: 'post_not_found' })
    })

    test('admin 도 없는 글에는 쓸 수 없다', async () => {
        const { service } = createService()

        const result = await service.create(ADMIN, { postId: 999, comment: 'memo', isHide: false })

        expect(result).toEqual({ success: false, reason: 'post_not_found' })
    })
})

describe('createCommentService 공개가 아닌 글에 달린 자기 댓글의 수정 · 삭제', () => {
    const createServiceWithCommentOn = (postId: number) => {
        const db = createMockDb()
        db.getCommentById = mock((id: number) => Promise.resolve(id === 1 ? { ...mockComment, postId } : null))
        return { db, ...createService(db) }
    }

    test.each(NON_PUBLIC_POST_IDS)('예약 · 초안 · 숨김 글(postId %d)의 자기 댓글은 수정 · 삭제가 post_not_found 이고 쓰지 않는다', async (postId) => {
        const { db, service } = createServiceWithCommentOn(postId)

        expect(await service.update(1, COMMENT_OWNER, { comment: 'edit' })).toEqual({ success: false, reason: 'post_not_found' })
        expect(await service.delete(1, COMMENT_OWNER)).toEqual({ success: false, reason: 'post_not_found' })
        expect(db.updateComment).not.toHaveBeenCalled()
        expect(db.deleteComment).not.toHaveBeenCalled()
    })

    test('admin 은 공개가 아닌 글의 자기 댓글도 글 상태 조회 없이 고치고 지운다', async () => {
        const db = createMockDb()
        db.getCommentById = mock((id: number) => Promise.resolve(id === 1 ? { ...mockComment, userId: 'admin-1', postId: DRAFT_POST_ID } : null))
        const { service } = createService(db)

        expect(await service.update(1, ADMIN, { comment: 'memo' })).toEqual({ success: true, postId: DRAFT_POST_ID })
        expect(await service.delete(1, ADMIN)).toEqual({ success: true, postId: DRAFT_POST_ID })
        expect(db.getCommentTargetPost).not.toHaveBeenCalled()
    })

    test('남의 댓글이면 글 상태를 조회하지 않고 not_owner 다', async () => {
        const { db, service } = createServiceWithCommentOn(DRAFT_POST_ID)

        expect(await service.update(1, NON_OWNER, { comment: 'x' })).toEqual({ success: false, reason: 'not_owner' })
        expect(db.getCommentTargetPost).not.toHaveBeenCalled()
    })
})

describe('createCommentService 쓰기 응답의 postId', () => {
    test('수정 · 삭제 결과에 댓글이 달린 글의 postId 가 붙는다', async () => {
        const { service } = createService()

        expect(await service.update(1, COMMENT_OWNER, { comment: 'Updated' })).toEqual({ success: true, postId: 1 })
        expect(await service.delete(1, COMMENT_OWNER)).toEqual({ success: true, postId: 1 })
    })

    test('admin 삭제 · 숨김 결과는 기존 키 뒤에 postId 가 붙는다', async () => {
        const { service } = createService()

        const deleted = await service.adminDelete(1)
        const hidden = await service.adminUpdateHide(1, true)

        expect(Object.keys(deleted!)).toEqual(['commentId', 'postId'])
        expect(deleted).toEqual({ commentId: 1, postId: 1 })
        expect(Object.keys(hidden!)).toEqual(['commentId', 'isHide', 'postId'])
        expect(hidden).toEqual({ commentId: 1, isHide: true, postId: 1 })
    })
})
