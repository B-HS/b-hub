import { resolve } from 'node:path'
import type { CapturedResponse, CompareCase, CompareSuite, Saved } from '../../../types'

const FILES = {
    community: 'src/entities/trip/community/community.action.ts',
    profile: 'src/entities/trip/profile/profile.action.ts',
    report: 'src/entities/trip/report/report.action.ts',
    reads: resolve(import.meta.dir, '../origin-reads.ts'),
}
const UNKNOWN_ID = '3f1a2b6c-4d5e-4f70-8a9b-0c1d2e3f4a5b'
const user = (number: number) => `0a000000-0000-4000-8000-00000000000${number}`
const post = (number: number) => `0e000000-0000-4000-8000-00000000000${number}`
const comment = (number: number) => `0f000000-0000-4000-8000-00000000000${number}`
const trip = (number: number) => `0c000000-0000-4000-8000-00000000000${number}`
const USER = { owner: user(1), other: user(2), admin: user(4), target: user(5) }
const [FREE_POST, QUESTION, REVIEW, DELETED_POST] = [post(1), post(2), post(3), post(4)]
const [FIRST_ANSWER, SECOND_ANSWER, REPLY, ON_REVIEW] = [comment(1), comment(2), comment(3), comment(4)]
const [PRIVATE_TRIP, PUBLIC_TRIP] = [trip(1), trip(3)]

/** A function names only the code. The new hub always adds the key of the sentence. */
const FORBIDDEN = { status: 403, reason: '함수의 실패에는 문구의 키가 없다' }

type Case = CompareCase<string>
type Actor = keyof typeof USER | ''
type Call = { file?: keyof typeof FILES; action: string; args?: unknown[]; method?: string; path: string; json?: unknown }

const call = (name: string, actor: Actor, toCall: Call | ((saved: Saved) => Call), more: Partial<Case> = {}): Case => ({
    name,
    request: (saved) => {
        const { file = 'community', action, args = [], method = 'POST', path, json } = typeof toCall === 'function' ? toCall(saved) : toCall
        return { action: { file: FILES[file], name: action, args }, path: `/api${path}`, actor: actor || undefined, rust: { method, json } }
    },
    ...more,
})
const refused = (name: string, actor: Actor, toCall: Call) => call(name, actor, toCall, { intended: FORBIDDEN })
const read = (name: string, actor: Actor, action: string, path: string, args: unknown[]) =>
    call(name, actor, { file: 'reads', action, path, args, method: 'GET' })
const get = (name: string, path: string, actor: Actor = ''): Case => ({ name, request: { path: `/api${path}`, actor: actor || undefined } })
const viewer = (actor: Actor) => (actor === '' ? null : USER[actor])

const readData = ({ body }: CapturedResponse) => JSON.parse(body).data ?? {}
const saveId = (name: string) => (response: CapturedResponse) => ({ [name]: readData(response).id ?? '' })

const documentOf = (...content: unknown[]) => ({ type: 'doc', content })
const paragraph = (text: string) => ({ type: 'paragraph', content: [{ type: 'text', text }] })
const NEW_POST = { title: ' 새 글 ', body: documentOf(paragraph('첫  줄'), paragraph('가'.repeat(400))) }

const readPost = (name: string, id: string, actor: Actor = '') => read(`${name}: 상세`, actor, 'readPost', `/posts/${id}`, [id, viewer(actor)])
const readPoints = (name: string) =>
    (['other', 'target'] as const).map((username) =>
        read(`${name}: ${username} 의 포인트`, '', 'readProfile', `/profiles/${username}`, [username, null]),
    )
const readQuestion = (name: string) => [readPost(name, QUESTION), get(`${name}: 댓글`, `/posts/${QUESTION}/comments`), ...readPoints(name)]
const lists = (name: string, actor: Actor): Case[] => [
    read(`${name}: 첫 화면`, actor, 'readHome', '/home', [viewer(actor)]),
    read(`${name}: 게시판`, actor, 'readBoards', '/boards?preview=5', [5, viewer(actor)]),
    read(`${name}: 자유 글`, actor, 'readPosts', '/posts?board=free', ['free', {}, viewer(actor)]),
    read(`${name}: 후기`, actor, 'readPosts', '/posts?board=review', ['review', {}, viewer(actor)]),
]

const createPost = (input: object): Call => ({ action: 'createPostAction', path: '/posts', args: [input], json: input })
const updatePost = (id: string, input: object): Call => ({
    action: 'updatePostAction',
    method: 'PATCH',
    path: `/posts/${id}`,
    args: [id, input],
    json: input,
})
const deletePost = (id: string): Call => ({ action: 'deletePostAction', method: 'DELETE', path: `/posts/${id}`, args: [id] })
const likePost = (id: string, liked: unknown): Call => ({
    action: 'togglePostLikeAction',
    method: 'PUT',
    path: `/posts/${id}/like`,
    args: [id, liked],
    json: { liked },
})
const write = (id: string, input: object): Call => ({ action: 'createCommentAction', path: `/posts/${id}/comments`, args: [id, input], json: input })
const remove = (id: string): Call => ({ action: 'deleteCommentAction', method: 'DELETE', path: `/comments/${id}`, args: [id] })
const accept = (postId: string, commentId: string): Call => ({
    action: 'acceptCommentAction',
    method: 'PUT',
    path: `/posts/${postId}/accepted-comment`,
    args: [postId, commentId],
    json: { commentId },
})
const block = (id: string): Call => ({ action: 'blockUserAction', method: 'PUT', path: `/me/blocks/${id}`, args: [id] })
const unblock = (id: string): Call => ({ action: 'unblockUserAction', method: 'DELETE', path: `/me/blocks/${id}`, args: [id] })

const SEARCHES = [
    { page: '2' },
    { page: '041' },
    { page: 'a' },
    { q: '100%' },
    { q: '%' },
    { q: '_' },
    { q: ' 자유 ' },
    { q: '없는 글' },
    { q: 'a'.repeat(81) },
]

const postCases: Case[] = [
    ...lists('비로그인', ''),
    ...lists('로그인', 'other'),
    read('게시판 목록', '', 'readBoards', '/boards', [null, null]),
    read('게시판 하나', '', 'readBoard', '/boards/qna', ['qna']),
    read('없는 게시판', '', 'readBoard', '/boards/nothing', ['nothing']),
    ...SEARCHES.map((search) => {
        const query = new URLSearchParams(Object.entries(search)).toString()
        return read(`검색 ${query.slice(0, 30)}`, '', 'readPosts', `/posts?board=free&${query}`, ['free', search, null])
    }),
    read('사이트맵', '', 'readSitemap', '/sitemap', []),
    ...[FREE_POST, REVIEW, DELETED_POST, UNKNOWN_ID, 'a'].map((id) => readPost(`글 ${id}`, id)),
    call('조회', 'other', { file: 'reads', action: 'viewPost', path: `/posts/${FREE_POST}/view`, args: [FREE_POST] }),
    readPost('조회 뒤', FREE_POST),
    call('글쓰기', 'other', createPost({ ...NEW_POST, boardKey: 'free', tripId: PUBLIC_TRIP }), { save: saveId('post') }),
    ...lists('글쓰기 뒤', 'owner'),
    { ...get('쓴 글의 좋아요', ''), request: ({ post: id = '' }) => ({ path: `/api/posts/${id}/like` }) },
    call('글 고치기', 'other', ({ post: id = '' }) => updatePost(id, { title: '고친 글', body: documentOf(paragraph('짧게')) })),
    call('고친 글', '', ({ post: id = '' }) => ({ file: 'reads', action: 'readPost', path: `/posts/${id}`, args: [id, null], method: 'GET' })),
    call('글 지우기', 'other', ({ post: id = '' }) => deletePost(id)),
    call('지운 글 고치기', 'other', ({ post: id = '' }) => updatePost(id, NEW_POST)),
    call('지운 글 지우기', 'other', ({ post: id = '' }) => deletePost(id)),
    call('비로그인의 글', '', createPost({ ...NEW_POST, boardKey: 'free' })),
    call('없는 게시판의 글', 'other', createPost({ ...NEW_POST, boardKey: 'nothing' })),
    call('없는 여행을 붙인 글', 'other', createPost({ ...NEW_POST, boardKey: 'free', tripId: UNKNOWN_ID })),
    refused('남의 비공개 여행을 붙인 글', 'target', createPost({ ...NEW_POST, boardKey: 'free', tripId: PRIVATE_TRIP })),
    call('빈 본문', 'other', createPost({ title: 'a', boardKey: 'free', body: documentOf(paragraph(' ')) })),
    call('틀린 본문', 'other', createPost({ title: 'a', boardKey: 'free', body: documentOf({ type: 'horizontalRule' }) })),
    refused('남의 글 고치기', 'admin', updatePost(FREE_POST, NEW_POST)),
    refused('남의 글 지우기', 'other', deletePost(FREE_POST)),
    call('틀린 글 번호', 'other', deletePost('a')),
    ...([true, true, false, false, 'true'] as const).map((liked, index) => call(`좋아요 ${index}`, 'target', likePost(FREE_POST, liked))),
    get('누른 사람의 좋아요', `/posts/${FREE_POST}/like`, 'other'),
    get('비로그인의 좋아요', `/posts/${FREE_POST}/like`),
    call('지운 글의 좋아요', 'target', likePost(DELETED_POST, true)),
    get('지운 글의 댓글', `/posts/${DELETED_POST}/comments`),
]

const commentCases: Case[] = [
    ...readQuestion('처음'),
    call('답', 'other', write(QUESTION, { body: ' 새 답 ' }), { save: saveId('answer') }),
    ...readQuestion('답 뒤'),
    call('답글', 'target', write(QUESTION, { body: '답글', parentId: FIRST_ANSWER }), { save: saveId('reply') }),
    ...readQuestion('답글 뒤'),
    call('답글의 답글', 'target', write(QUESTION, { body: '답글', parentId: REPLY })),
    call('다른 글의 댓글에 답글', 'target', write(QUESTION, { body: '답글', parentId: ON_REVIEW })),
    call('질문한 사람의 댓글', 'owner', write(REVIEW, { body: '후기의 댓글' })),
    call('지운 글에 댓글', 'other', write(DELETED_POST, { body: 'a' })),
    call('빈 댓글', 'other', write(QUESTION, { body: ' ' })),
    call('비로그인의 댓글', '', write(QUESTION, { body: 'a' })),
    refused('남의 질문 채택', 'other', accept(QUESTION, SECOND_ANSWER)),
    refused('관리자의 채택', 'admin', accept(QUESTION, SECOND_ANSWER)),
    refused('답글 채택', 'owner', accept(QUESTION, REPLY)),
    refused('질문이 아닌 글의 채택', 'target', accept(REVIEW, ON_REVIEW)),
    call('다른 글의 댓글 채택', 'owner', accept(QUESTION, ON_REVIEW)),
    call('첫 답 채택', 'owner', accept(QUESTION, FIRST_ANSWER)),
    ...readQuestion('첫 답 채택 뒤'),
    refused('다시 채택', 'owner', accept(QUESTION, FIRST_ANSWER)),
    call('둘째 답 채택', 'owner', accept(QUESTION, SECOND_ANSWER)),
    ...readQuestion('둘째 답 채택 뒤'),
    call('첫 답으로 되돌리기', 'owner', accept(QUESTION, FIRST_ANSWER)),
    ...readQuestion('첫 답으로 되돌린 뒤'),
    refused('남의 댓글 지우기', 'target', remove(FIRST_ANSWER)),
    call('답글 지우기', 'target', ({ reply = '' }) => remove(reply)),
    call('지운 답글 지우기', 'target', ({ reply = '' }) => remove(reply)),
    call('쓴 답 지우기', 'admin', ({ answer = '' }) => remove(answer)),
    ...readQuestion('지운 뒤'),
]

const peopleCases: Case[] = [
    call('차단', 'other', block(USER.target)),
    call('자신 차단', 'other', block(USER.other)),
    call('긴 사용자 차단', 'other', block('a'.repeat(37))),
    read('차단한 사람', 'other', 'readBlocks', '/me/blocks', [USER.other]),
    ...lists('차단한 뒤', 'other'),
    get('차단한 사람의 답이 있는 댓글', `/posts/${QUESTION}/comments`, 'other'),
    get('차단한 사람의 글의 댓글', `/posts/${REVIEW}/comments`, 'other'),
    readPost('차단한 사람의 글', REVIEW, 'other'),
    call('차단한 사람의 글에 좋아요', 'other', likePost(REVIEW, true)),
    call('차단한 사람의 글에 댓글', 'other', write(REVIEW, { body: 'a' })),
    read('차단한 사람의 프로필', 'other', 'readProfile', '/profiles/target', ['target', { id: USER.other }]),
    ...(['posts', 'trips', 'liked-trips'] as const).flatMap((tab) =>
        ['target', 'other', 'nobody'].map((username) =>
            read(`${username} 의 ${tab}`, 'other', 'readProfileTab', `/profiles/${username}/${tab}?page=2`, [username, tab, 2, USER.other]),
        ),
    ),
    call('차단 풀기', 'other', unblock(USER.target)),
    call('다시 차단 풀기', 'other', unblock(USER.target)),
    read('설정', 'other', 'readSettings', '/me/profile', [USER.other]),
    ...[
        { name: ' 새 이름 ', bio: ' 소개 ' },
        { name: '이름' },
        { name: 'a' },
        { name: '이름', avatarUploadId: UNKNOWN_ID },
        { name: '이름', avatarUploadId: null },
    ].map((input) =>
        call(`프로필 ${JSON.stringify(input)}`, 'other', {
            file: 'profile',
            action: 'updateProfileAction',
            method: 'PATCH',
            path: '/me/profile',
            args: [input],
            json: input,
        }),
    ),
    ...['Other', 'OWNER', 'a b', ' New.Name '].map((username) =>
        call(`사용자명 '${username}'`, 'other', {
            file: 'profile',
            action: 'changeUsernameAction',
            method: 'PUT',
            path: '/me/username',
            args: [username],
            json: { username },
        }),
    ),
    read('바꾼 프로필', '', 'readProfile', '/profiles/NEW.name', ['NEW.name', null]),
    read('옛 사용자명', '', 'readProfile', '/profiles/other', ['other', null]),
]

const uploadCases: Case[] = (['avatar', 'banner', 'avatar'] as const).flatMap((purpose, index) => [
    {
        name: `${index} ${purpose} 올리기`,
        request: {
            method: 'POST',
            path: '/api/uploads',
            actor: 'owner',
            createForm: () => {
                const form = new FormData()
                form.append('file', new File([Uint8Array.from(Buffer.from(PNG, 'base64'))], 'a.png', { type: 'image/png' }))
                form.append('purpose', purpose)
                return form
            },
        },
        save: saveId('upload'),
    } satisfies Case,
    call(`${index} ${purpose} 쓰기`, 'owner', ({ upload = '' }) => {
        const input = { name: '주인', [`${purpose}UploadId`]: upload }
        return { file: 'profile', action: 'updateProfileAction', method: 'PATCH', path: '/me/profile', args: [input], json: input }
    }),
])

const report = (name: string, actor: Actor, input: object, saved?: string): Case =>
    call(
        name,
        actor,
        { file: 'report', action: 'submitReportAction', path: '/reports', args: [input], json: input },
        saved ? { save: saveId(saved) } : {},
    )
/** The function keeps to itself which pages it has made again, which the new hub has to tell the site. */
const handle = (name: string, action: string, path: string, saved: string, additions: string[] = []): Case =>
    call(
        name,
        'admin',
        ({ [saved]: id = UNKNOWN_ID }) => ({ file: 'report', action: `${action}Action`, path: `/admin/reports/${id}/${path}`, args: [id] }),
        { additions },
    )
const hide = (name: string, saved: string) => handle(name, 'hideReportTarget', 'hide', saved, ['body.data.postId'])
const reopen = (name: string, saved: string) => handle(name, 'reopenReport', 'reopen', saved, ['body.data.postId'])
const about = (kind: string, targetId: string, reason = 'spam') => ({ kind, targetId, reason, memo: ' 메모 ' })
const restore = (id: string): Call => ({ file: 'report', action: 'restorePostAction', path: `/admin/posts/${id}/restore`, args: [id] })
const ban = (id: string): Call => ({ file: 'report', action: 'banUserAction', method: 'PUT', path: `/admin/users/${id}/ban`, args: [id] })
const unban = (id: string): Call => ({ file: 'report', action: 'unbanUserAction', method: 'DELETE', path: `/admin/users/${id}/ban`, args: [id] })
const listReports = (name: string, page = '1') => get(`${name}: 신고 목록`, `/admin/reports?page=${page}`, 'admin')

const reportCases: Case[] = [
    get('비로그인의 신고 목록', '/admin/reports'),
    get('관리자가 아닌 사람의 신고 목록', '/admin/reports', 'owner'),
    listReports('없을 때'),
    report('답 신고', 'target', about('comment', FIRST_ANSWER), 'answerReport'),
    listReports('답'),
    report('같은 신고', 'target', about('comment', FIRST_ANSWER, 'other')),
    report('틀린 신고', 'target', { kind: 'trip', targetId: 'a', reason: 'spam' }),
    report('비로그인의 신고', '', about('post', FREE_POST)),
    refused('관리자가 아닌 사람의 숨김', 'owner', {
        file: 'report',
        action: 'hideReportTargetAction',
        path: `/admin/reports/${UNKNOWN_ID}/hide`,
        args: [UNKNOWN_ID],
    }),
    ...readQuestion('숨기기 전'),
    hide('채택한 답 숨기기', 'answerReport'),
    ...readQuestion('숨긴 뒤'),
    listReports('숨긴 뒤'),
    hide('두 번 숨기기', 'answerReport'),
    reopen('숨긴 답 되살리기', 'answerReport'),
    ...readQuestion('되살린 뒤'),
    listReports('되살린 뒤', '9'),
    call('되살린 답 다시 채택', 'owner', accept(QUESTION, FIRST_ANSWER)),
    ...readQuestion('다시 채택한 뒤'),
    handle('기각', 'dismissReport', 'dismiss', 'answerReport'),
    reopen('기각 되돌리기', 'answerReport'),
    handle('기각하고 두기', 'dismissReport', 'dismiss', 'answerReport'),

    report('글 신고', 'other', about('post', REVIEW), 'postReport'),
    hide('글 숨기기', 'postReport'),
    readPost('숨긴 글', REVIEW),
    call('숨긴 글 복구', 'admin', restore(REVIEW)),
    call('보이는 글 복구', 'admin', restore(REVIEW)),
    readPost('복구한 글', REVIEW),
    call('글쓴이가 지우기', 'target', deletePost(REVIEW)),
    reopen('복구한 신고 되돌리기', 'postReport'),
    readPost('글쓴이가 지운 글', REVIEW),
    listReports('지운 글'),
    call('지운 글 복구', 'admin', restore(REVIEW)),
    hide('다시 숨기기', 'postReport'),
    reopen('다시 되살리기', 'postReport'),
    readPost('되살린 글', REVIEW),
    handle('글로 정지', 'banReportedUser', 'ban', 'postReport'),
    read('정지된 사람', 'admin', 'readProfile', '/profiles/target', ['target', { id: USER.admin, isAdmin: true }]),
    get('정지된 사람의 목록', '/trips', 'target'),
    read('정지된 사람이 빠진 사이트맵', '', 'readSitemap', '/sitemap', []),
    readPost('정지된 사람의 글', REVIEW),
    reopen('정지 되돌리기', 'postReport'),
    read('정지가 풀린 사람', 'admin', 'readProfile', '/profiles/target', ['target', { id: USER.admin, isAdmin: true }]),
    handle('글 기각', 'dismissReport', 'dismiss', 'postReport'),

    report('사용자 신고', 'other', about('user', USER.target, 'harassment'), 'userReport'),
    listReports('사용자'),
    hide('사용자 숨기기', 'userReport'),
    handle('사용자로 정지', 'banReportedUser', 'ban', 'userReport'),
    reopen('사용자 정지 되돌리기', 'userReport'),
    handle('사용자 기각', 'dismissReport', 'dismiss', 'userReport'),
    report('없는 댓글 신고', 'other', about('comment', UNKNOWN_ID), 'missingReport'),
    listReports('없는 댓글'),
    handle('없는 댓글로 정지', 'banReportedUser', 'ban', 'missingReport'),
    hide('없는 댓글 숨기기', 'missingReport'),
    hide('없는 신고', 'nothing'),
    call('신고 없이 정지', 'admin', ban(USER.target)),
    call('정지 풀기', 'admin', unban(USER.target)),
    refused('관리자가 아닌 사람의 정지', 'owner', ban(USER.target)),
]

const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=='

export const tripCommunitySuite: CompareSuite<string> = {
    name: 'trip-community',
    cases: [...postCases, ...commentCases, ...reportCases, ...peopleCases, ...uploadCases],
}
