import type { Scenario } from './types'

const CONTENT = {
    title: '연동 글',
    description: '# 제목\n\n본문 ![그림](https://blogimg.gumyo.net/11111111-1111-4111-8111-111111111111.webp)',
    categoryId: 1,
    tagIds: [1, 2],
    isNotice: false,
    isHide: false,
    isComment: true,
}
const DAY_MS = 24 * 60 * 60 * 1000
const createFutureDay = () => new Date((Math.floor(Date.now() / DAY_MS) + 3) * DAY_MS).toISOString()
const PROFILE = { name: '이름', handle: 'handle', roleLabel: '개발자', tagline: '소개', logBio: '', startedOn: '2020-01-01', location: '서울' }

export const bblogScenario: Scenario = {
    directory: 'gumyo.net/apps/blog',
    origin: 'https://blog.gumyo.net',
    run: async ({ signIn, load, step }) => {
        const [post, postAdmin, postClient, postAction] = await Promise.all([
            load('entities/post.ts', 'getPostList', 'getPostDetail', 'getPostFeed'),
            load('entities/post-admin.ts', 'getAdminPostCounts', 'getAdminPostList', 'getPostEditorState'),
            load('entities/post.client.ts', 'adminPostCountsQueryOptions', 'fetchPostEditorState'),
            load(
                'entities/post.action.ts',
                'createPostAction',
                'savePostDraftAction',
                'publishPostAction',
                'discardPostDraftAction',
                'updatePostFlagsAction',
                'unpublishPostAction',
                'deletePostAction',
            ),
        ])
        const [tag, tagAction, category, categoryAction] = await Promise.all([
            load('entities/tag.ts', 'getTagList', 'getAdminTagList'),
            load('entities/tag.action.ts', 'createTagAction'),
            load('entities/category.ts', 'getCategoryList'),
            load('entities/category.action.ts', 'createCategoryAction'),
        ])
        const [comment, commentClient, commentAction, message, messageClient, messageAction] = await Promise.all([
            load('entities/comment.ts', 'getCommentList'),
            load('entities/comment.client.ts', 'viewerCommentsQueryOptions'),
            load(
                'entities/comment.action.ts',
                'createCommentAction',
                'updateCommentAction',
                'deleteCommentAction',
                'adminHideCommentAction',
                'adminDeleteCommentAction',
            ),
            load('entities/message.ts', 'getMessagePage'),
            load('entities/message.client.ts', 'messagePageQueryOptions'),
            load('entities/message.action.ts', 'createMessageAction', 'deleteMessageAction'),
        ])
        const [image, site, siteClient, siteAction, session, serverSession] = await Promise.all([
            load('entities/image.client.ts', 'imageListQueryOptions', 'uploadBlogImage', 'deleteBlogImage'),
            load('entities/site-settings.ts', 'getSiteSettings', 'getAdminSiteSettings'),
            load('entities/site-settings.client.ts', 'fetchAdminSiteSettings'),
            load('entities/site-settings.action.ts', 'saveSiteSettingsAction'),
            load('entities/session.client.ts', 'sessionQueryOptions', 'signInWithGithub', 'signOutAndRefresh'),
            load('lib/auth/session.ts', 'getServerSession'),
        ])

        await step('방문자 글 목록', () => post.getPostList())
        await step('방문자 글 검색', () => post.getPostList({ keyword: ' 글 ', page: 1, limit: 2, categoryId: 1, tagIds: [1, 2], tagMatch: 'any' }))
        await step('방문자 공지', () => post.getPostList({ isNotice: true, tagId: 2 }))
        await step('방문자 글', () => post.getPostDetail(1))
        await step('방문자 그림 있는 글', () => post.getPostDetail(6))
        await step('방문자 숨긴 글', () => post.getPostDetail(3))
        await step('방문자 없는 글', () => post.getPostDetail(999))
        await step('방문자 피드', () => post.getPostFeed(10))
        await step('방문자 태그', () => tag.getTagList())
        await step('방문자 카테고리', () => category.getCategoryList())
        await step('방문자 댓글', () => comment.getCommentList(1))
        await step('방문자 숨긴 글 댓글', () => comment.getCommentList(3))
        await step('방문자 메시지', () => message.getMessagePage(1))
        await step('방문자 메시지 브라우저', () => messageClient.messagePageQueryOptions(1).queryFn())
        await step('방문자 사이트 설정', () => site.getSiteSettings())
        await step('방문자 세션', () => session.sessionQueryOptions().queryFn())
        await step('방문자 서버 세션', () => serverSession.getServerSession())
        await step('방문자 댓글 쓰기', () => commentAction.createCommentAction({ postId: 1, comment: '댓글', isHide: false }))
        await step('방문자 글 쓰기', () => postAction.createPostAction({ ...CONTENT, isPublished: true }))
        await step('방문자 관리 화면', () => postAdmin.getAdminPostCounts())
        await step('로그인 시작', () => session.signInWithGithub('/article/1'))

        signIn('user')
        await step('사용자 세션', () => session.sessionQueryOptions().queryFn())
        await step('사용자 서버 세션', () => serverSession.getServerSession())
        const written = await step('사용자 댓글 쓰기', () => commentAction.createCommentAction({ postId: 1, comment: '연동 댓글', isHide: true }))
        const commentId = written?.data?.commentId
        await step('사용자 댓글 고치기', () => commentAction.updateCommentAction(commentId, 1, { comment: '고친 댓글', isHide: false }))
        await step('사용자 댓글 목록', () => commentClient.viewerCommentsQueryOptions(1).queryFn())
        await step('사용자 남의 댓글 지우기', () => commentAction.deleteCommentAction(2, 1))
        await step('사용자 댓글 지우기', () => commentAction.deleteCommentAction(commentId, 1))
        await step('사용자 댓글 끈 글', () => commentAction.createCommentAction({ postId: 2, comment: '댓글', isHide: false }))
        await step('사용자 글 쓰기', () => postAction.createPostAction({ ...CONTENT, isPublished: true }))
        await step('사용자 그림 목록', () => image.imageListQueryOptions().queryFn())
        await step('사용자 설정', () => siteClient.fetchAdminSiteSettings())

        signIn('admin')
        for (const status of ['all', 'published', 'scheduled', 'draft', 'hidden', 'revising']) {
            await step(`관리자 글 목록 ${status}`, () => postAdmin.getAdminPostList({ status, page: 1, limit: 5 }))
        }
        await step('관리자 글 검색', () => postAdmin.getAdminPostList({ status: 'all', keyword: '초안', isPublished: false, isHide: false }))
        await step('관리자 글 개수', () => postAdmin.getAdminPostCounts())
        await step('관리자 글 개수 브라우저', () => postClient.adminPostCountsQueryOptions().queryFn())
        await step('관리자 작업본', () => postAdmin.getPostEditorState(2))
        await step('관리자 없는 글', () => postAdmin.getPostEditorState(999))
        const created = await step('글 만들기', () => postAction.createPostAction({ ...CONTENT, isPublished: false }))
        const postId = created?.data?.postId
        const draft = await step('초안 저장', () =>
            postAction.savePostDraftAction(postId, { ...CONTENT, title: '고친 초안', revision: created?.data?.revision }),
        )
        await step('낡은 초안 저장', () => postAction.savePostDraftAction(postId, { ...CONTENT, revision: created?.data?.revision }))
        await step('예약', () =>
            postAction.publishPostAction(postId, { content: CONTENT, publishedAt: createFutureDay(), revision: draft?.data?.revision }),
        )
        const editor = await step('작업본 다시 읽기', () => postClient.fetchPostEditorState(postId))
        const published = await step('발행', () =>
            postAction.publishPostAction(postId, { content: CONTENT, publishedAt: null, revision: editor?.revision }),
        )
        const revised = await step('발행한 글 작업본', () =>
            postAction.savePostDraftAction(postId, { ...CONTENT, title: '작업본', revision: published?.data?.revision }),
        )
        await step('작업본 버리기', () => postAction.discardPostDraftAction(postId))
        await step('글 숨기기', () => postAction.updatePostFlagsAction(postId, { isHide: true, isNotice: true }))
        await step('낡은 판으로 고치기', () => postAction.updatePostFlagsAction(postId, { isHide: false, revision: revised?.data?.revision }))
        const current = await step('내리기 전', () => postClient.fetchPostEditorState(postId))
        await step('발행 내리기', () => postAction.unpublishPostAction(postId, { content: CONTENT, revision: current?.revision }))
        await step('글 지우기', () => postAction.deletePostAction(postId))
        await step('없는 글 지우기', () => postAction.deletePostAction(postId))
        await step('태그 만들기', () => tagAction.createTagAction('연동'))
        await step('관리자 태그', () => tag.getAdminTagList())
        await step('카테고리 만들기', () => categoryAction.createCategoryAction('연동'))
        await step('댓글 숨기기', () => commentAction.adminHideCommentAction(1, 1, true))
        await step('댓글 지우기', () => commentAction.adminDeleteCommentAction(1, 1))
        await step('없는 댓글 지우기', () => commentAction.adminDeleteCommentAction(1, 1))
        const log = await step('메시지 쓰기', () =>
            messageAction.createMessageAction({ body: '연동 메시지', imageIds: ['33333333-3333-4333-8333-333333333333'] }),
        )
        await step('메시지 다시 읽기', () => message.getMessagePage(1))
        await step('메시지 지우기', () => messageAction.deleteMessageAction(log?.data?.id))
        await step('그림 목록', () => image.imageListQueryOptions().queryFn())
        await step('그림 올리기', () => image.uploadBlogImage(new File(['그림'], 'a.png', { type: 'image/png' })))
        await step('그림 지우기', () => image.deleteBlogImage('11111111-1111-4111-8111-111111111111'))
        await step('남의 그림 지우기', () => image.deleteBlogImage('44444444-4444-4444-8444-444444444444'))
        const settings = await step('설정 읽기', () => site.getAdminSiteSettings())
        await step('설정 저장', () =>
            siteAction.saveSiteSettingsAction({
                version: settings?.version,
                profile: PROFILE,
                about: [{ id: null, label: '메일', href: 'mailto:me@example.test', icon: 'mail', isHide: false }],
                tools: [{ id: 1, label: '박스', href: 'https://box.gumyo.net', icon: 'box', isHide: true }],
            }),
        )
        await step('낡은 설정 저장', () => siteAction.saveSiteSettingsAction({ version: settings?.version, profile: PROFILE, about: [], tools: [] }))
        await step('저장한 설정', () => site.getSiteSettings())
        await step('로그아웃', () =>
            session.signOutAndRefresh({ removeQueries: () => undefined, invalidateQueries: async () => undefined }, { refresh: () => undefined }),
        )
        await step('로그아웃 뒤 세션', () => session.sessionQueryOptions().queryFn())
    },
}
