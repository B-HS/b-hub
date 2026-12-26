import type { CompareCase, CompareSuite, RequestSpec } from '../../../types'

const IDS = { owner: '0a000000-0000-4000-8000-000000000001', other: '0a000000-0000-4000-8000-000000000002' }
const NOTICE = '0c000000-0000-4000-8000-000000000001'
const COMMENT = '0d000000-0000-4000-8000-000000000001'
const MISSING = '0c000000-0000-4000-8000-00000000ffff'
const UNKNOWN_FILE = '3f2b8c1e-5a47-4d9e-9b3a-1c2d3e4f5a6b'
const EXTENSION_ORIGIN = `chrome-extension://${'a'.repeat(32)}`
const EVIL = { headers: { origin: 'https://evil.example.test' } }
const MEGABYTE = 1024 * 1024
const EMOJI = '\u{1F3B5}'

type Extra = Partial<RequestSpec<string>>
type Case = CompareCase<string>
const get = (name: string, path: string, actor?: string): Case => ({ name, request: { path, actor } })
const send = (name: string, method: string, path: string, json?: unknown, extra: Extra = {}): Case => ({
    name,
    request: { method, path, json, actor: 'owner', ...extra },
})
const raw = (name: string, method: string, path: string, body: string, contentType = 'application/json'): Case => ({
    name,
    request: { method, path, body, headers: { 'content-type': contentType }, actor: 'owner' },
})

const PROFILE = { name: ' 새 이름 ', handle: 'renamed', bio: ' 소개\n둘째 줄 ', isPublic: true, avatarKey: null as unknown }
const saveProfile = (name: string, changes: object, extra: Extra = {}) => send(name, 'PATCH', '/api/profiles/me', { ...PROFILE, ...changes }, extra)
const DISPLAY = { versionDisplay: 'title', logoOpacity: 55 }
const saveDisplay = (name: string, changes: object, extra: Extra = {}) =>
    send(name, 'PATCH', '/api/preferences/display', { ...DISPLAY, ...changes }, extra)

export const profileSuite: CompareSuite<string> = {
    name: 'profiles',
    cases: [
        get('내 프로필', '/api/profiles/me', 'owner'),
        get('내 프로필 비로그인', '/api/profiles/me'),
        get('끝난 로그인의 내 프로필', '/api/profiles/me', 'expired'),
        get('비로그인이 보는 프로필', '/api/profiles/owner'),
        get('본인이 보는 프로필', '/api/profiles/owner', 'owner'),
        get('비공개 프로필', '/api/profiles/other', 'owner'),
        get('관리자가 보는 비공개 프로필', '/api/profiles/other', 'admin'),
        get('본인의 비공개 프로필', '/api/profiles/other', 'other'),
        get('없는 핸들', '/api/profiles/missing'),
        get('대문자 핸들', '/api/profiles/Owner'),
        get('한글 핸들', `/api/profiles/${encodeURIComponent('한글핸들')}`),
        get('빈칸이 든 핸들', '/api/profiles/owner%20'),
        get('기록', '/api/profiles/owner/records'),
        get('비공개 기록', '/api/profiles/other/records', 'owner'),
        get('본인의 비공개 기록', '/api/profiles/other/records', 'other'),
        get('틀린 핸들의 기록', '/api/profiles/A!/records'),
        send('팔로우', 'PUT', '/api/profiles/admin/follow'),
        send('두 번째 팔로우', 'PUT', '/api/profiles/admin/follow'),
        get('팔로우한 사람', '/api/profiles/admin', 'owner'),
        get('남이 보는 팔로우', '/api/profiles/owner', 'other'),
        send('해제', 'DELETE', '/api/profiles/admin/follow'),
        send('두 번째 해제', 'DELETE', '/api/profiles/admin/follow'),
        send('자기 자신의 팔로우', 'PUT', '/api/profiles/owner/follow'),
        send('비공개인 사람의 팔로우', 'PUT', '/api/profiles/other/follow'),
        send('틀린 핸들의 팔로우', 'PUT', '/api/profiles/A!/follow'),
        send('비로그인의 팔로우', 'PUT', '/api/profiles/admin/follow', undefined, { actor: undefined }),
        send('다른 출처의 팔로우', 'PUT', '/api/profiles/admin/follow', undefined, EVIL),
        send('확장의 팔로우', 'PUT', '/api/profiles/admin/follow', undefined, { headers: { origin: EXTENSION_ORIGIN } }),
        send('다른 계정의 화면의 팔로우', 'PUT', '/api/profiles/admin/follow', undefined, { headers: { 'x-viewer-id': IDS.other } }),
        saveProfile('쓰고 있는 핸들', { handle: 'admin' }),
        saveProfile('없는 사진', { avatarKey: `avatar/${UNKNOWN_FILE}.png` }),
        saveProfile('쓰고 있는 핸들과 없는 사진', { handle: 'admin', avatarKey: `avatar/${UNKNOWN_FILE}.png` }),
        saveProfile('틀린 사진', { avatarKey: '../secret.png' }),
        saveProfile('모르는 칸', { userId: IDS.other }),
        saveProfile('빈 이름', { name: ' \u{3000} ' }),
        saveProfile('긴 이름', { name: EMOJI.repeat(41) }),
        saveProfile('비로그인의 저장', {}, { actor: undefined }),
        saveProfile('다른 출처의 저장', {}, EVIL),
        saveProfile('다른 계정의 화면의 저장', {}, { headers: { 'x-viewer-id': IDS.other } }),
        saveProfile('큰 본문', { bio: 'a'.repeat(4096) }),
        raw('깨진 본문', 'PATCH', '/api/profiles/me', '{"name":'),
        raw('JSON 이 아닌 형식', 'PATCH', '/api/profiles/me', JSON.stringify(PROFILE), 'text/plain'),
        saveProfile('저장', { name: EMOJI.repeat(40), bio: '가'.repeat(300) }),
        saveProfile('같은 핸들로 다시 저장', {}),
        get('옛 핸들', '/api/profiles/owner'),
        get('새 핸들', '/api/profiles/renamed'),
        get('바뀐 이름의 세션', '/api/auth/get-session', 'owner'),
        saveProfile('비공개로 바꾸기', { isPublic: false }),
        get('비공개로 바꾼 프로필', '/api/profiles/renamed', 'other'),
        get('표시 설정의 처음 값', '/api/preferences/display', 'owner'),
        get('비로그인의 표시 설정', '/api/preferences/display'),
        saveDisplay('표시 설정 저장', {}),
        saveDisplay('표시 설정 다시 저장', { versionDisplay: 'logo', logoOpacity: 0 }),
        get('저장한 표시 설정', '/api/preferences/display', 'owner'),
        saveDisplay('범위를 넘는 표시 설정', { logoOpacity: 101 }),
        saveDisplay('소수인 표시 설정', { logoOpacity: 0.5 }),
        saveDisplay('모르는 표시 방법', { versionDisplay: 'both' }),
        saveDisplay('모르는 칸의 표시 설정', { userId: IDS.other }),
        saveDisplay('비로그인의 표시 설정 저장', {}, { actor: undefined }),
        saveDisplay('다른 출처의 표시 설정 저장', {}, EVIL),
        saveDisplay('다른 계정의 화면의 표시 설정 저장', {}, { headers: { 'x-viewer-id': IDS.other } }),
        get('남의 표시 설정', '/api/preferences/display', 'other'),
        get('빈 차단 목록', '/api/blocks', 'owner'),
        get('비로그인의 차단 목록', '/api/blocks'),
        send('비공개인 사람의 차단', 'PUT', '/api/blocks/other'),
        send('두 번째 차단', 'PUT', '/api/blocks/other'),
        send('다른 사람의 차단', 'PUT', '/api/blocks/admin'),
        get('차단 목록', '/api/blocks', 'owner'),
        send('차단 해제', 'DELETE', '/api/blocks/other'),
        send('두 번째 차단 해제', 'DELETE', '/api/blocks/other'),
        send('자기 자신의 차단', 'PUT', '/api/blocks/renamed'),
        send('자기 자신의 차단 해제', 'DELETE', '/api/blocks/renamed'),
        send('없는 사람의 차단', 'PUT', '/api/blocks/missing'),
        send('틀린 핸들의 차단', 'PUT', '/api/blocks/A!'),
        send('비로그인의 차단', 'PUT', '/api/blocks/admin', undefined, { actor: undefined }),
        send('다른 출처의 차단', 'PUT', '/api/blocks/admin', undefined, EVIL),
        send('다른 출처의 틀린 차단', 'PUT', '/api/blocks/A!', undefined, EVIL),
        get('사용자 목록', '/api/users'),
        ...['0', '', 'a', '041', '1.0', '2', '9007199254740991', '9007199254740992'].map((page) =>
            get(`사용자 목록의 쪽 ${JSON.stringify(page)}`, `/api/users?page=${page}`),
        ),
        send('기록 바꾸기', 'PATCH', '/api/records', { chartId: `chart-${'1'.repeat(32)}`, lamp: 'HARD' }, { actor: 'admin' }),
        get('기록을 바꾼 뒤의 사용자 목록', '/api/users'),
    ],
}

const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3]
const JPEG = [0xff, 0xd8, 0xff, 0xe0, 1]
const GIF = [...new TextEncoder().encode('GIF89a'), 1]
const WEBP = [...new TextEncoder().encode('RIFF....WEBPVP8 ')]
const AVIF = [0, 0, 0, 0x20, ...new TextEncoder().encode('ftypavif')]
const createFile = (bytes: number[], size = bytes.length, type = 'image/png') => {
    const content = new Uint8Array(size)
    content.set(bytes)
    return new File([content], '그림.png', { type })
}
type Entry = File | string
const createForm = (file?: Entry, purpose?: Entry) => () => {
    const form = new FormData()
    if (file !== undefined) form.append('file', file)
    if (purpose !== undefined) form.append('purpose', purpose)
    return form
}
const upload = (name: string, file?: Entry, purpose: Entry | undefined = 'board', extra: Extra = {}): Case => ({
    name,
    request: { method: 'POST', path: '/api/uploads', createForm: createForm(file, purpose), actor: 'owner', ...extra },
})
const readId = (body: string) => {
    const { data }: { data?: { id?: string } } = JSON.parse(body)
    return data?.id ?? ''
}
const withAvatar = (name: string, avatar: string, actor = 'owner'): Case => ({
    name,
    request: (saved) => ({ method: 'PATCH', path: '/api/profiles/me', json: { ...PROFILE, avatarKey: saved[avatar] ?? null }, actor }),
})
const open = (name: string, key: string, actor?: string): Case => ({ name, request: (saved) => ({ path: `/api/files/${saved[key]}`, actor }) })

export const fileSuite: CompareSuite<string> = {
    name: 'files',
    cases: [
        { ...upload('본문 그림', createFile(PNG)), save: ({ body }) => ({ picture: readId(body) }) },
        upload('형식을 다르게 적은 그림', createFile(JPEG, JPEG.length, 'text/html')),
        upload('GIF', createFile(GIF)),
        upload('WebP', createFile(WEBP)),
        upload('AVIF', createFile(AVIF)),
        upload('SVG', createFile([0x3c, 0x73, 0x76, 0x67])),
        upload('빈 파일', createFile([])),
        upload('4MB 의 본문 그림', createFile(PNG, 4 * MEGABYTE)),
        upload('4MB 를 넘는 본문 그림', createFile(PNG, 4 * MEGABYTE + 1)),
        upload('상한을 넘는 요청', createFile(PNG, 5 * MEGABYTE)),
        upload('움직이는 프로필 사진', createFile(GIF), 'avatar'),
        upload('2MB 를 넘는 프로필 사진', createFile(PNG, 2 * MEGABYTE + 1), 'avatar'),
        upload('모르는 용도', createFile(PNG), 'other'),
        upload('파일로 보낸 용도', createFile(PNG), createFile(PNG)),
        upload('글자로 보낸 파일', 'text'),
        upload('파일이 없다'),
        { name: '용도가 없다', request: { method: 'POST', path: '/api/uploads', createForm: createForm(createFile(PNG)), actor: 'owner' } },
        raw('multipart 가 아닌 업로드', 'POST', '/api/uploads', '{}'),
        raw('깨진 multipart', 'POST', '/api/uploads', '깨진 본문', 'multipart/form-data; boundary=a'),
        raw('경계가 없는 multipart', 'POST', '/api/uploads', '깨진 본문', 'multipart/form-data'),
        upload('비로그인의 업로드', createFile(PNG), 'board', { actor: undefined }),
        upload('다른 출처의 업로드', createFile(PNG), 'board', EVIL),
        upload('다른 계정의 화면의 업로드', createFile(PNG), 'board', { headers: { 'x-viewer-id': IDS.other } }),
        open('그림', 'picture'),
        { name: '빗금을 바꿔 적은 그림', request: ({ picture = '' }) => ({ path: `/api/files/${encodeURIComponent(picture)}` }) },
        get('없는 그림', `/api/files/board/${UNKNOWN_FILE}.png`),
        get('틀린 확장자', `/api/files/board/${UNKNOWN_FILE}.avif`),
        get('틀린 키', '/api/files/board'),
        get('더 깊은 키', `/api/files/board/a/${UNKNOWN_FILE}.png`),
        withAvatar('본문 그림을 프로필 사진으로', 'picture'),
        { ...upload('첫 프로필 사진', createFile(PNG), 'avatar'), save: ({ body }) => ({ first: readId(body) }) },
        { ...upload('둘째 프로필 사진', createFile(WEBP), 'avatar'), save: ({ body }) => ({ second: readId(body) }) },
        withAvatar('남의 프로필 사진', 'first', 'other'),
        withAvatar('첫 사진으로 저장', 'first'),
        withAvatar('같은 사진으로 다시 저장', 'first'),
        get('사진이 있는 프로필', '/api/profiles/renamed'),
        open('프로필 사진', 'first', 'other'),
        withAvatar('둘째 사진으로 바꾸기', 'second'),
        open('지워진 사진', 'first'),
        withAvatar('지워진 사진으로 저장', 'first'),
        withAvatar('사진 빼기', 'none'),
        ...Array.from({ length: 24 }, (_, index) => upload(`연달아 올리기 ${index + 1}`, createFile(PNG))),
        upload('한도를 넘은 틀린 파일', createFile([])),
        upload('남의 업로드', createFile(PNG), 'board', { actor: 'other' }),
    ],
}

export const fileFailureSuite: CompareSuite<string> = {
    name: 'files-down',
    upstream: [{ match: /^(?:PUT|GET) \/r2\//, status: 500, headers: { 'content-type': 'application/xml' }, body: '<Error/>' }],
    cases: [upload('저장소가 실패한 업로드', createFile(PNG)), get('저장소가 실패한 그림', `/api/files/board/${UNKNOWN_FILE}.png`)],
}

const createText = (text: string) => ({ type: 'paragraph', content: [{ type: 'text', text }] })
const createContent = (...content: unknown[]) => ({ type: 'doc', content })
const createImage = (alt: string, src = `/api/files/board/${UNKNOWN_FILE}.png`) => ({ type: 'image', attrs: { src, alt } })
/** Every quote adds two levels to the tree. */
const createDeep = (quotes: number) =>
    createContent(Array.from({ length: quotes }).reduce<object>((content) => ({ type: 'blockquote', content: [content] }), createText('본문')))
const RICH = createContent(
    { type: 'heading', attrs: { level: 2, extra: 1 }, content: [{ type: 'text', text: '제목', marks: [{ type: 'italic' }, { type: 'bold' }] }] },
    {
        type: 'paragraph',
        content: [{ type: 'text', text: '링크', marks: [{ type: 'link', attrs: { href: 'https://example.com/a?b=1&c=2' } }] }, { type: 'hardBreak' }],
    },
    { type: 'orderedList', attrs: { start: 3 }, content: [{ type: 'listItem', content: [createText('하나 "둘" </script>')] }] },
    { type: 'codeBlock', attrs: { language: 'rust' }, content: [{ type: 'text', text: 'a\tb\u{2028}' }] },
    { type: 'horizontalRule' },
    createImage('그림'),
)
const POST = { kind: 'general', title: ' 새 글 ', content: createContent(createText('본문')) }
const publish = (name: string, changes: object, extra: Extra = {}) => send(name, 'POST', '/api/board/posts', { ...POST, ...changes }, extra)
const publishAs = (actor: string, name: string, changes: object = {}) => publish(name, changes, { actor })
const saving = (key: string, item: Case): Case => ({ ...item, save: ({ body }) => ({ [key]: readId(body) }) })
const EDIT = { title: ' 고친 글 ', content: createContent(createText('고친 본문')) }
const onPost = (name: string, method: string, post: string, json?: unknown, extra: Extra = {}, rest = ''): Case => ({
    name,
    request: (saved) => ({ method, path: `/api/board/posts/${saved[post] ?? post}${rest}`, json, actor: 'owner', ...extra }),
})
const comment = (name: string, post: string, content: unknown = '댓글', extra: Extra = {}) =>
    onPost(name, 'POST', post, { content }, extra, '/comments')
const deleteComment = (name: string, id: string, extra: Extra = {}): Case => ({
    name,
    request: (saved) => ({ method: 'DELETE', path: `/api/board/comments/${saved[id] ?? id}`, actor: 'owner', ...extra }),
})
const AS_ADMIN = { actor: 'admin' }
const AS_OTHER = { actor: 'other' }
const NOBODY = { actor: undefined }

export const boardSuite: CompareSuite<string> = {
    name: 'board',
    cases: [
        get('목록', '/api/board/posts'),
        ...['0', '', 'a', '2', '9007199254740991'].map((page) => get(`목록의 쪽 ${JSON.stringify(page)}`, `/api/board/posts?page=${page}`)),
        get('공지', `/api/board/posts/${NOTICE}`),
        get('관리자가 보는 공지', `/api/board/posts/${NOTICE}`, 'admin'),
        get('없는 글', `/api/board/posts/${MISSING}`),
        get('틀린 글 번호', '/api/board/posts/not-a-uuid'),
        get('댓글', `/api/board/posts/${NOTICE}/comments`, 'owner'),
        get('비로그인의 댓글', `/api/board/posts/${NOTICE}/comments`),
        get('댓글의 틀린 쪽', `/api/board/posts/${NOTICE}/comments?page=-1`),
        get('없는 글의 댓글', `/api/board/posts/${MISSING}/comments`),
        get('비로그인의 내 활동', '/api/board/mine'),
        get('관리자의 내 활동', '/api/board/mine', 'admin'),
        publish('회원의 공지', { kind: 'notice' }),
        publish('회원의 틀린 공지', { kind: 'notice', content: createContent() }),
        publish('모르는 종류', { kind: 'pinned' }),
        publish('빈 제목', { title: ' ' }),
        publish('긴 제목', { title: EMOJI.repeat(101) }),
        publish('모르는 칸', { authorId: IDS.other }),
        publish('글자인 본문', { content: '<p>본문</p>' }),
        publish('빈 본문', { content: createContent(createText(' ')) }),
        publish('빈 객체인 본문', { content: {} }),
        publish('모르는 조각', { content: createContent({ type: 'script' }) }),
        publish('밖의 그림', { content: createContent(createImage('', 'https://example.com/a.png')) }),
        publish('프로필 사진인 그림', { content: createContent(createImage('', `/api/files/avatar/${UNKNOWN_FILE}.png`)) }),
        publish('201자의 그림 설명', { content: createContent(createImage('가'.repeat(201))) }),
        publish('그림 21장', { content: createContent(...Array.from({ length: 21 }, () => createImage(''))) }),
        publish('200KB 를 넘는 본문', { content: createContent(createText('a'.repeat(200 * 1024))) }),
        publish('상한을 넘는 요청', { title: 'a'.repeat(210_000) }),
        publish('깊은 본문', { content: createDeep(50) }),
        {
            ...publish('더 깊은 본문', { content: createDeep(70) }),
            intended: { status: 400, reason: '128층을 넘으면 읽는 데서 멈춰 코드가 VALIDATION_ERROR 다' },
        },
        raw('깨진 글', 'POST', '/api/board/posts', '{'),
        raw('JSON 이 아닌 글', 'POST', '/api/board/posts', JSON.stringify(POST), 'text/plain'),
        publish('비로그인의 글', {}, NOBODY),
        publish('다른 출처의 글', {}, EVIL),
        publish('다른 계정의 화면의 글', {}, { headers: { 'x-viewer-id': IDS.other } }),
        saving('post', publish('글', {})),
        saving('rich', publish('서식이 있는 글', { title: EMOJI.repeat(100), content: RICH })),
        saving('notice', publishAs('admin', '관리자의 공지', { kind: 'notice' })),
        get('목록의 새 글', '/api/board/posts', 'other'),
        onPost('글 읽기', 'GET', 'rich', undefined, NOBODY),
        onPost('본인의 글 읽기', 'GET', 'rich'),
        onPost('관리자의 글 읽기', 'GET', 'rich', undefined, AS_ADMIN),
        onPost('글 고치기', 'PATCH', 'post', EDIT),
        onPost('종류를 넣은 고치기', 'PATCH', 'post', { ...EDIT, kind: 'general' }),
        onPost('틀린 본문으로 고치기', 'PATCH', 'post', { ...EDIT, content: createContent() }),
        onPost('남의 글 고치기', 'PATCH', 'post', EDIT, AS_OTHER),
        onPost('남의 글을 틀리게 고치기', 'PATCH', 'post', { ...EDIT, content: createContent() }, AS_OTHER),
        onPost('관리자의 남의 글 고치기', 'PATCH', 'post', EDIT, AS_ADMIN),
        onPost('회원의 공지 고치기', 'PATCH', 'notice', EDIT),
        onPost('관리자의 공지 고치기', 'PATCH', 'notice', EDIT, AS_ADMIN),
        onPost('없는 글 고치기', 'PATCH', MISSING, EDIT),
        onPost('없는 글을 틀리게 고치기', 'PATCH', MISSING, {}),
        onPost('틀린 번호의 글 고치기', 'PATCH', 'not-a-uuid', {}),
        onPost('비로그인의 고치기', 'PATCH', 'post', EDIT, NOBODY),
        onPost('다른 출처의 고치기', 'PATCH', 'post', EDIT, EVIL),
        saving('first', comment('첫 댓글', 'post', '  첫 줄\n\n둘째\t줄  ', AS_OTHER)),
        saving('second', comment('둘째 댓글', 'post', EMOJI.repeat(1000), AS_ADMIN)),
        comment('본인의 댓글', 'post'),
        comment('빈 댓글', 'post', ' \n '),
        comment('긴 댓글', 'post', EMOJI.repeat(1001)),
        comment('숫자인 댓글', 'post', 1),
        comment('없는 글의 댓글 쓰기', MISSING),
        comment('틀린 번호의 댓글 쓰기', 'not-a-uuid', ''),
        comment('비로그인의 댓글 쓰기', 'post', '댓글', NOBODY),
        comment('다른 출처의 댓글 쓰기', 'post', '댓글', EVIL),
        comment('큰 댓글', 'post', 'a'.repeat(4096)),
        onPost('댓글 목록', 'GET', 'post', undefined, {}, '/comments'),
        onPost('댓글 목록의 둘째 쪽', 'GET', 'post', undefined, NOBODY, '/comments?page=2'),
        get('내 활동', '/api/board/mine', 'owner'),
        send('차단', 'PUT', '/api/blocks/other'),
        saving('blocked', publishAs('other', '차단한 사람의 글')),
        get('차단한 뒤의 목록', '/api/board/posts', 'owner'),
        get('남이 보는 목록', '/api/board/posts', 'admin'),
        onPost('차단한 사람의 글 읽기', 'GET', 'blocked'),
        onPost('차단한 뒤의 댓글', 'GET', 'post', undefined, {}, '/comments'),
        get('차단한 뒤의 내 활동', '/api/board/mine', 'owner'),
        deleteComment('남의 댓글 지우기', 'second'),
        deleteComment('글쓴이가 남의 댓글 지우기', 'first'),
        deleteComment('본인의 댓글 지우기', 'first', AS_OTHER),
        deleteComment('지운 댓글 지우기', 'first', AS_OTHER),
        deleteComment('관리자의 댓글 지우기', COMMENT, AS_ADMIN),
        deleteComment('틀린 번호의 댓글 지우기', 'not-a-uuid'),
        deleteComment('비로그인의 댓글 지우기', 'second', NOBODY),
        deleteComment('다른 출처의 댓글 지우기', 'second', EVIL),
        onPost('남의 글 지우기', 'DELETE', 'post', undefined, AS_OTHER),
        onPost('회원의 공지 지우기', 'DELETE', 'notice'),
        onPost('비로그인의 글 지우기', 'DELETE', 'post', undefined, NOBODY),
        onPost('다른 출처의 글 지우기', 'DELETE', 'post', undefined, EVIL),
        onPost('틀린 번호의 글 지우기', 'DELETE', 'not-a-uuid'),
        onPost('댓글이 있는 글 지우기', 'DELETE', 'post'),
        onPost('지운 글 지우기', 'DELETE', 'post'),
        onPost('관리자의 글 지우기', 'DELETE', 'rich', undefined, AS_ADMIN),
        onPost('관리자의 공지 지우기', 'DELETE', 'notice', undefined, AS_ADMIN),
        get('마지막 목록', '/api/board/posts'),
    ],
}

export const boardLimitSuite: CompareSuite<string> = {
    name: 'board-limits',
    cases: [
        saving('post', publish('첫 글', {})),
        ...[2, 3, 4, 5].map((number) => publish(`글 ${number}`, { title: `글 ${number}` })),
        publish('여섯째 글', {}),
        publish('한도를 넘은 틀린 글', { content: createContent() }),
        publishAs('other', '남의 글'),
        ...Array.from({ length: 20 }, (_, index) => comment(`댓글 ${index + 1}`, 'post', `댓글 ${index + 1}`, AS_OTHER)),
        comment('스물한째 댓글', 'post', '댓글', AS_OTHER),
        comment('한도를 넘은 없는 글의 댓글', MISSING, '댓글', AS_OTHER),
        comment('남의 댓글', 'post'),
        onPost('댓글이 많은 글', 'GET', 'post'),
        get('여덟 개까지 보이는 활동', '/api/board/mine', 'owner'),
        onPost('지운 글은 세지 않는다', 'DELETE', 'post'),
        publish('지운 뒤의 글', {}),
    ],
}
