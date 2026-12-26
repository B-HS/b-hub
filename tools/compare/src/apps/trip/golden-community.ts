import { resolve } from 'node:path'
import { defineGolden } from '../../golden/types'

type Schema = {
    safeParse: (value: unknown) => { success: boolean; data?: unknown; error?: { issues: Array<{ message: string }> } }
    parse: (value: unknown) => unknown
}
type Row = { id: string; parentId: string | null; author: string; isDeleted?: boolean; isAccepted?: boolean; minute: number }

const ID = '3f1a2b6c-4d5e-4f70-8a9b-0c1d2e3f4a5b'
const MESSAGE_KEY = /^(validation|error)[.]/
const OTHER_MESSAGE = 'error.invalidInput'
const EMPTY = [undefined, null, '', '   ', 0, false, [], {}]
/** Characters that JavaScript and Rust may not both take for white space, and one that JavaScript counts twice. */
const [NEXT_LINE = '', WIDE_SPACE = '', BYTE_ORDER_MARK = '', LINE_SEPARATOR = '', EMOJI = ''] = [0x85, 0x3000, 0xfeff, 0x2028, 0x1f600].map((code) =>
    String.fromCodePoint(code),
)

const documentOf = (...content: unknown[]) => ({ type: 'doc', content })
const textOf = (text: string) => ({ type: 'text', text })
const paragraph = (...content: unknown[]) => ({ type: 'paragraph', content })
const BODY = documentOf(paragraph(textOf('본문')))

const lengths = (min: number, max: number) => [min - 1, min, max, max + 1].filter((length) => length >= 0)
const texts = (min: number, max: number) => [
    ...EMPTY,
    ...lengths(min, max).map((length) => 'a'.repeat(length)),
    ` ${'a'.repeat(max)} `,
    `${WIDE_SPACE}넓은 칸${BYTE_ORDER_MARK}`,
    `${NEXT_LINE}다음 줄`,
    EMOJI,
    ...(max > 500 ? [] : [EMOJI.repeat(Math.ceil(max / 2)), EMOJI.repeat(Math.ceil(max / 2) + 1), EMOJI.repeat(max), EMOJI.repeat(max + 1)]),
]
const ids = [undefined, null, '', ID, 'not-a-uuid', 3, ID.replaceAll('-', '')]
const vary = (value: object, field: string, values: unknown[]) => values.map((changed) => ({ ...value, [field]: changed }))

const POST = { boardKey: 'free', title: '제목', body: BODY, tripId: ID }
const POST_FIELDS = [
    ...vary(POST, 'title', texts(1, 120)),
    ...vary(POST, 'body', [
        ...EMPTY,
        documentOf(),
        documentOf(paragraph(textOf('   '))),
        { type: 'paragraph' },
        documentOf({ type: 'image', attrs: { src: '/a.png' } }),
    ]),
    ...vary(POST, 'tripId', ids),
    { ...POST, title: '', body: null, tripId: 'a' },
    { ...POST, body: null, tripId: 'a' },
]
const COMMENT = { parentId: ID, body: '댓글' }
const REPORT = { kind: 'post', targetId: ID, reason: 'spam', memo: '메모' }
const PROFILE = { name: '이름', bio: '소개', avatarUploadId: ID, bannerUploadId: ID }

const COMMUNITY_FILE = 'src/entities/trip/community/community.validate.ts'
const PROFILE_FILE = 'src/entities/trip/profile/profile.validate.ts'
const NOT_OBJECTS = [null, 3, 'a', []]

const COMMUNITY_FORMS: Record<string, unknown[]> = {
    postCreateSchema: [
        POST,
        ...POST_FIELDS,
        ...vary(POST, 'boardKey', [...EMPTY, ' free ', 'Free', 'free board', '자유', '-', 'a'.repeat(40), 'a'.repeat(41), 'A'.repeat(41)]),
        { ...POST, boardKey: '', title: '' },
        ...NOT_OBJECTS,
    ],
    postUpdateSchema: [POST, ...POST_FIELDS, { title: '제목', body: BODY }, ...NOT_OBJECTS],
    commentCreateSchema: [
        COMMENT,
        ...vary(COMMENT, 'parentId', ids),
        ...vary(COMMENT, 'body', texts(1, 2000)),
        { parentId: 'a', body: '' },
        ...NOT_OBJECTS,
    ],
    reportCreateSchema: [
        ...vary(REPORT, 'kind', ['post', 'comment', 'user', 'trip', 'Post', ...EMPTY]),
        ...vary(REPORT, 'reason', ['spam', 'harassment', 'obscenity', 'defamation', 'illegal', 'privacy', 'other', 'rude', ...EMPTY]),
        ...vary(REPORT, 'memo', texts(0, 500)),
        { ...REPORT, kind: 'a', reason: 'a' },
        ...NOT_OBJECTS,
    ],
}
const PROFILE_FORMS = [
    PROFILE,
    { name: '이름' },
    ...vary(PROFILE, 'name', texts(2, 40)),
    ...vary(PROFILE, 'bio', texts(0, 300)),
    ...['avatarUploadId', 'bannerUploadId'].flatMap((field) => vary(PROFILE, field, ids)),
    { name: '', bio: 3 },
    ...NOT_OBJECTS,
]

const readForm = (schema: unknown, value: unknown) => {
    const result = (schema as Schema).safeParse(value)
    if (result.success) return { value: result.data }
    const message = result.error?.issues[0]?.message ?? ''
    return { issue: MESSAGE_KEY.test(message) ? message : OTHER_MESSAGE }
}

const createRow = ({ id, parentId, author, isDeleted = false, isAccepted = false, minute }: Row) => ({
    id,
    postId: 'post-1',
    parentId,
    author: { id: author, name: `사용자 ${author}`, username: author === 'u3' ? null : author, image: null },
    body: `본문 ${id}`,
    isAccepted,
    deletedAt: isDeleted ? '2026-09-12T00:00:00.000Z' : null,
    createdAt: new Date(Date.UTC(2026, 8, 11, 0, minute)).toISOString(),
})
const row = (id: string, parentId: string | null, author: string, minute: number, more: Partial<Row> = {}) =>
    createRow({ id, parentId, author, minute, ...more })
const GONE = { isDeleted: true }
const [TOP, REPLY] = [row('c1', null, 'u1', 1), row('c2', 'c1', 'u2', 2)]
const COMMENT_LISTS = [
    { rows: [], blocked: [] },
    { rows: [TOP], blocked: [] },
    { rows: [row('c1', null, 'u1', 1, GONE)], blocked: [] },
    { rows: [row('c1', null, 'u1', 1, GONE), REPLY], blocked: [] },
    { rows: [row('c1', null, 'u1', 1, GONE), row('c2', 'c1', 'u2', 2, GONE), row('c3', 'c2', 'u3', 3)], blocked: [] },
    { rows: [TOP, row('c2', null, 'u2', 2)], blocked: ['u2'] },
    { rows: [row('c1', null, 'u2', 1, GONE), row('c2', 'c1', 'u3', 2)], blocked: ['u2'] },
    { rows: [row('c1', null, 'u1', 1, GONE), REPLY], blocked: ['u2'] },
    { rows: [row('c1', null, 'u1', 1, { ...GONE, isAccepted: true }), REPLY], blocked: [] },
    { rows: [row('c1', null, 'u1', 1, { isAccepted: true }), REPLY], blocked: [] },
    { rows: [TOP, row('r1', 'c1', 'u2', 2), row('c2', null, 'u1', 3), row('r2', 'c1', 'u2', 5)], blocked: [] },
    { rows: [TOP, REPLY, row('c3', 'c2', 'u3', 3)], blocked: [] },
    { rows: [TOP, REPLY, row('c3', 'c2', 'u3', 3)], blocked: ['u2'] },
    { rows: [TOP, REPLY, row('c3', 'c2', 'u3', 3)], blocked: ['u1', 'u2'] },
    { rows: [row('c1', null, 'u1', 1), row('c2', null, 'u2', 1), row('c3', null, 'u3', 1)], blocked: [] },
    { rows: [TOP, row('c2', 'gone', 'u2', 2)], blocked: [] },
]

const image = { type: 'image', attrs: { src: 'https://example.test/a.png', alt: '그림' } }
const lineBreak = { type: 'hardBreak' }
const EXCERPTS = [
    BODY,
    documentOf(paragraph(textOf('첫  줄')), paragraph(textOf('가'.repeat(400)))),
    documentOf(paragraph(textOf('a'), lineBreak, textOf('b')), paragraph(), paragraph(lineBreak), paragraph(textOf('c'))),
    documentOf(image),
    documentOf(paragraph(textOf('a')), image, { type: 'heading', attrs: { level: 2 }, content: [textOf(' b ')] }),
    documentOf({ type: 'bulletList', content: ['a', 'b'].map((text) => ({ type: 'listItem', content: [paragraph(textOf(text))] })) }),
    documentOf({ type: 'codeBlock', attrs: { language: null }, content: [textOf('const a = 1\n\tb')] }),
    documentOf({ type: 'blockquote', content: [paragraph(textOf('굵게'), { ...textOf(' 기울임'), marks: [{ type: 'italic' }] })] }),
    documentOf(paragraph(textOf(EMOJI.repeat(301)))),
    documentOf(paragraph(textOf(`${'a'.repeat(299)} b`))),
    documentOf(paragraph(textOf(`${'a'.repeat(300)} b`))),
    documentOf(paragraph(textOf(`${WIDE_SPACE}a${LINE_SEPARATOR}${NEXT_LINE}b${BYTE_ORDER_MARK}`))),
    { type: 'doc' },
]

const PAGES = ['3', '1', '0', '-1', '+2', '041', '3.0', '3.5', '1e1', ' 3 ', `${WIDE_SPACE}4`, '3.', '.5', 'a', '', '3a', 'Infinity', 'NaN', 'inf']
const RADIX_PAGES = [
    '0x2',
    '0X1f',
    '0b11',
    '0B2',
    '0o17',
    '0O8',
    '0x',
    '0x+2',
    '-0x2',
    '+0x2',
    '0x2.0',
    ' 0x2 ',
    '0x1fffffffffffff',
    '0x20000000000000',
    '0xffffffffffffffffff',
]
const LARGE_PAGES = ['99999999999', '9007199254740991', '9007199254740992', '99999999999999999999', '1e400']

export const TRIP_COMMUNITY_GOLDEN = [
    defineGolden<{ schema: string; value: unknown }>({
        name: 'community-forms',
        file: COMMUNITY_FILE,
        inputs: () => Object.entries(COMMUNITY_FORMS).flatMap(([schema, values]) => values.map((value) => ({ schema, value }))),
        call: (schemas, { schema, value }) => readForm(schemas[schema], value),
    }),
    defineGolden<unknown>({
        name: 'profile-forms',
        file: PROFILE_FILE,
        inputs: () => PROFILE_FORMS,
        call: ({ profileUpdateSchema }, value) => readForm(profileUpdateSchema, value),
    }),
    defineGolden<string>({
        name: 'pages',
        file: COMMUNITY_FILE,
        inputs: () => [...PAGES, ...RADIX_PAGES, ...LARGE_PAGES],
        call: ({ pageSchema }, page) => (pageSchema as unknown as Schema).parse(page),
    }),
    defineGolden<{ rows: ReturnType<typeof createRow>[]; blocked: string[] }>({
        name: 'comments',
        file: 'src/entities/trip/community/community.comment.ts',
        inputs: () => COMMENT_LISTS,
        call: ({ projectComments }, { rows, blocked }) => {
            const stored = rows.map((stored) => ({
                ...stored,
                createdAt: new Date(stored.createdAt),
                deletedAt: stored.deletedAt === null ? null : new Date(stored.deletedAt),
            }))
            return projectComments?.(stored, new Set(blocked))
        },
    }),
    defineGolden<unknown>({
        name: 'excerpts',
        file: 'src/shared/lib/rich-text/rich-text-document.ts',
        inputs: () => EXCERPTS,
        call: async ({ getRichTextPlainText }, body) => {
            const { truncateText } = await import(resolve(process.cwd(), 'src/shared/lib/truncate-text.ts'))
            return truncateText(getRichTextPlainText?.(body), 300)
        },
    }),
]
