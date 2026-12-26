import { resolve } from 'node:path'
import { defineGolden } from '../../golden/types'

type Functions = Record<string, (...input: unknown[]) => unknown>
type Parsed = { success: boolean; data?: Record<string, unknown>; error?: { issues: { path: PropertyKey[] }[] } }
type Schemas = Record<string, { safeParse: (body: unknown) => Parsed }>

const loadSchemas = async (file: string): Promise<Schemas> => import(resolve(process.cwd(), file))

const md5 = (seed: string) => new Bun.CryptoHasher('md5').update(seed).digest('hex')
const sha256 = (seed: string) => new Bun.CryptoHasher('sha256').update(seed).digest('hex')

const HASHED_CHARTS = [
    { md5: md5('a'), sha256: '' },
    { md5: md5('b'), sha256: sha256('b') },
    { md5: '', sha256: sha256('c') },
]
const COURSE_NAMES = ['GENOSIDE 2018 段位認定 初段', '  spaced name \n', '', '\u{e9}', 'e\u{301}', '\u{1f600}', 'a\r\nb', 'tab\tand "quotes"']

const CONSTRAINTS = [
    [],
    ['GRADE_MIRROR', 'gauge_lr2', 'LN'],
    ['CLASS', 'MIRROR', 'RANDOM'],
    ['ln', 'HCN', 'no_great', 'no_good', 'NO_SPEED', 'grade_random'],
    ['GAUGE_5KEYS', 'gauge_7k'],
    ['gauge_24KEYS'],
    ['gauge_9k', 'unknown', ''],
    ['gauge_5\u{212a}', 'hcn'],
    ['cn', 'cn'],
    [' ln'],
]

const STELLA_NAMES = [
    ...['4th st0', '5th st12', '4th st007', '4th st2147483647', '4th st2147483648', `4th st${'9'.repeat(20)}`],
    ...['4th sl3', '4th st3 ', '4th  st3', 'a\u{a0}b st3', 'a\u{85}b st3', 'a\u{feff}b st3', '4th st\u{ff13}'],
]
const DAN_COURSES: [string, string, number][] = [
    ['genoside-2018-sp', 'GENOSIDE 2018 段位認定 初段', 0],
    ['genoside-2018-sp', 'GENOSIDE 2018 段位認定 Overjoy', 21],
    ['genoside-2018-sp', 'GENOSIDE 2018 段位認定 二段', 5],
    ['genoside-2018-sp', 'GENOSIDE 2018 段位認定 ', 0],
    ['genoside-2018-sp', `GENOSIDE 2018 段位認定 ${'x'.repeat(64)}`, 0],
    ['genoside-2018-sp', `GENOSIDE 2018 段位認定 ${'x'.repeat(65)}`, 0],
    ['genoside-2018-sp', `GENOSIDE 2018 段位認定 ${'\u{1f600}'.repeat(32)}`, 0],
    ['genoside-2018-sp', `GENOSIDE 2018 段位認定 ${'\u{1f600}'.repeat(33)}`, 0],
    ['genoside-2018-sp', 'GENOSIDE 2018 DP段位認定 初段', 0],
    ['genoside-2018-dp', 'GENOSIDE 2018 DP段位認定 発狂皆伝', 20],
    ...STELLA_NAMES.map((name): [string, string, number] => ['stella-st', `Stella Skill Simulator ${name}`, 3]),
    ['stella-st', 'STELLA技能訓練 4th st3', 13],
    ['stella-sl', 'Satellite Skill Analyzer 2nd sl3', 3],
    ['stella-sl', 'Stella Skill Simulator 4th st3', 3],
    ['another-table', 'Stella Skill Simulator 4th st3', 3],
]

const DAN = { system: 'genoside2018_sp', label: '初段', rank: 1 }
/** Nothing looks at the length of these. */
const DAN_CHARTS = ['a', 'b', 'c', 'd'].map((seed) => ({ md5: `${seed}5`, sha256: `${seed}256` }))
const CLASS_STAGE = { gauge: 'Class', random: 'Off', lntype: 0 }

type Stage = typeof CLASS_STAGE & { md5: string; sha256: string }

const createStages = (change: Partial<Stage> = {}): Stage[] => DAN_CHARTS.map((chart) => ({ ...CLASS_STAGE, ...chart, ...change }))
const changeFirst = (change: Partial<Stage>) => createStages().map((stage, index) => (index === 0 ? { ...stage, ...change } : stage))

const createRun = (change: Record<string, unknown> = {}) => ({
    userId: 'user-1',
    clear: 5,
    ranked: true,
    scratchAuto: false,
    flags: [],
    rankedWithoutAssist: null,
    gauge: 6,
    courseGauge: 'LR2',
    gaugeValue: 12.5,
    stages: createStages(),
    ...change,
})
const createCourse = (change: Record<string, unknown> = {}) => ({
    dan: DAN,
    constraint: ['grade_mirror', 'gauge_lr2', 'ln'],
    charts: DAN_CHARTS,
    ...change,
})

const CUSTOM_JUDGE = { clear: 2, ranked: false, flags: ['ASSIST', 'UNKNOWN_BUILD'] }
/** Each of these fails for one reason. Two of them together tell which reason comes first. */
const FAILING_COURSES = [{ dan: null }, { charts: DAN_CHARTS.slice(1) }, { charts: DAN_CHARTS.toReversed() }]
const FAILING_RUNS = [
    { userId: null },
    { ranked: false },
    { clear: 1 },
    { gaugeValue: 0 },
    { courseGauge: null },
    { gauge: null },
    { gauge: 2 },
    { stages: changeFirst({ gauge: 'Hard' }) },
    { stages: createStages().slice(1) },
    { stages: changeFirst({ md5: '15' }) },
    { stages: changeFirst({ random: 'Random' }) },
    { stages: changeFirst({ lntype: 1 }) },
]

const createRunVerdicts = () => {
    const blocking = ['JUDGE_WIDTH', 'JUDGE_RULE', 'SCRATCH_AUTO', 'TOTAL_OVERRIDE', 'AUTOPLAY', 'GUEST']
    const changes = [
        {},
        { courseGauge: 'BEATORAJA' },
        { courseGauge: 'IIDX' },
        { gauge: 8, clear: 7 },
        { gauge: 7, stages: changeFirst({ gauge: 'ExHardClass' }) },
        { stages: createStages().map((stage) => ({ ...stage, md5: stage.md5.toUpperCase() })) },
        { flags: ['UNKNOWN_BUILD'] },
        { scratchAuto: true },
        { scratchAuto: true, clear: 3, flags: ['SCRATCH_AUTO'] },
        { flags: ['SCRATCH_AUTO'] },
        ...[0, 2, 3, 4].map((clear) => ({ clear })),
        ...[true, false, null].map((rankedWithoutAssist) => ({ ...CUSTOM_JUDGE, rankedWithoutAssist })),
        ...blocking.flatMap((flag) => [null, true].map((rankedWithoutAssist) => ({ ...CUSTOM_JUDGE, flags: ['ASSIST', flag], rankedWithoutAssist }))),
        { ranked: false, flags: ['UNKNOWN_BUILD'], rankedWithoutAssist: true },
        { ...CUSTOM_JUDGE, stages: changeFirst({ random: 'Random' }) },
        { ...CUSTOM_JUDGE, clear: 1 },
        { scratchAuto: true, stages: null },
        { gaugeValue: -1 },
        ...FAILING_RUNS,
        ...FAILING_RUNS.flatMap((first, index) => FAILING_RUNS.slice(index + 1).map((second) => ({ ...second, ...first }))),
    ]
    return changes.map((change) => ({ run: createRun(change), course: createCourse() }))
}

const createCourseVerdicts = () => [
    ...FAILING_COURSES.flatMap((course) => [{}, ...FAILING_RUNS].map((run) => ({ run: createRun(run), course: createCourse(course) }))),
    ...[['grade'], ['grade_mirror'], ['grade_random'], [], ['no_speed', 'no_good', 'gauge_5k']].flatMap((constraint) =>
        ['Off', 'Mirror', 'Random'].map((random) => ({ run: createRun({ stages: createStages({ random }) }), course: createCourse({ constraint }) })),
    ),
    ...[['ln'], ['cn'], ['hcn'], []].flatMap((constraint) =>
        [0, 1, 2, 7].map((lntype) => ({ run: createRun({ stages: createStages({ lntype }) }), course: createCourse({ constraint }) })),
    ),
    ...[createStages({ md5: '' }), createStages({ md5: '', sha256: '' })].map((stages) => ({
        run: createRun({ stages }),
        course: createCourse({ charts: DAN_CHARTS.map((chart) => ({ ...chart, md5: '' })) }),
    })),
    { run: createRun(), course: createCourse({ charts: DAN_CHARTS.map(() => ({ md5: '', sha256: '' })) }) },
]

type Verdict = { eligible: boolean; reason?: string; kind?: string; grant?: { courseGauge: string; gauge: number } }

const TABLE = {
    id: 'stella-st',
    expectedName: 'Stella',
    symbol: 'st',
    sourceName: 'Stella source',
    maker: 'maker',
    keys: 7,
    groupPosition: 2,
    pageUrl: 'https://example.test/st',
    headerUrl: 'https://example.test/st/header.json',
    allowedHost: 'example.test',
}
const TABLE_ENTRIES = [
    { md5: md5('a').toUpperCase(), title: 'First title' },
    { md5: md5('a'), title: 'Another title' },
    { md5: md5('b'), title: '\u{1f600}'.repeat(300) },
]
const TABLE_COPY = {
    entries: TABLE_ENTRIES,
    headerSha256: 'a'.repeat(64),
    dataSha256: 'b'.repeat(64),
    dataUrl: 'https://example.test/st/score.json',
    fetchedAt: 1_760_000_000_000,
}
const FULL_CHART = { md5: md5('b'), sha256: sha256('b'), title: 'Own title' }
const LIST = { md5: [md5('a')] }

/** Headers write their courses in many ways, and the game reads all of them. */
const HEADER_COURSES: unknown[] = [
    [[{ name: 'Stella Skill Simulator 4th st0', md5: [md5('a'), md5('b')], constraint: ['grade_mirror', 'gauge_lr2', 'ln'] }]],
    [{ name: 'flat', ...LIST }, [{ name: 'grouped', md5: [md5('b')] }]],
    { name: 'alone', md5: md5('a') },
    null,
    'text',
    [],
    [null, 1, 'text', {}, { name: 'no charts' }, { name: 'empty', charts: [] }],
    ['charts', 'hash', 'song'].map((name) => ({ name, [name]: [FULL_CHART] })),
    [{ name: 'aliases', charts: [], hash: [FULL_CHART], md5: [md5('c')] }],
    [{ name: 'upper case', charts: [{ md5: md5('b').toUpperCase(), sha256: sha256('b').toUpperCase() }] }],
    [{ charts: [{ md5: md5('a'), title: '' }] }, { name: '', charts: [{ md5: md5('a') }] }],
    [
        { name: 'twice', ...LIST },
        { name: 'twice', ...LIST, trophy: [{ name: 'gold', missrate: 1, scorerate: 90 }] },
    ],
    [{ name: 'more hashes', ...LIST, sha256: [sha256('a'), sha256('b')] }],
    [
        { name: 'no hash', md5: [md5('a'), ''] },
        { name: 'null hash', md5: null },
        { name: 'number', md5: 5 },
        { name: 'short', md5: ['abc'] },
    ],
    [
        { name: 'numbers', md5: ['1'.repeat(32), 12] },
        { name: 'not hexadecimal', md5: ['g'.repeat(32)] },
    ],
    ['x'.repeat(255), 'x'.repeat(256), '\u{1f600}'.repeat(255), '\u{1f600}'.repeat(256)].map((name) => ({ name, ...LIST })),
    [{ name: 'long title', charts: [{ md5: md5('a'), title: '가'.repeat(300) }] }],
    [
        { name: 1, ...LIST },
        { name: null, ...LIST },
        { name: 'wrong charts', charts: 'a', ...LIST },
        { name: 'null charts', charts: null, ...LIST },
        { name: 'wrong chart', charts: [1], ...LIST },
        { name: 'wrong title', charts: [{ md5: md5('a'), title: 1 }] },
        { name: 'wrong alias', charts: [FULL_CHART], hash: [{ md5: 1 }] },
        { name: 'wrong constraint', constraint: ['ln', 1], ...LIST },
        { name: 'wrong constraints', constraints: 'ln', ...LIST },
        { name: 'wrong trophy', trophy: [{ name: 'a', missrate: '1' }], ...LIST },
    ],
    [
        { name: 'constraints', constraints: ['HCN', 'CLASS'], ...LIST },
        { name: 'both', constraint: [], constraints: ['cn'], ...LIST },
        { name: 'cn', constraint: ['cn', 'ln'], ...LIST },
    ],
    [
        {
            name: 'trophies',
            ...LIST,
            trophy: [
                { name: 'gold', missrate: 2.5, scorerate: 90 },
                { name: '', missrate: 5, scorerate: 70 },
                { name: 'no misses', missrate: 0, scorerate: 70 },
                { name: 'all points', missrate: 5, scorerate: 100 },
                { name: 'negative', missrate: 5, scorerate: -1 },
                { missrate: 5 },
                { name: 'nothing' },
            ],
        },
        { name: 'alias', ...LIST, trophies: [{ name: 'silver', missrate: 5, scorerate: 70 }] },
    ],
    [
        { name: 'STELLA技能訓練 4th st3', ...LIST },
        { name: 'Stella Skill Simulator 4th st12', md5: [md5('b')] },
    ],
]

type Definition = {
    source: Record<string, unknown> & { pageUrl: string; fileUrl: string; retrievedAt: number; fileSha256: string }
    groups: { id: string; name: string; keys: number; position: number; courses: (Record<string, unknown> & { courseHash: string })[] }[]
}

/** Writes a definition with the names of the new hub. */
const describeDefinition = ({ source, groups }: Definition) => {
    const { pageUrl, fileUrl, retrievedAt, fileSha256, ...rest } = source
    return {
        source: { ...rest, page_url: pageUrl, file_url: fileUrl, retrieved_at: retrievedAt, file_sha256: fileSha256 },
        groups: groups.map(({ id, name, keys, position, courses }) => ({
            ...{ id, name, keys, position },
            courses: courses.map(({ courseHash, ...course }) => ({ course_hash: courseHash, ...course })),
        })),
    }
}

const COUNTS = { pgreat: 600, great: 100, good: 10, bad: 5, poor: 3, miss: 2, fast: 400, slow: 300, combobreak: 8 }
const PLAY = {
    api_version: 1,
    course_hash: 'a-course',
    player: { id: 'owner' },
    lntype: 0,
    clear: 'Normal',
    ex_score: 1300,
    max_ex_score: 1500,
    judge: COUNTS,
    max_combo: 400,
    gauge_value: 42.5,
    minbp: 12,
    charts: DAN_CHARTS.slice(2),
    trophy: 'goldmedal',
    played_at: 1_791_970_074_354,
}
const NUMBERS = ['api_version', 'lntype', 'ex_score', 'max_ex_score', 'max_combo', 'minbp', 'played_at']
const LARGEST = 2_147_483_647
const nest = (depth: number): unknown => (depth === 0 ? 'end' : { a: nest(depth - 1) })
const vary = (name: string, values: unknown[]) => values.map((value) => ({ [name]: value }))

const BODIES: Record<string, unknown>[] = [
    {},
    ...Object.keys(PLAY).flatMap((name) => vary(name, [undefined, null])),
    ...NUMBERS.flatMap((name) => vary(name, [0, -1, 1.5, '1', LARGEST, LARGEST + 1, 2 ** 53 - 1, 2 ** 53])),
    ...vary('course_hash', ['a', 'A-course 가', '', 'x'.repeat(128), 'x'.repeat(129), '\u{1f600}'.repeat(64), '\u{1f600}'.repeat(65), 1]),
    ...vary('clear', ['NoPlay', 'Failed', 'AssistEasy', 'LightAssistEasy', 'Max', 'max', '', 5]),
    ...vary('gauge_value', [0, -1.5, 100, 3.5e38, -3.5e38, 1e-50, '1']),
    ...vary('trophy', ['', 'x'.repeat(32), 'x'.repeat(33), 1]),
    ...Object.keys(COUNTS).map((name) => ({ judge: { ...COUNTS, [name]: undefined } })),
    ...['pgreat', 'epg', 'empty_poor', 'avgjudge'].flatMap((name) =>
        [-1, 1.5, null, LARGEST + 1].map((value) => ({ judge: { ...COUNTS, [name]: value } })),
    ),
    { judge: { ...COUNTS, epg: 300, lpg: 200, egr: 50, lgr: 0, ebd: 1, ems: 1, lms: 1 }, ex_score: 1050, minbp: 6 },
    { judge: { ...COUNTS, avgjudge: -12, empty_poor: 4 } },
    // The fields of an object in a list are not that object.
    { player: ['owner'] },
    { judge: Array(23).fill(0), ex_score: 0, minbp: 0 },
    { judge: [] },
    { charts: [['', '']] },
    { charts: [DAN_CHARTS[2], []] },
    { stages: [['Class', 'Off', 0]] },
    { ex_score: 0, minbp: 0 },
    { ex_score: 1299 },
    { max_ex_score: 1425 },
    { max_ex_score: 1426 },
    { minbp: 9 },
    { judge: { ...COUNTS, pgreat: LARGEST }, ex_score: 0, max_ex_score: LARGEST },
    { judge: { ...COUNTS, bad: LARGEST, miss: LARGEST }, minbp: 0 },
    { judge: { ...COUNTS, bad: 5000 }, minbp: 0 },
    ...vary('charts', [Array(64).fill(DAN_CHARTS[0]), Array(65).fill(DAN_CHARTS[0])]),
    ...[{}, { md5: 'abc' }, { md5: 'ABC' }, { md5: 'a'.repeat(33) }, { sha256: 'a'.repeat(65) }, { sha256: 'g' }, { md5: null }, 1].map((chart) => ({
        charts: [chart],
    })),
    ...vary('scratch_auto', [true, false, 'true']),
    ...[
        ['AUTO_SCRATCH'],
        ['CUSTOM_JUDGE'],
        ['AUTO_SCRATCH', 'CUSTOM_JUDGE'],
        [''],
        [1],
        null,
        Array(16).fill('A'),
        Array(17).fill('A'),
        ['x'.repeat(33)],
    ].map((assist) => ({ assist, extra: { note: 'kept', ranked_without_assist: 'sent' } })),
    ...vary('rule', ['', 'BEATORAJA', 'beatoraja', 'LR2', 'x'.repeat(20), 1]),
    ...vary('client_build_sha256', ['', 'a'.repeat(64), 'a'.repeat(65), 'A', null]),
    ...vary('client_platform', ['macos', '\u{1f600}'.repeat(40), null, 1]),
    ...['Class', 'ExClass', 'ExHardClass', 'Hazard', 'AssistEasy', 'class', null].flatMap((gauge) => [
        { gauge },
        { gauge, clear: 'LightAssistEasy', scratch_auto: true },
    ]),
    ...vary('course_gauge', ['LR2', 'BEATORAJA', 'IIDX', 'lr2', null]),
    ...vary('stages', [[CLASS_STAGE], Array(3).fill(CLASS_STAGE), Array(65).fill(CLASS_STAGE), [{ ...CLASS_STAGE, lntype: 9 }]]),
    ...vary('stages', [[{ ...CLASS_STAGE, random: 'off' }], [{}], null]),
    ...vary('extra', [{ a: 1, b: [2.5, null] }, [], null, 'text', nest(98), nest(99), nest(100)]),
]
const OTHER_BODIES = [null, [], 'text', { ...PLAY, player: null }, { ...PLAY, player: {} }, { ...PLAY, player: { id: 1 } }]
const HELPED = [{}, { assist: ['CUSTOM_JUDGE'] }, { scratch_auto: true }, { rule: 'LR2' }]

type RunInput = { body: unknown; trust: string; required: boolean }

const createRunInputs = (): RunInput[] => [
    ...[...BODIES.map((change) => ({ ...PLAY, ...change })), ...OTHER_BODIES].map((body) => ({ body, trust: 'unknown', required: false })),
    ...['trusted', 'unknown', 'untrusted'].flatMap((trust) =>
        [false, true].flatMap((required) => HELPED.map((change) => ({ body: { ...PLAY, extra: { note: 'kept' }, ...change }, trust, required }))),
    ),
]

type CourseService = { submit: (input: unknown) => Promise<{ response: unknown; scoreRow: { rankedWithoutAssist: boolean } }> }

/** Stores a run nowhere, and tells everything that the original would have stored and answered. */
const submit = async ({ createCourseService, findCourseIntegrityFailure, courseAssistGrade }: Functions, { body, trust, required }: RunInput) => {
    const { courseSubmissionSchema } = await loadSchemas('src/server/dto/course.ts')
    const { data, error } = courseSubmissionSchema?.safeParse(body) ?? {}
    if (!data) return { refused: error?.issues[0]?.path.map(String).join('.') || 'body' }
    const failure = findCourseIntegrityFailure?.(data)
    if (failure) return { failure }
    const rows: Record<string, unknown>[] = []
    const db = {
        findCourseScoreByIdempotency: async () => null,
        getCourseBest: async () => null,
        insertCourseScore: async (row: Record<string, unknown>) => void rows.push(row),
        upsertCourseBestIfBetter: async () => true,
        countBetterCourseBests: async () => 0,
    }
    const service = createCourseService?.({ newId: () => 'cs_1', db }) as CourseService
    const { response, scoreRow } = await service.submit({
        input: data,
        user: { id: 'user-1', loginId: 'owner' },
        buildTrust: trust,
        requireTrustedBuild: required,
    })
    return { row: rows[0], response, rankedWithoutAssist: scoreRow.rankedWithoutAssist, assistGrade: courseAssistGrade?.(rows[0]) }
}

/** What the original makes of courses, of the runs on them, and of the dans that they earn. */
export const RBMS_COURSE_GOLDEN = [
    defineGolden({
        name: 'course-hash',
        file: 'src/server/service/domain/course-catalog/course-hash.ts',
        inputs: () => COURSE_NAMES.flatMap((name) => [HASHED_CHARTS, HASHED_CHARTS.toReversed(), []].map((charts) => ({ name, charts }))),
        call: ({ courseHashOf }, course) => courseHashOf?.(course),
    }),
    defineGolden({
        name: 'course-constraint',
        file: 'src/server/service/domain/course-catalog/constraint-tokens.ts',
        inputs: () => CONSTRAINTS,
        call: ({ canonicalConstraints, lntypeOfConstraints }, names) => {
            const tokens = canonicalConstraints?.(names)
            return { tokens, lntype: lntypeOfConstraints?.(tokens) }
        },
    }),
    defineGolden({
        name: 'dan-of-course',
        file: 'src/server/service/domain/course-catalog/dan-of-course.ts',
        inputs: () => DAN_COURSES,
        call: ({ danOfCourse }, [group, name, index]) => danOfCourse?.(group, name, index),
    }),
    defineGolden({
        name: 'dan-eligibility',
        file: 'src/server/service/domain/dan/dan-eligibility.ts',
        inputs: () => [...createRunVerdicts(), ...createCourseVerdicts()],
        call: ({ judgeDanEligibility }, { run, course }) => {
            const { eligible, reason, kind, grant } = judgeDanEligibility?.(run, course) as Verdict
            return eligible ? { assisted: kind === 'assisted', courseGauge: grant?.courseGauge, gauge: grant?.gauge } : { reason }
        },
    }),
    defineGolden({
        name: 'table-courses',
        file: 'src/server/service/domain/course-catalog/table-courses.ts',
        inputs: () => HEADER_COURSES,
        call: ({ tableCatalog }, headerCourse) => {
            const read = tableCatalog?.({ ...TABLE_COPY, table: TABLE, headerCourse }) as { definition: Definition }
            return describeDefinition(read.definition)
        },
    }),
    defineGolden({
        name: 'bundled-courses',
        file: 'src/server/service/domain/course-catalog/bundled-courses.ts',
        inputs: () => ['data/courses/genoside-2018/courses.json'],
        call: async ({ bundledCatalog }, path) => {
            const { bundledCoursesFileSchema } = await loadSchemas('src/server/dto/course-catalog.ts')
            const file = bundledCoursesFileSchema?.safeParse(await Bun.file(resolve(process.cwd(), path)).json())
            return describeDefinition(bundledCatalog?.(file?.data) as Definition)
        },
    }),
    defineGolden({
        name: 'course-run',
        file: 'src/server/service/domain/course/course.service.ts',
        inputs: createRunInputs,
        call: submit,
    }),
]
