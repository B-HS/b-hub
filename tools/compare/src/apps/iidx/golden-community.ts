import { defineGolden } from '../../golden/types'

const FILE_ID = '3f2b8c1e-5a47-4d9e-9b3a-1c2d3e4f5a6b'
const AVATAR = `avatar/${FILE_ID}.png`
/** Spaces for JavaScript, the last of which is none for other languages, and one that only others take for a space. */
const SPACES = '\u{3000}\u{A0}\n\u{FEFF}'
const OTHER_SPACE = '\u{85}'
const EMOJI = '\u{1F3B5}'

type Schema = { safeParse: (input: unknown) => { data?: Record<string, unknown> } }
const parse = (schema: unknown, input: unknown) => (schema as Schema).safeParse(input).data

const PROFILE = { name: '닉네임', handle: 'iidx_player', bio: '', isPublic: false, avatarKey: null }
/** Leaving a field out is written as `undefined`, which JSON drops. */
const PROFILE_INPUTS: object[] = [
    PROFILE,
    { ...PROFILE, avatarKey: AVATAR, isPublic: true },
    ...Object.keys(PROFILE).flatMap((key) => [undefined, null, 1].map((value) => ({ ...PROFILE, [key]: value }))),
    { ...PROFILE, userId: FILE_ID },
    ...[
        '',
        '   ',
        SPACES,
        OTHER_SPACE,
        `${SPACES}이름${SPACES}`,
        '두  칸',
        ...[40, 41].flatMap((count) => ['가'.repeat(count), EMOJI.repeat(count), ` ${'a'.repeat(count)} `]),
    ].map((name) => ({ ...PROFILE, name })),
    ...[SPACES, '줄\n바꿈\n', ...[300, 301].flatMap((count) => ['가'.repeat(count), EMOJI.repeat(count)])].map((bio) => ({ ...PROFILE, bio })),
    ...['abc', 'a_1', '___', '012', 'a'.repeat(20), '', 'ab', 'a'.repeat(21), 'Abc', 'a-b', 'a b', '한글핸들', 'abc\n', ' abc'].map((handle) => ({
        ...PROFILE,
        handle,
    })),
    ...['../secret.png', `board/${FILE_ID}.png`, `avatar/${FILE_ID}.gif`, ''].map((avatarKey) => ({ ...PROFILE, avatarKey })),
    ...['true', 0].map((isPublic) => ({ ...PROFILE, isPublic })),
]

const DISPLAY = { versionDisplay: 'title', logoOpacity: 55 }
const DISPLAY_INPUTS: object[] = [
    DISPLAY,
    ...['logo', 'title', 'Logo', '', null, undefined].map((versionDisplay) => ({ ...DISPLAY, versionDisplay })),
    ...[0, 100, -1, 101, 256, 0.5, 1e21, '55', null, undefined].map((logoOpacity) => ({ ...DISPLAY, logoOpacity })),
    { ...DISPLAY, userId: FILE_ID },
]

const CONTENT = { type: 'doc', content: [{ type: 'paragraph' }] }
const POST = { kind: 'general', title: '제목', content: CONTENT }
const POST_INPUTS: object[] = [POST, { ...POST, kind: undefined }].flatMap((post) => [
    post,
    ...[
        '',
        '   ',
        SPACES,
        OTHER_SPACE,
        '\n제목\t',
        ...[100, 101].flatMap((count) => [` ${'a'.repeat(count)} `, EMOJI.repeat(count)]),
        1,
        null,
        undefined,
    ].map((title) => ({
        ...post,
        title,
    })),
    ...['<p>본문</p>', null, undefined, 1, [CONTENT], {}].map((content) => ({ ...post, content })),
    { ...post, authorId: 'x' },
    ...['notice', 'pinned', 1, null].map((kind) => ({ ...post, kind })),
])

const COMMENT_INPUTS: object[] = [
    ...[
        '댓글',
        '  댓글  ',
        `${SPACES}댓글${OTHER_SPACE}`,
        '',
        '  \n ',
        SPACES,
        ...[1000, 1001].flatMap((count) => ['a'.repeat(count), EMOJI.repeat(count)]),
        1,
        null,
        undefined,
    ].map((content) => ({ content })),
    { content: '댓글', postId: FILE_ID },
]

const EXCERPTS = [
    '  첫 줄\n\n둘째\t\t줄   끝  ',
    `${SPACES}앞${SPACES}뒤${OTHER_SPACE}`,
    ' \n\t ',
    '',
    ...[80, 81].flatMap((count) => ['가'.repeat(count), EMOJI.repeat(count)]),
    `${'가'.repeat(79)} 나`,
    `${'가'.repeat(80)} 나`,
]

const FILE_KEYS = [
    ...['avatar', 'board'].flatMap((purpose) => ['jpg', 'png', 'webp', 'gif'].map((extension) => `${purpose}/${FILE_ID}.${extension}`)),
    `avatar/../${FILE_ID}.png`,
    `avatar//${FILE_ID}.png`,
    `avatar/%2e%2e${FILE_ID}.png`,
    `other/${FILE_ID}.png`,
    `Board/${FILE_ID}.png`,
    ...['svg', 'avif', 'jpeg', 'PNG', 'png/', 'png\n', 'png.png', ''].map((extension) => `board/${FILE_ID}.${extension}`),
    `/board/${FILE_ID}.png`,
    `board/${FILE_ID.slice(1)}.png`,
    `board/${FILE_ID}0.png`,
    `board/${FILE_ID.toUpperCase()}.png`,
    `board/${'-'.repeat(36)}.png`,
    `board${FILE_ID}.png`,
    `board/${FILE_ID}`,
    'board',
    '',
]

const BOARD_IDS = [
    FILE_ID,
    FILE_ID.toUpperCase(),
    '00000000-0000-0000-0000-000000000000',
    'ffffffff-ffff-ffff-ffff-ffffffffffff',
    'FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF',
    ...['0', '1', '8', '9'].map((version) => `3f2b8c1e-5a47-${version}d9e-9b3a-1c2d3e4f5a6b`),
    ...['8', 'b', 'B', 'c', '7'].map((variant) => `3f2b8c1e-5a47-4d9e-${variant}b3a-1c2d3e4f5a6b`),
    FILE_ID.replaceAll('-', ''),
    `${FILE_ID}\n`,
    ` ${FILE_ID}`,
    `{${FILE_ID}}`,
    'not-a-uuid',
    '../x',
    '1',
    '',
]

const QUERIES = [
    '',
    'other=2',
    ...[
        '',
        '1',
        '2',
        '0',
        '-1',
        '+1',
        '%2B1',
        '041',
        '1.0',
        '1e3',
        'a',
        ' 1',
        '1 ',
        '１',
        '9007199254740991',
        '9007199254740992',
        '99999999999999999999',
    ].map((page) => `page=${page}`),
    'page',
    'page=2&page=0',
    'page=0&page=2',
    'Page=0',
    'page[]=3',
    'p%61ge=3',
]

const PROFILE_FILE = 'src/entities/iidx-rank/profile/profile.dto.ts'
const BOARD_FILE = 'src/entities/iidx-rank/board/board.dto.ts'

export const COMMUNITY_GOLDEN = [
    defineGolden({
        name: 'profile-input',
        file: PROFILE_FILE,
        inputs: () => PROFILE_INPUTS,
        call: ({ ProfileUpdateInputSchema }, input) => {
            const read = parse(ProfileUpdateInputSchema, input)
            return read ? [read.name, read.bio] : null
        },
    }),
    defineGolden({
        name: 'display-input',
        file: 'src/entities/iidx-rank/preferences/preferences.dto.ts',
        inputs: () => DISPLAY_INPUTS,
        call: ({ DisplayPreferencesInputSchema }, input) => parse(DisplayPreferencesInputSchema, input) !== undefined,
    }),
    defineGolden({
        name: 'post-input',
        file: BOARD_FILE,
        inputs: () => POST_INPUTS,
        call: ({ PostCreateInputSchema, PostUpdateInputSchema }, input) =>
            [PostCreateInputSchema, PostUpdateInputSchema].map((schema) => parse(schema, input)?.title ?? null),
    }),
    defineGolden({
        name: 'comment-input',
        file: BOARD_FILE,
        inputs: () => COMMENT_INPUTS,
        call: ({ CommentCreateInputSchema }, input) => parse(CommentCreateInputSchema, input)?.content ?? null,
    }),
    defineGolden({
        name: 'board-id',
        file: BOARD_FILE,
        inputs: () => BOARD_IDS,
        call: ({ BoardIdSchema }, id) => parse(BoardIdSchema, id) !== undefined,
    }),
    defineGolden({
        name: 'comment-excerpt',
        file: 'src/entities/iidx-rank/board/comment-excerpt.ts',
        inputs: () => EXCERPTS,
        call: ({ getCommentExcerpt }, content) => getCommentExcerpt?.(content),
    }),
    defineGolden({
        name: 'file-key',
        file: 'src/entities/iidx-rank/file/file.dto.ts',
        inputs: () => FILE_KEYS,
        call: ({ FileKeySchema }, key) => parse(FileKeySchema, key) !== undefined,
    }),
    defineGolden({
        name: 'page-number',
        file: 'src/shared/lib/pagination.ts',
        inputs: () => QUERIES,
        call: ({ parsePageParam }, query) => parsePageParam?.(new URLSearchParams(query).get('page')),
    }),
]
