import { resolve } from 'node:path'
import { defineGolden } from '../../golden/types'

type Checked = { ok: boolean; reason?: string; [name: string]: unknown }
type Table = { id: string; entries: { md5: string }[] }
type TableService = {
    list: () => Promise<unknown[]>
    getDetail: (id: string) => Promise<unknown>
    getStandardHeader: (id: string, origin: string) => Promise<unknown>
    getStandardDataText: (id: string) => Promise<string>
    getDataEtag: (id: string) => Promise<string>
}
type SnapshotModule = {
    createTableSnapshotService: (deps: unknown) => TableService
    searchMd5sInTables: (tables: Map<string, Table>, query: string) => string[]
}

const VALIDATE_FILE = 'src/server/service/domain/table-refresh/table-refresh.validate.ts'
const ORIGIN = 'https://rbms.example.test'
const BYTE_ORDER_MARK = '\u{feff}'
const STELLA = { expectedName: 'Stella', symbol: 'st', headerUrl: 'https://stellabms.xyz/st/header.json', allowedHost: 'stellabms.xyz' }
const HEADER = { name: 'Stella', symbol: 'st', data_url: 'score.json' }

const loadModule = async (file: string) => import(resolve(process.cwd(), 'src/server/service/domain', file))
const loadSnapshotModule = async (): Promise<SnapshotModule> => loadModule('table-snapshot/table-snapshot.service.ts')

const createMd5 = (seed: number) => (Math.imul(seed + 1, 2_654_435_761) >>> 0).toString(16).padStart(8, '0').repeat(4)
const createEntry = (seed: number, changes: Record<string, unknown> = {}) => ({
    md5: createMd5(seed),
    level: String(seed % 13),
    title: `곡 ${seed}`,
    ...changes,
})
const without = (value: Record<string, unknown>, name: string) => Object.fromEntries(Object.entries(value).filter(([key]) => key !== name))

const HEADER_TEXTS = [
    HEADER,
    ...[
        'https://stellabms.xyz/a/../b c.json?x=1#y',
        '//stellabms.xyz/x',
        '/x',
        '../x',
        '?x',
        'HTTPS://STELLABMS.XYZ:443/x',
        'https://stellabms.xyz:8443/x',
    ],
    ...[
        'http://stellabms.xyz/x',
        '//other.example/x',
        'https://stellabms.xyz.other.example/x',
        'https://www.stellabms.xyz/x',
        'data:,x',
        'https://',
        '',
    ],
]
    .map((header) => (typeof header === 'string' ? { ...HEADER, data_url: header } : header))
    .concat([
        { ...HEADER, name: 'Other' },
        { ...HEADER, name: '' },
        { ...HEADER, symbol: 'sl' },
        { ...HEADER, symbol: '' },
    ])
    .map((header) => JSON.stringify(header))
    .concat(
        [
            ...Object.keys(HEADER).flatMap((name) => [without(HEADER, name), { ...HEADER, [name]: null }, { ...HEADER, [name]: 1 }]),
            ...[[], ['2', '1'], ['1', 2], '1', null].map((level_order) => ({ ...HEADER, level_order })),
            ...['2026', 1, null].map((last_update) => ({ ...HEADER, last_update })),
            ...[[], null, 'text', { a: [1.5, 2] }].map((course) => ({ ...HEADER, course })),
            ...[null, [], [HEADER], 'text', 1, {}],
        ].map((header) => JSON.stringify(header)),
        ['', '<html></html>', `${JSON.stringify(HEADER)} x`, `${BYTE_ORDER_MARK}${JSON.stringify(HEADER)}`],
    )

const LEVEL_TEXTS = ['1', '-0', '1.0', '1.50', '1e3', '1e21', '1e-7', '12345678901234567890', 'true', 'null', '[1]', '""', '"a"', '" 1"']
const ENTRY_TEXTS = [
    ...[
        [],
        [createEntry(1), createEntry(2)],
        [createEntry(1), createEntry(1)],
        [createEntry(1), createEntry(1, { md5: createMd5(1).toUpperCase() })],
    ],
    ...['0'.repeat(31), '0'.repeat(33), 'g'.repeat(32), `${'0'.repeat(32)}\n`, '', 1, null].map((md5) => [createEntry(1, { md5 })]),
    ...['', 'AB'.repeat(32), '0'.repeat(63), null].map((sha256) => [createEntry(1, { sha256 })]),
    ...['x'.repeat(32), 'x'.repeat(33), '\u{1f600}'.repeat(16), '\u{1f600}'.repeat(17), '\u{1f600}'.repeat(32), '\u{1f600}'.repeat(33)].map(
        (level) => [createEntry(1, { level })],
    ),
    ...['title', 'artist', 'url', 'url_diff', 'name_diff'].flatMap((name) => ['값', 1, null].map((value) => [createEntry(1, { [name]: value })])),
    ...['md5', 'level', 'title'].map((name) => [without(createEntry(1), name)]),
    ...[
        ['12', '3', '0'],
        ['b', '3', 'a', '3'],
        ['10', '9', '010', '10'],
        ['1', '-1'],
        ['1', '1.5'],
        ['１', '2'],
    ].map((levels) => levels.map((level, seed) => createEntry(seed, { level }))),
    ...[null, {}, 'text', [null], [[]], [1]],
]
    .map((entries) => JSON.stringify(entries))
    .concat(
        LEVEL_TEXTS.map((level) => `[{ "md5": "${createMd5(1)}", "level": ${level} }]`),
        ['', '[', `${BYTE_ORDER_MARK}[]`],
    )

const COUNTS = [
    ...[0, 1, 499, 500].flatMap((nextCount) => [null, 1].map((previousCount) => ({ previousCount, nextCount, changed: 0 }))),
    ...[899, 900, 901, 0].map((nextCount) => ({ previousCount: 1000, nextCount, changed: 0 })),
    ...[249, 250, 251].map((changed) => ({ previousCount: 1000, nextCount: 1000, changed })),
    ...[
        { previousCount: 7, nextCount: 6, changed: 1 },
        { previousCount: 7, nextCount: 7, changed: 2 },
        { previousCount: 0, nextCount: 1, changed: 1 },
    ],
]

const COPY_ENTRIES = Array.from({ length: 30 }, (_, seed) =>
    createEntry(seed, { artist: 'A/B', url: `https://a.example.test/${seed}?a=1&b=<2>`, more: { b: 1.5, a: null }, comment: '줄\n바꿈' }),
)
const COURSE = [
    [
        {
            name: 'Stella Skill Simulator st0',
            charts: [{ md5: createMd5(1) }],
            constraint: ['grade_mirror'],
            trophy: [{ missrate: 5, scorerate: 60.5 }],
        },
    ],
]
const INSTANT = Date.UTC(2026, 9, 24, 15, 1, 2)
const COPIES = [
    { header: JSON.stringify({ ...HEADER, course: COURSE }), data: JSON.stringify(COPY_ENTRIES) },
    { header: `${BYTE_ORDER_MARK}${JSON.stringify(HEADER)}`, data: `${BYTE_ORDER_MARK}${JSON.stringify(COPY_ENTRIES, null, 1)}\n` },
    { header: JSON.stringify({ ...HEADER, level_order: ['3', '1', '99', '1'], course: null }), data: JSON.stringify(COPY_ENTRIES.toReversed()) },
    { header: '{"name":"Other","symbol":"","data_url":"x","course":{"b":1.0,"2":-0,"1":[1e3,0.10]}}', data: '[]' },
    { header: JSON.stringify(HEADER), data: '[{}]' },
]

const describe = async (service: TableService, id: string) => {
    const summary = (await service.list()).find((table) => (table as { id: string }).id === id)
    if (!summary) return null
    return {
        summary,
        detail: await service.getDetail(id),
        // As text, because the order of the names and the form of the numbers count.
        header: JSON.stringify(await service.getStandardHeader(id, ORIGIN)),
        data: await service.getStandardDataText(id),
        etag: await service.getDataEtag(id),
    }
}
const createService = async (tables: Table[]) => {
    const { createTableSnapshotService } = await loadSnapshotModule()
    return createTableSnapshotService({ loadTables: async () => new Map(tables.map((table) => [table.id, table])), db: {} })
}
const createHash = (text: string) => new Bun.CryptoHasher('sha256').update(text).digest('hex')

const BLOCKED_PATHS = [
    ...[
        'IIDX20 ~Tricoro~ - A/A [SPA].bme',
        'x/B [SPN].bms',
        'x/b [SPN].bms',
        'x/a10.bms',
        'x/a9.bms',
        'x/a09.bms',
        'x/A9.bms',
        'x/a.bmson',
        'x.y/z',
        'a.',
        '.bms',
    ],
    ...[
        '曲/雪月花 [ANOTHER].bme',
        '曲/せつげつか.bme',
        '曲/セツゲツカ.bme',
        '曲/ｾﾂｹﾞﾂｶ.bme',
        '한글/가.bms',
        '한글/나.bms',
        'é/e.bms',
        'e/é.bms',
        'E/e.bms',
        'e/e.bms',
    ],
    ...[
        '~a/1.bms',
        '-a/1.bms',
        '_a/1.bms',
        '(a)/1.bms',
        '[a]/1.bms',
        '†a/1.bms',
        '★a/1.bms',
        '☆a/1.bms',
        '♥a/1.bms',
        '#a/1.bms',
        'a b/1.bms',
        'a-b/1.bms',
        'ab/1.bms',
    ],
    ...[
        'a/1.2.3.bms',
        'a/v1.0 [DPA].bme',
        'ａ/１０.bms',
        'ａ/９.bms',
        'æ/1.bms',
        'ß/1.bms',
        'ø/1.bms',
        'a/100000000000000000000.bms',
        'a/99999999999999999999.bms',
    ],
    ...[
        'A/A.bms',
        'a/A.bms',
        'a/٣.bms',
        'a/²',
        'a/½.x',
        "it's/1.bms",
        'its/1.bms',
        'ア/1.bms',
        'ァ/1.bms',
        'ー/1.bms',
        'か/1.bms',
        'が/1.bms',
        'カ/1.bms',
    ],
]
const BLOCKED_SOURCES = ['iidx-9-style', 'iidx-10-style', 'iidx-18-resort-anthem', 'iidx-18', 'iidx-018', 'iidx18', 'a', 'a-b', 'ab', '2', '10']
/** The first ones are also among the charts that have a folder of their own. */
const LISTED_MD5S = ['8c32cc79d4e5d238b1d41513dab395b8', '119e0ce1fec233b8d5c9bdea8265780c', '191d6d1801e63487c27d8a9b9ed7761d']

const SEARCHES = ['', '  ', 'a', 'BORN', 'ｂｏｒｎ', ' born [29another] ', '雪', 'ﾀｶ', 'タカ', 'Σ', 'ß', '없는 곡', '%', 'ninja action team']

const COURSE_INPUT = {
    course_hash: 'c1',
    name: '단위',
    lntype: 1,
    charts: [{ md5: createMd5(1) }],
    constraint: ['grade'],
    trophy: [{ name: 'gold', scorerate: 80.5 }],
}
const INPUT = {
    id: 'mine',
    name: '내 표',
    url: 'https://a.example.test',
    folders: [{ name: '1', charts: [{ md5: createMd5(1), sha256: 'ab'.repeat(32) }] }],
}
const nest = (depth: number): unknown => (depth <= 1 ? 1 : { a: nest(depth - 1) })
const INPUTS = [
    INPUT,
    { id: 'a' },
    ...['', 'a'.repeat(64), 'a'.repeat(65), 1, null].map((id) => ({ id })),
    ...['', '가'.repeat(255), '가'.repeat(256), '\u{1f600}'.repeat(255), 1, null].map((name) => ({ id: 'a', name })),
    ...['', 'u'.repeat(512), 'u'.repeat(513), 1, null].map((url) => ({ id: 'a', url })),
    ...[[], null, 1, {}, [null], [1], [{}], [{ name: 'a'.repeat(256) }], [{ name: null }], [{ charts: null }]].map((folders) => ({
        id: 'a',
        folders,
    })),
    ...[
        {},
        { md5: 'A' },
        { md5: 'a' },
        { md5: 'a'.repeat(33) },
        { sha256: 'a'.repeat(64) },
        { sha256: 'a'.repeat(65) },
        { sha256: 'z' },
        { sha256: null },
        1,
    ].map((chart) => ({ id: 'a', folders: [{ charts: [chart] }] })),
    ...[1, 2, 10, 11].flatMap((count) =>
        [61, 62, 63].map((length) => ({ id: 'a'.repeat(length), folders: Array.from({ length: count }, () => ({})) })),
    ),
    { id: '\u{1f600}'.repeat(31), folders: [{}] },
    ...[COURSE_INPUT, {}, 1, null, { course_hash: '' }, { course_hash: 'c'.repeat(128) }, { course_hash: 'c'.repeat(129) }].map((course) => ({
        ...{ id: 'a', courses: [course] },
    })),
    ...[
        { name: 'a'.repeat(256) },
        { lntype: 1.5 },
        { lntype: 2 ** 31 },
        { lntype: -(2 ** 31) },
        { charts: [{ md5: 'x' }] },
        { constraint: [1] },
        { trophy: [{}] },
        { trophy: [{ name: 'a', scorerate: '1' }] },
        { extra: null },
        { extra: { a: [1.5] } },
    ].map((change) => ({ id: 'a', courses: [{ ...COURSE_INPUT, ...change }] })),
    ...[{}, { a: { b: [1.5, null] } }, null, [], 1, nest(100), nest(101), { ['k'.repeat(65_535)]: 1 }, { ['k'.repeat(65_536)]: 1 }].map((extra) => ({
        id: 'a',
        extra,
    })),
    ...[1, 2, 0, 1.5, '1', null].map((api_version) => ({ id: 'a', api_version })),
    ...[{}, null, [], 'text', 1],
]

/** Long inputs are described instead of written down. */
const isShort = (input: unknown) => JSON.stringify(input).length < 2000

/** How the difficulty tables are read, checked, and handed on. */
export const RBMS_TABLE_GOLDEN = [
    defineGolden({
        name: 'table-header',
        file: VALIDATE_FILE,
        inputs: () => HEADER_TEXTS,
        call: ({ parseJsonBytes, validateRemoteHeader }, text) => {
            const parsed = parseJsonBytes?.(new TextEncoder().encode(text)) as Checked
            const checked = parsed.ok ? (validateRemoteHeader?.(STELLA, parsed.value) as Checked) : parsed
            return checked.ok ? { dataUrl: checked.dataUrl } : checked.reason
        },
    }),
    defineGolden({
        name: 'table-entries',
        file: VALIDATE_FILE,
        inputs: () => ENTRY_TEXTS,
        call: ({ parseJsonBytes, validateRemoteEntries, deriveLevelOrder }, text) => {
            const parsed = parseJsonBytes?.(new TextEncoder().encode(text)) as Checked
            const checked = parsed.ok ? (validateRemoteEntries?.(parsed.value) as Checked) : parsed
            return checked.ok ? { entries: checked.entries, levels: deriveLevelOrder?.({}, checked.entries) } : checked.reason
        },
    }),
    defineGolden({
        name: 'table-change',
        file: VALIDATE_FILE,
        inputs: () => COUNTS.flatMap((count) => [false, true].map((allowLargeChange) => ({ ...count, allowLargeChange }))),
        call: ({ judgeChange }, { previousCount, nextCount, changed, allowLargeChange }) => {
            const diff = previousCount === null ? null : { added: 0, removed: 0, releveled: changed }
            return (judgeChange?.({ previousCount, nextCount, diff, allowLargeChange }) as Checked).reason
        },
    }),
    defineGolden({
        name: 'table-copy',
        file: 'src/server/compose/table-snapshot.ts',
        inputs: () => COPIES.map((copy, index) => ({ ...copy, fetchedAt: INSTANT + index, checkedAt: INSTANT + 86_400_000 })),
        call: async ({ createRemoteSnapshotCache }, { header, data, fetchedAt, checkedAt }) => {
            const hashes = { headerSha256: createHash(header), dataSha256: createHash(data) }
            const version = { tableId: 'stella-st', ...hashes, fetchedAt, checkedAt, lastOutcome: 'saved' }
            const [headerBytes, dataBytes] = [header, data].map((text) => new TextEncoder().encode(text))
            const row = { ...version, headerUrl: STELLA.headerUrl, dataUrl: 'x', headerBytes, dataBytes, entryCount: 0, levelCount: 0 }
            const cache = createRemoteSnapshotCache?.({ listVersions: async () => [version], loadSnapshot: async () => row }) as {
                load: () => Promise<Table[]>
            }
            return describe(await createService(await cache.load()), 'stella-st')
        },
    }),
    defineGolden({
        name: 'blocked-table',
        file: 'src/server/service/domain/table-snapshot/blocked-table.ts',
        inputs: () => [
            { lastAddedAt: 0, charts: [] },
            {
                lastAddedAt: INSTANT,
                charts: [
                    ...BLOCKED_PATHS.map((path) => ({ sourceId: 'iidx-9-style', path })),
                    ...BLOCKED_SOURCES.toReversed().map((sourceId) => ({ sourceId, path: 'x/a.bms' })),
                ].map((chart, seed) => ({ ...chart, md5: LISTED_MD5S[seed] ?? createMd5(seed), sourceLabel: `묶음 ${chart.sourceId}` })),
            },
        ],
        call: async ({ toBlockedTable }, { lastAddedAt, charts }) => {
            const table = toBlockedTable?.(charts, { charts: charts.length, lastAddedAt }) as Table | null
            return table && describe(await createService([table]), table.id)
        },
    }),
    defineGolden({
        name: 'bundled-table',
        file: 'src/server/service/domain/table-snapshot/table-snapshot.data.ts',
        inputs: () => ['insane1'],
        call: async ({ getSnapshotTables }, id) => {
            const described = await describe(await createService([...(getSnapshotTables?.() as Map<string, Table>).values()]), id)
            if (!described) return null
            const { summary, detail, header, data, etag } = described
            return { summary, detail: createHash(JSON.stringify(detail)), header, data: createHash(data), etag }
        },
    }),
    defineGolden({
        name: 'table-search',
        file: 'src/server/service/domain/table-snapshot/table-snapshot.data.ts',
        inputs: () => SEARCHES,
        call: async ({ getSnapshotTables }, query) =>
            (await loadSnapshotModule()).searchMd5sInTables(getSnapshotTables?.() as Map<string, Table>, query),
    }),
    defineGolden({
        name: 'table-input',
        file: 'src/server/dto/table.ts',
        inputs: () => INPUTS.filter(isShort),
        call: (exports, body) => {
            const { tableUpsertSchema } = exports as unknown as {
                tableUpsertSchema: { safeParse: (body: unknown) => { data?: unknown; error?: { issues: { path: PropertyKey[] }[] } } }
            }
            const { data, error } = tableUpsertSchema.safeParse(body)
            return error ? error.issues[0]?.path.map(String).join('.') || 'body' : { data }
        },
    }),
]
