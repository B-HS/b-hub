import type { Actor } from '../session'
import type { CapturedResponse, CompareCase, CompareSuite, RequestSpec } from '../types'

const POSTS = '/api/blog/posts'
const ADMIN_POSTS = '/api/blog/admin/posts'
const COMMENTS = '/api/blog/comments'
const SEARCH_LIMIT = 30
const COMMENT_LIMIT = 5
const NON_NUMERIC_ID = { status: 400, reason: '숫자가 아닌 식별자는 검증 오류' }
const GUARD_FIRST = { status: 401, reason: '가드가 본문 검증보다 먼저' }
const TITLE_LIMIT = 255
const DEFAULT_LIMIT = 20
const MAX_LISTED_COMMENTS = 20
const COMMENT_MARKS = ['isModerated', 'isSecret', 'isMasked', 'isAuthor']
/** What the original leaves out of comments. */
const COMMENT_ADDITIONS = {
    additions: [
        ...Array.from({ length: MAX_LISTED_COMMENTS }).flatMap((_, index) => COMMENT_MARKS.map((mark) => `body.data.comments[${index}].${mark}`)),
        'body.data.comment',
        'body.data.commentCount',
        'body.data.isModerated',
    ],
    extraStatements: { count: 2, reason: '쓴 댓글과 댓글 수를 다시 읽는다' },
}
/** The original also changes the time when the text stays the same, and hides comments as if their author had asked for it. */
const KEEPS_CHOICES = { ignoredTables: ['comments'] }
const KEEPS_ADMINISTRATORS = { extraStatements: { count: 2, reason: '지울 사용자와 남는 관리자를 확인한다' } }

const send = (name: string, method: string, path: string, json?: unknown, actor?: Actor, extra: Partial<RequestSpec> = {}): CompareCase => ({
    name,
    request: { method, path, ...(json === undefined ? {} : { json }), ...(actor ? { actor } : {}), ...extra },
})
const get = (name: string, path: string, actor?: Actor) => send(name, 'GET', path, undefined, actor)

/** What the new hub adds to each post of a list. */
const addToPosts = (...fields: ('match' | 'revision')[]) => ({
    additions: Array.from({ length: DEFAULT_LIMIT }, (_, index) => fields.map((field) => `body.data[${index}].${field}`)).flat(),
})
/** What the new hub adds to the draft of a post in the editor. */
const DRAFT_ADDITIONS = ['categoryName', 'images', 'readingMinutes', 'tags'].map((field) => `body.data.draft.${field}`)
const getEditor = (name: string, id: number): CompareCase => ({ ...get(name, `${ADMIN_POSTS}/${id}`, 'admin'), additions: DRAFT_ADDITIONS })

const CONTENT = {
    title: '편집한 제목',
    description: '편집한 본문',
    categoryId: 1,
    tagIds: [2, 1, 2, 999],
    isNotice: false,
    isHide: false,
    isComment: true,
}
const REVISION_KEY = 'revision'
const readRevision = ({ body }: CapturedResponse) => ({
    [REVISION_KEY]: (JSON.parse(body) as { data?: { revision?: string } }).data?.revision ?? '',
})
const withRevision = (name: string, method: string, path: string, json: Record<string, unknown>): CompareCase => ({
    name,
    request: (saved) => ({ method, path, actor: 'admin', json: { ...json, revision: saved[REVISION_KEY] } }),
    save: readRevision,
})
const loadRevision = (id: number): CompareCase => ({ ...getEditor(`편집 상태 ${id}`, id), save: readRevision })

const LIST_QUERIES = [
    '',
    '?view=summary',
    '?limit=2',
    '?limit=2&page=2',
    '?page=99',
    '?keyword=%20',
    '?keyword=100%25',
    '?keyword=_%EA%B8%80',
    '?keyword=TypeScript',
    '?keyword=%ED%83%80%EC%9E%85',
    '?categoryId=1',
    '?tagId=1',
    '?tagIds=1,2',
    '?tagIds=1,2&tagMatch=all',
    '?tagIds=%201%20,,2&tagId=2&tagMatch=all',
    '?isNotice=true',
    '?isNotice=false',
    '?isPublished=true',
    '?isPublished=false',
    '?isHide=true',
    '?isPublished=true&isHide=false&isNotice=false',
    '?status=all',
    '?status=published',
    '?status=scheduled',
    '?status=draft',
    '?status=hidden',
    '?status=revising',
]
const INVALID_LIST_QUERIES = [
    '?page=0',
    '?limit=101',
    '?limit=a',
    '?view=short',
    '?tagIds=a',
    '?tagIds=1,2,3,4,5,6,7,8,9,10,11',
    '?isHide=1',
    '?status=x',
    `?keyword=${'a'.repeat(101)}`,
]

const listCases = [...LIST_QUERIES, ...INVALID_LIST_QUERIES].flatMap((query, index) => [
    {
        ...send(`목록 ${query}`, 'GET', `${POSTS}${query}`, undefined, undefined, { headers: { 'x-forwarded-for': `198.51.100.${index + 1}` } }),
        ...addToPosts(...(query.includes('keyword=') ? (['match'] as const) : [])),
    },
    {
        ...get(`관리자 목록 ${query}`, `${POSTS}${query}`, 'admin'),
        ...addToPosts('revision', ...(query.includes('keyword=') ? (['match'] as const) : [])),
    },
])

const guardCases = (
    [
        ['POST', POSTS],
        ['PUT', `${POSTS}/1`],
        ['PUT', `${POSTS}/1/draft`],
        ['DELETE', `${POSTS}/1/draft`],
        ['POST', `${POSTS}/1/publish`],
        ['POST', `${POSTS}/1/unpublish`],
        ['GET', ADMIN_POSTS],
        ['GET', `${ADMIN_POSTS}/counts`],
        ['GET', `${ADMIN_POSTS}/1`],
        ['PATCH', `${ADMIN_POSTS}/1`],
        ['DELETE', `${ADMIN_POSTS}/1`],
        ['GET', '/api/blog/admin/users'],
        ['DELETE', '/api/blog/admin/users/compare-user-other'],
        ['GET', '/api/blog/admin/comments'],
        ['PATCH', '/api/blog/admin/comments/1'],
        ['DELETE', '/api/blog/admin/comments/1'],
    ] as const
).flatMap(([method, path]) => {
    const json = method === 'GET' || method === 'DELETE' ? undefined : { ...CONTENT, content: CONTENT, revision: '1.0' }
    return [send(`${method} ${path} 비로그인`, method, path, json), send(`${method} ${path} 일반 사용자`, method, path, json, 'user')]
})

const createCases = [
    send('글 작성 빈 초안', 'POST', POSTS, {}, 'admin'),
    send('글 작성 초안', 'POST', POSTS, { ...CONTENT, isPublished: false }, 'admin'),
    send('글 작성 발행', 'POST', POSTS, { title: '새 글', description: '본문', categoryId: 1, tagIds: [1], isPublished: true }, 'admin'),
    send(
        '글 작성 지난 시각 발행',
        'POST',
        POSTS,
        { ...CONTENT, isPublished: true, isNotice: true, isHide: true, isComment: false, publishedAt: '2025-01-02T03:04:05.678+09:00' },
        'admin',
    ),
    send('글 작성 예약', 'POST', POSTS, { ...CONTENT, isPublished: true, publishedAt: '2027-01-02T03:04:05Z' }, 'admin'),
    send('글 작성 너무 먼 예약', 'POST', POSTS, { ...CONTENT, isPublished: true, publishedAt: '2030-01-01T00:00:00Z' }, 'admin'),
    send('글 작성 너무 이른 시각', 'POST', POSTS, { ...CONTENT, isPublished: true, publishedAt: '1999-01-01T00:00:00Z' }, 'admin'),
    send('글 작성 초안은 시각 무시', 'POST', POSTS, { ...CONTENT, publishedAt: '2030-01-01T00:00:00Z' }, 'admin'),
    send('글 작성 발행 제목 없음', 'POST', POSTS, { description: '본문', categoryId: 1, isPublished: true }, 'admin'),
    send('글 작성 발행 카테고리 없음', 'POST', POSTS, { title: '제목', description: '본문', isPublished: true }, 'admin'),
    send('글 작성 없는 카테고리', 'POST', POSTS, { ...CONTENT, categoryId: 999 }, 'admin'),
    send('글 작성 긴 제목', 'POST', POSTS, { ...CONTENT, title: '가'.repeat(TITLE_LIMIT + 1) }, 'admin'),
    send('글 작성 잘못된 태그', 'POST', POSTS, { ...CONTENT, tagIds: ['1'] }, 'admin'),
    send('글 작성 잘못된 시각', 'POST', POSTS, { ...CONTENT, publishedAt: 'yesterday' }, 'admin'),
    { ...send('비로그인 잘못된 본문', 'POST', POSTS, { title: 1 }), intended: GUARD_FIRST },
]

const updateCases = [
    send('글 수정 제목만', 'PUT', `${POSTS}/1`, { title: '바꾼 제목' }, 'admin'),
    send('글 수정 태그만', 'PUT', `${POSTS}/1`, { tagIds: [3, 1] }, 'admin'),
    send('글 수정 태그 비우기', 'PUT', `${POSTS}/1`, { tagIds: [] }, 'admin'),
    send('글 수정 플래그만', 'PUT', `${POSTS}/1`, { isNotice: true, isComment: false }, 'admin'),
    send('글 수정 옛 판', 'PUT', `${POSTS}/1`, { title: '충돌', revision: '1.0' }, 'admin'),
    send('글 수정 발행 시각', 'PUT', `${POSTS}/1`, { publishedAt: '2026-01-31T00:00:00Z' }, 'admin'),
    send('글 수정 공개 글을 예약', 'PUT', `${POSTS}/1`, { publishedAt: '2027-01-31T00:00:00Z' }, 'admin'),
    send('글 수정 없는 카테고리', 'PUT', `${POSTS}/1`, { categoryId: 999 }, 'admin'),
    send('글 수정 빈 제목', 'PUT', `${POSTS}/1`, { title: '' }, 'admin'),
    send('글 수정 없는 글', 'PUT', `${POSTS}/999`, { title: '제목' }, 'admin'),
    send('글 수정 빈 본문', 'PUT', `${POSTS}/1`, {}, 'admin'),
    send('초안 있는 글 내리기', 'PUT', `${POSTS}/2`, { isPublished: false }, 'admin'),
    getEditor('내린 글', 2),
    send('내린 글 다시 발행', 'PUT', `${POSTS}/2`, { isPublished: true }, 'admin'),
    send('미완성 초안 발행', 'PUT', `${POSTS}/4`, { isPublished: true }, 'admin'),
    send('초안 채워 발행', 'PUT', `${POSTS}/4`, { isPublished: true, categoryId: 2 }, 'admin'),
    send('예약 글 바로 발행', 'PUT', `${POSTS}/5`, { publishedAt: null }, 'admin'),
    send('숨기기', 'PATCH', `${ADMIN_POSTS}/5`, { isHide: true }, 'admin'),
    send('숨기기 잘못된 본문', 'PATCH', `${ADMIN_POSTS}/5`, { isHide: 'true' }, 'admin'),
    send('숨기기 없는 글', 'PATCH', `${ADMIN_POSTS}/999`, { isHide: true }, 'admin'),
]

const draftCases = [
    loadRevision(1),
    withRevision('공개 글 초안 저장', 'PUT', `${POSTS}/1/draft`, { ...CONTENT, title: '초안 제목' }),
    withRevision('공개 글 초안 다시 저장', 'PUT', `${POSTS}/1/draft`, { ...CONTENT, title: '', categoryId: null, tagIds: [] }),
    getEditor('초안이 생긴 글', 1),
    { ...get('초안이 생긴 목록', `${POSTS}?status=revising&view=summary`, 'admin'), ...addToPosts('revision') },
    get('상태별 수', `${ADMIN_POSTS}/counts`, 'admin'),
    send('초안 옛 판', 'PUT', `${POSTS}/1/draft`, { ...CONTENT, revision: '0.0' }, 'admin'),
    send('초안 옛 판 강제', 'PUT', `${POSTS}/1/draft`, { ...CONTENT, revision: '0.0', force: true }, 'admin'),
    send('초안 판 누락', 'PUT', `${POSTS}/1/draft`, CONTENT, 'admin'),
    send('초안 없는 카테고리', 'PUT', `${POSTS}/1/draft`, { ...CONTENT, categoryId: 999, revision: '0.0', force: true }, 'admin'),
    send('초안 버리기', 'DELETE', `${POSTS}/1/draft`, undefined, 'admin'),
    send('없는 초안 버리기', 'DELETE', `${POSTS}/1/draft`, undefined, 'admin'),
    send('없는 글 초안 버리기', 'DELETE', `${POSTS}/999/draft`, undefined, 'admin'),
    loadRevision(1),
    withRevision('발행', 'POST', `${POSTS}/1/publish`, { content: CONTENT }),
    withRevision('시각을 정해 발행', 'POST', `${POSTS}/1/publish`, { content: CONTENT, publishedAt: '2026-02-01T00:00:00.999Z' }),
    send('발행 옛 판', 'POST', `${POSTS}/1/publish`, { content: CONTENT, revision: '0.0' }, 'admin'),
    send('발행 미완성', 'POST', `${POSTS}/1/publish`, { content: { ...CONTENT, title: ' ' }, revision: '0.0', force: true }, 'admin'),
    send('발행 없는 글', 'POST', `${POSTS}/999/publish`, { content: CONTENT, revision: '0.0' }, 'admin'),
    loadRevision(1),
    withRevision('내리기', 'POST', `${POSTS}/1/unpublish`, { content: { ...CONTENT, title: '' } }),
    withRevision('내린 글 저장', 'PUT', `${POSTS}/1/draft`, CONTENT),
    withRevision('내린 글 예약', 'POST', `${POSTS}/1/publish`, { content: CONTENT, publishedAt: '2027-02-01T00:00:00Z' }),
    withRevision('예약 글 미완성 저장', 'PUT', `${POSTS}/1/draft`, { ...CONTENT, categoryId: null }),
    loadRevision(1),
    withRevision('예약 글 저장', 'PUT', `${POSTS}/1/draft`, { ...CONTENT, title: '예약 수정' }),
    withRevision('예약 글 내리기', 'POST', `${POSTS}/1/unpublish`, { content: CONTENT }),
    withRevision('다시 공개', 'POST', `${POSTS}/1/publish`, { content: CONTENT, publishedAt: null }),
]

const commentCases: CompareCase[] = [
    get('댓글 비로그인', `${COMMENTS}?postId=1`),
    get('댓글 작성자', `${COMMENTS}?postId=1`, 'other'),
    get('댓글 관리자', `${COMMENTS}?postId=1`, 'admin'),
    get('숨긴 글 댓글', `${COMMENTS}?postId=3`, 'user'),
    get('숨긴 글 댓글 관리자', `${COMMENTS}?postId=3`, 'admin'),
    get('없는 글 댓글', `${COMMENTS}?postId=999`),
    get('없는 글 댓글 관리자', `${COMMENTS}?postId=999`, 'admin'),
    get('댓글 글 누락', COMMENTS),
    send('댓글 작성 비로그인', 'POST', COMMENTS, { postId: 1, comment: '댓글' }),
    send('댓글 작성 관리자', 'POST', COMMENTS, { postId: 1, comment: '관리자 댓글', isHide: true }, 'admin'),
    send('댓글 작성 닫힌 글', 'POST', COMMENTS, { postId: 2, comment: '댓글' }, 'admin'),
    send('댓글 작성 숨긴 글', 'POST', COMMENTS, { postId: 3, comment: '댓글' }, 'other'),
    send('댓글 작성 숨긴 글 관리자', 'POST', COMMENTS, { postId: 3, comment: '댓글' }, 'admin'),
    send('댓글 작성 빈 내용', 'POST', COMMENTS, { postId: 1, comment: '' }, 'admin'),
    send('댓글 수정', 'PATCH', `${COMMENTS}/2`, { comment: '고친 댓글' }, 'other'),
    { ...send('댓글 공개 전환', 'PATCH', `${COMMENTS}/2`, { isHide: false }, 'other'), ...KEEPS_CHOICES },
    send('남의 댓글 수정', 'PATCH', `${COMMENTS}/2`, { comment: '고친 댓글' }, 'admin'),
    send('없는 댓글 수정', 'PATCH', `${COMMENTS}/999`, { comment: '고친 댓글' }, 'admin'),
    ...Array.from({ length: COMMENT_LIMIT + 1 }, (_, index) =>
        send(`댓글 작성 ${index + 1}번째`, 'POST', COMMENTS, { postId: 1, comment: `댓글 ${index}` }, 'user'),
    ),
    send('숨긴 글의 내 댓글 지우기', 'DELETE', `${COMMENTS}/3`, undefined, 'user'),
    send('남의 댓글 지우기', 'DELETE', `${COMMENTS}/2`, undefined, 'user'),
    send('댓글 지우기', 'DELETE', `${COMMENTS}/2`, undefined, 'other'),
    send('댓글 지우기 비로그인', 'DELETE', `${COMMENTS}/1`),
    get('관리자 댓글 목록', '/api/blog/admin/comments', 'admin'),
    { ...send('관리자 댓글 숨기기', 'PATCH', '/api/blog/admin/comments/1', { isHide: true }, 'admin'), ...KEEPS_CHOICES },
    send('관리자 없는 댓글 숨기기', 'PATCH', '/api/blog/admin/comments/999', { isHide: true }, 'admin'),
    { ...send('관리자 댓글 지우기', 'DELETE', '/api/blog/admin/comments/1', undefined, 'admin'), ...KEEPS_CHOICES },
    send('관리자 없는 댓글 지우기', 'DELETE', '/api/blog/admin/comments/999', undefined, 'admin'),
].map((compareCase) => ({ ...compareCase, ...COMMENT_ADDITIONS }))

export const blogPostsSuite: CompareSuite = {
    name: 'blog-posts',
    cases: [
        ...listCases,
        get('피드', `${POSTS}/feed`),
        get('피드 하나', `${POSTS}/feed?limit=1`),
        get('피드 잘못된 개수', `${POSTS}/feed?limit=0`),
        ...[1, 2, 3, 4, 5, 6, 999].flatMap((id) => [get(`글 ${id}`, `${POSTS}/${id}`), get(`관리자 글 ${id}`, `${POSTS}/${id}`, 'admin')]),
        { ...get('숫자가 아닌 글', `${POSTS}/abc`), intended: NON_NUMERIC_ID },
        ...[1, 2, 6, 999].map((id) => getEditor(`편집 상태 확인 ${id}`, id)),
        get('관리자 글 목록', ADMIN_POSTS, 'admin'),
        get('관리자 글 수', `${ADMIN_POSTS}/counts`, 'admin'),
        ...guardCases,
        ...commentCases,
        ...createCases,
        ...updateCases,
        ...draftCases,
        send('글 지우기', 'DELETE', `${ADMIN_POSTS}/7`, undefined, 'admin'),
        send('없는 글 지우기', 'DELETE', `${ADMIN_POSTS}/7`, undefined, 'admin'),
        get('관리자 사용자 목록', '/api/blog/admin/users', 'admin'),
        { ...send('사용자 지우기', 'DELETE', '/api/blog/admin/users/compare-user-other', undefined, 'admin'), ...KEEPS_ADMINISTRATORS },
        { ...send('없는 사용자 지우기', 'DELETE', '/api/blog/admin/users/unknown', undefined, 'admin'), ...KEEPS_ADMINISTRATORS },
        ...Array.from({ length: SEARCH_LIMIT + 1 }, (_, index) => ({
            ...send(`검색 ${index + 1}번째`, 'GET', `${POSTS}?keyword=rust&view=summary&limit=1`, undefined, undefined, {
                headers: { 'x-forwarded-for': '203.0.113.77, 10.0.0.1' },
            }),
            ...addToPosts('match'),
        })),
        { ...get('마지막 목록', `${POSTS}?view=summary`, 'admin'), ...addToPosts('revision') },
    ],
}
