import { defineGolden } from '../../golden/types'

type Parsed = { data?: unknown; error?: { issues: { path: PropertyKey[] }[] } }
type Schema = { safeParse: (body: unknown) => Parsed }
/** The lists in a body can be written down with one entry that is repeated, because the longest ones have thousands. */
type Body = { schema: string; body: unknown; times?: number }
type Text = { title: string; artist: string }
type Described = { input: { sha256: string } & Text; chart?: { sha256: string } & Text; table?: Text }

const MD5 = '0123456789abcdef'.repeat(2)
const SHA256 = MD5.repeat(2)
const FACE = String.fromCodePoint(0x1f600)
const NO_BREAK_SPACE = String.fromCharCode(0xa0)
const NULL_CHARACTER = String.fromCharCode(0)
const DELETE_CHARACTER = String.fromCharCode(0x7f)
/** JavaScript does not take this for white space. */
const NEXT_LINE = String.fromCharCode(0x85)
/** What a browser may send for one letter with an accent, and for a letter and the accent that follows it. */
const [COMPOSED, DECOMPOSED] = [String.fromCharCode(0xe9), 'e' + String.fromCharCode(0x301)]

/** Texts that a single line of so many units accepts, changes or refuses. */
const createLines = (max: number) => [
    ...['', '   ', ' a ', NO_BREAK_SPACE + 'a' + NO_BREAK_SPACE, '연습 12단', DECOMPOSED, COMPOSED, 'a\nb', '\na\n', 'a\tb', '\ta'],
    ...['a' + NULL_CHARACTER, NULL_CHARACTER + 'a', 'a' + DELETE_CHARACTER, NEXT_LINE + 'a'],
    ...['a'.repeat(max), 'a'.repeat(max + 1), ' ' + 'a'.repeat(max) + ' ', '가'.repeat(max)],
    ...[DECOMPOSED.repeat(max), FACE.repeat(max / 2), FACE.repeat(max / 2) + 'aa'],
    ...[null, 1, true, [], {}],
]
const HASHES = [MD5, MD5.toUpperCase(), ' ' + MD5 + '\n', MD5.slice(1), MD5 + '0', 'g' + MD5.slice(1), SHA256, '', null, 1]
const LONG_HASHES = [SHA256, SHA256.toUpperCase(), ' ' + SHA256 + ' ', SHA256.slice(1), MD5, '', '  ', 'x', null, 1]
const FREE_TEXTS = ['', ' a ', 'a\nb', 'x'.repeat(5000), null, 1]
const FOLDER_IDS = [
    ...['uf_' + 'a'.repeat(30), 'uf_' + 'A'.repeat(30), 'uf_' + 'a'.repeat(29), 'uf_' + 'a'.repeat(31), 'xx_' + 'a'.repeat(30)],
    ...['../x', '', 'uf_' + 'a'.repeat(30) + '\n', null, 1],
]

const bodiesOf = (schema: string, bodies: unknown[]): Body[] => bodies.map((body) => ({ schema, body }))
const listsOf = (schema: string, body: Record<string, unknown[]>, counts: number[]): Body[] => counts.map((times) => ({ schema, body, times }))
const repeat = (body: unknown, times: number) =>
    Object.fromEntries(Object.entries(body as Record<string, unknown[]>).map(([name, [entry]]) => [name, Array.from({ length: times }, () => entry)]))
const itemsWith = (field: string, values: unknown[]) => values.map((value) => ({ items: [{ md5: MD5 }, { md5: MD5, [field]: value }] }))
const NO_OBJECTS = [null, [], 1, 'a', {}]

const BODIES: Body[] = [
    ...bodiesOf('folderCreateSchema', [
        ...NO_OBJECTS,
        ...createLines(64).map((name) => ({ name })),
        ...createLines(255).map((description) => ({ name: 'a', description })),
        { name: 'a', more: 1 },
    ]),
    ...bodiesOf('folderUpdateSchema', [
        ...NO_OBJECTS,
        ...createLines(64).map((name) => ({ name })),
        ...createLines(255).map((description) => ({ description })),
        { name: 'a', description: 'b' },
        { more: 1 },
    ]),
    ...bodiesOf('folderOrderSchema', [
        ...NO_OBJECTS,
        ...FOLDER_IDS.map((id) => ({ folder_ids: [FOLDER_IDS[0], id] })),
        ...[[], null, 'a'].map((folder_ids) => ({ folder_ids })),
    ]),
    ...listsOf('folderOrderSchema', { folder_ids: [FOLDER_IDS[0]] }, [50, 51]),
    ...bodiesOf('folderItemsAddSchema', [
        ...NO_OBJECTS,
        ...[[], null, 'a', [null], [[]], [[MD5]], [{}]].map((items) => ({ items })),
        ...itemsWith('md5', HASHES),
        ...itemsWith('sha256', LONG_HASHES),
        ...itemsWith('title', FREE_TEXTS),
        ...itemsWith('artist', FREE_TEXTS),
        ...itemsWith('note', createLines(100)),
        ...itemsWith('download_url', [null, 'a']),
    ]),
    ...listsOf('folderItemsAddSchema', { items: [{ md5: MD5 }] }, [500, 501]),
    ...bodiesOf('folderItemsRemoveSchema', [
        ...NO_OBJECTS,
        ...HASHES.map((md5) => ({ md5s: [MD5, md5] })),
        ...[[], null, 'a'].map((md5s) => ({ md5s })),
    ]),
    ...listsOf('folderItemsRemoveSchema', { md5s: [MD5] }, [2000, 2001]),
    ...bodiesOf('folderItemsReplaceSchema', [
        ...NO_OBJECTS,
        ...[[], null, [{}]].map((items) => ({ items })),
        ...itemsWith('note', ['a', 'a\nb']),
        ...[0, 1, -1, 1.5, 1_760_000_000_000, 2 ** 53, null, '1'].map((base_updated_at) => ({ items: [], base_updated_at })),
        ...createLines(64).map((name) => ({ items: [], name })),
        ...createLines(255).map((description) => ({ items: [], description })),
    ]),
    ...listsOf('folderItemsReplaceSchema', { items: [{ md5: MD5 }] }, [2000, 2001]),
]

const NAMED = { title: '제목', artist: '작곡가' }
const NAMELESS = { title: '', artist: '' }
const CHARTS = [undefined, { sha256: SHA256, ...NAMED }, { sha256: SHA256, title: '', artist: '친 곡' }, { sha256: '', ...NAMELESS }]
const TABLES = [undefined, { title: '표의 제목', artist: '표의 작곡가' }, { title: '표의 제목', artist: '' }]
const INPUTS = [
    { sha256: '', title: '보낸 제목', artist: '보낸 작곡가' },
    { sha256: MD5.repeat(2), title: '  a' + NULL_CHARACTER + 'b\nc  ', artist: '가'.repeat(300) },
    { sha256: '', title: FACE.repeat(201), artist: DELETE_CHARACTER + ' ' + DELETE_CHARACTER },
    { sha256: '', title: 'a'.repeat(199) + '  b', artist: NEXT_LINE + 'a' + NEXT_LINE },
]

/** The rules about what folders contain. */
export const RBMS_FOLDER_GOLDEN = [
    defineGolden<Body>({
        name: 'folder-input',
        file: 'src/server/dto/folder.ts',
        inputs: () => BODIES,
        call: (exports, { schema, body, times }) => {
            const { data, error } = (exports as unknown as Record<string, Schema>)[schema]?.safeParse(times ? repeat(body, times) : body) ?? {}
            if (error) return { field: error.issues[0]?.path.map(String).join('.') || 'body' }
            return times ? {} : { data }
        },
    }),
    defineGolden<Described>({
        name: 'folder-text',
        file: 'src/server/service/domain/folder/folder.service.ts',
        inputs: () => INPUTS.flatMap((input) => CHARTS.flatMap((chart) => TABLES.map((table) => ({ input, chart, table })))),
        call: ({ resolveItemText }, { input, chart, table }) => resolveItemText?.({ input, chart, tableText: table ?? null }),
    }),
    defineGolden<{ now: number; previous: number }>({
        name: 'folder-time',
        file: 'src/server/service/domain/folder/folder.service.ts',
        inputs: () => [0, 99, 100, 101].map((previous) => ({ now: 100, previous })),
        call: ({ nextStamp }, { now, previous }) => nextStamp?.(now, previous),
    }),
]
