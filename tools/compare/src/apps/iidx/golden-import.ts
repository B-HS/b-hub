import { defineGolden } from '../../golden/types'

const createChartId = (index: number) => `chart-${index.toString(16).padStart(32, '0')}`

const FIRST_ID = createChartId(1)
const SECOND_ID = createChartId(2)
const UNKNOWN_ID = createChartId(3)
const RECORDED_AT = '2026-10-01T00:00:00.000Z'
const OBSERVED_AT = '2026-10-07T00:00:00.000Z'
const BEFORE_RECORDED_AT = '2026-09-30T00:00:00.000Z'
const UNMATCHED_LIMIT = 200

const CHART = {
    chartId: FIRST_ID,
    title: '冥',
    difficulty: 'A',
    level: 12,
    lamp: 'HARD',
    scoreGrade: 'AA' as string | null,
    exScore: 3000 as number | null,
    missCount: 12 as number | null,
}
type Chart = typeof CHART
const createChart = (overrides: Partial<Chart> = {}): Chart => ({ ...CHART, ...overrides })
const NO_DETAILS = { scoreGrade: null, exScore: null, missCount: null }
const SECOND = createChart({ chartId: SECOND_ID, title: 'quasar', difficulty: 'H' })

const createKnown = (id = FIRST_ID, title = '冥', difficulty = 'A') => ({ id, title, difficulty })
const CATALOG = [createKnown(), createKnown(SECOND_ID, 'quasar', 'H')]
const createCurrent = (overrides: Partial<Chart> = {}, updatedAt = RECORDED_AT) => {
    const { chartId, lamp, scoreGrade, exScore, missCount } = createChart(overrides)
    return { chartId, lamp, scoreGrade, exScore, missCount, updatedAt }
}

type PlanCase = {
    name: string
    current: ReturnType<typeof createCurrent>[]
    catalog: ReturnType<typeof createKnown>[]
    charts: Chart[]
    observedAt: string
}
const createPlanCase = (name: string, charts: Chart[], rest: Partial<PlanCase> = {}): PlanCase => ({
    name,
    current: [],
    catalog: CATALOG,
    charts,
    observedAt: OBSERVED_AT,
    ...rest,
})

/** How the table writes a title, and how the game does. */
const TITLE_PAIRS: [string, string][] = [
    ['表裏一体!?怪盗いいんちょの悩み♥', '表裏一体!?怪盗いいんちょの悩み'],
    ['キャトられ♥恋はモ～モク', 'キャトられ恋はモ~モク'],
    ['旋律のドグマ～Misérables～', '旋律のドグマ~Miserables~'],
    ['Timepiece phase II(CN Ver.)', 'Timepiece phase II (CN Ver.)'],
    ["We're so Happy(P*Light Remix) IIDX ver.", "We're so Happy (P*Light Remix) IIDX ver."],
    ['焱影', '火影'],
]
const HEART = TITLE_PAIRS[0]?.[0] ?? ''
const NO_HEART = TITLE_PAIRS[0]?.[1] ?? ''
const createMany = (count: number, title: (index: number) => string) =>
    Array.from({ length: count }, (_, index) => createChart({ chartId: createChartId(index + 10), title: title(index) }))

/** The cases of the tests of the original, and some between them. */
const PLAN_CASES: PlanCase[] = [
    createPlanCase('기록이 없는 곡', [createChart()]),
    createPlanCase('네 값이 모두 같다', [createChart()], { current: [createCurrent()] }),
    ...[{ lamp: 'EASY' }, { scoreGrade: 'AAA' }, { exScore: 3001 }, { missCount: 3 }].map((change) =>
        createPlanCase(`${Object.keys(change)} 만 다르다`, [createChart(change)], { current: [createCurrent()] }),
    ),
    createPlanCase('값이 없는 항목은 지금 값을 지킨다', [createChart(NO_DETAILS)], { current: [createCurrent()] }),
    createPlanCase('값이 없는 항목과 다른 램프', [createChart({ ...NO_DETAILS, lamp: 'EX_HARD' })], { current: [createCurrent()] }),
    createPlanCase('0 은 값이 있는 것이다', [createChart({ exScore: 0, missCount: 0 })], { current: [createCurrent()] }),
    createPlanCase('값이 없던 기록', [createChart()], { current: [createCurrent(NO_DETAILS)] }),
    createPlanCase('이전 램프', [createChart(), { ...SECOND, lamp: 'EASY' }], { current: [createCurrent({ lamp: 'CLEAR' })] }),
    createPlanCase('NO_PLAY 이던 기록', [createChart()], { current: [createCurrent({ ...NO_DETAILS, lamp: 'NO_PLAY' })] }),
    ...[BEFORE_RECORDED_AT, '2026-09-30T23:59:59.999Z', RECORDED_AT, '2026-10-01T00:00:00.001Z'].map((observedAt) =>
        createPlanCase(`${observedAt} 에 수집한 것`, [createChart({ lamp: 'EASY' })], { current: [createCurrent()], observedAt }),
    ),
    createPlanCase('NO_PLAY 는 지우지 않는다', [createChart({ ...NO_DETAILS, lamp: 'NO_PLAY' })], { current: [createCurrent()] }),
    createPlanCase('마지막이 NO_PLAY 인 같은 곡', [createChart(), createChart({ lamp: 'NO_PLAY' })]),
    createPlanCase('다른 레벨', [createChart({ level: 11 }), createChart({ chartId: UNKNOWN_ID, level: 10 })]),
    createPlanCase('목록에 없는 곡', [createChart({ chartId: UNKNOWN_ID, title: '없는 곡', difficulty: 'L' })]),
    createPlanCase('같은 id 가 겹친다', [createChart(), SECOND, createChart({ lamp: 'FULL_COMBO', exScore: 3100 })]),
    createPlanCase('없는 곡의 같은 id 가 겹친다', [
        createChart({ chartId: UNKNOWN_ID, title: '없는 곡' }),
        createChart({ chartId: createChartId(4), title: '다른 곡' }),
        createChart({ chartId: UNKNOWN_ID, title: '마지막 이름', difficulty: 'L' }),
    ]),
    createPlanCase(
        '미일치가 최대 건수를 넘는다',
        createMany(UNMATCHED_LIMIT + 1, (index) => `없는 곡 ${index}`),
    ),
    createPlanCase('id 가 맞으면 곡명을 보지 않는다', [createChart({ title: 'quasar', difficulty: 'H' })]),
    ...TITLE_PAIRS.flatMap(([known, imported]) =>
        [known, imported].map((title) =>
            createPlanCase(`${title} 는 ${known}`, [createChart({ chartId: UNKNOWN_ID, title })], { catalog: [createKnown(FIRST_ID, known)] }),
        ),
    ),
    createPlanCase('같은 이름의 다른 패턴', [createChart({ chartId: UNKNOWN_ID, difficulty: 'L' })]),
    createPlanCase('맞춤 키가 같은 곡이 둘이다', [createChart({ chartId: UNKNOWN_ID, title: NO_HEART })], {
        catalog: [createKnown(FIRST_ID, HEART), createKnown(SECOND_ID, NO_HEART)],
    }),
    createPlanCase('맞춤 키가 같은 곡이 셋이다', [createChart({ chartId: UNKNOWN_ID, title: NO_HEART })], {
        catalog: [createKnown(FIRST_ID, HEART), createKnown(SECOND_ID, NO_HEART), createKnown(createChartId(4), `${NO_HEART} `)],
    }),
    createPlanCase('다른 id 둘이 같은 곡이다', [
        createChart({ chartId: createChartId(0x400), lamp: 'EASY' }),
        SECOND,
        createChart({ chartId: createChartId(0x401), lamp: 'FULL_COMBO' }),
    ]),
    createPlanCase('가나의 탁점', [createChart({ chartId: UNKNOWN_ID, title: '旋律のトクマ~Miserables~' })], {
        catalog: [createKnown(FIRST_ID, '旋律のドグマ~Miserables~')],
    }),
    createPlanCase('빈 가져오기', []),
]

const PLAYER = { djName: '-TEST-', iidxId: '1234-5678', danRank: '十段', djPoint: 1234.56, playCountSp: 432, playCountDp: 123 }
const RADAR = { NOTES: 128.45, CHORD: 131.22, PEAK: 118.9, CHARGE: 142, SCRATCH: 136.75, 'SOF-LAN': 124.1 }
const SENT_CHART = { ...CHART, chartId: 'chart-6d4d8c5dd256f3870c3527063b541f01' }
const INPUT = {
    version: 2,
    kind: 'iidx-rank-import',
    generatedAt: '2026-10-07T10:05:00.000Z',
    gameVersion: 34,
    style: 0,
    player: PLAYER,
    notesRadar: RADAR,
    charts: [SENT_CHART],
}
const TOO_LARGE = Number.MAX_SAFE_INTEGER + 1

const INSTANTS = [
    '2026-10-07T10:05:00Z',
    '2026-10-07T10:05:00.1Z',
    '2026-10-07T10:05:00.123456789Z',
    '2026-10-07T10:05Z',
    '2026-10-07T10:05:00',
    '2026-10-07T10:05:00+00:00',
    '2026-10-07T10:05:00z',
    '2026-10-07t10:05:00Z',
    '2026-10-07 10:05:00',
    '2026-10-07 10:05:00Z',
    '2026-10-07T24:00:00Z',
    '2026-10-07T23:59:60Z',
    '2026-10-07T10:05:00.Z',
    '2026-10-07T10:05:00Z\n',
    '2026-02-29T00:00:00Z',
    '2028-02-29T00:00:00Z',
    '1900-02-29T00:00:00Z',
    '2000-02-29T00:00:00Z',
    '0000-02-29T00:00:00Z',
    '9999-12-31T23:59:59.999Z',
    '10000-01-01T00:00:00Z',
    '2026-04-31T00:00:00Z',
    '2026-13-01T00:00:00Z',
    '',
]

const withChart = (name: string, chart: object) => ({ name: `곡: ${name}`, body: { ...INPUT, charts: [{ ...SENT_CHART, ...chart }] } })
const withPlayer = (name: string, player: object) => ({ name: `플레이어: ${name}`, body: { ...INPUT, player: { ...PLAYER, ...player } } })
const withRadar = (name: string, radar: object) => ({ name: `노트레이더: ${name}`, body: { ...INPUT, notesRadar: { ...RADAR, ...radar } } })
const withInput = (name: string, input: object) => ({ name, body: { ...INPUT, ...input } })

/** Leaving a field out is written as `undefined`, which JSON drops. */
const INPUT_CASES: { name: string; body: object }[] = [
    { name: '계약의 예시', body: INPUT },
    withInput('플레이어와 노트레이더가 없다', { player: null, notesRadar: null, charts: [] }),
    ...Object.keys(INPUT).map((key) => withInput(`${key} 가 빠졌다`, { [key]: undefined })),
    ...['version', 'kind', 'generatedAt', 'gameVersion', 'style', 'charts'].map((key) => withInput(`${key} 가 null 이다`, { [key]: null })),
    ...[1, 3, '2', 2.5].map((version) => withInput(`version ${JSON.stringify(version)}`, { version })),
    withInput('다른 kind', { kind: 'iidx-rank-export' }),
    ...[1, 2, -1, 0.5].map((style) => withInput(`style ${style}`, { style })),
    ...[0, -1, 1.5, '34', Number.MAX_SAFE_INTEGER, TOO_LARGE].map((gameVersion) =>
        withInput(`gameVersion ${JSON.stringify(gameVersion)}`, { gameVersion }),
    ),
    ...INSTANTS.map((generatedAt) => withInput(`generatedAt ${JSON.stringify(generatedAt)}`, { generatedAt })),
    withInput('generatedAt 이 숫자다', { generatedAt: 1_767_225_600_000 }),
    withInput('모르는 필드', { userId: '3f2b8c1e-5a47-4d9e-9b3a-1c2d3e4f5a6b' }),
    withInput('charts 가 객체다', { charts: {} }),
    ...Object.keys(PLAYER).flatMap((key) => [
        withPlayer(`${key} 가 null 이다`, { [key]: null }),
        withPlayer(`${key} 가 빠졌다`, { [key]: undefined }),
        withPlayer(`${key} 가 참거짓이다`, { [key]: true }),
    ]),
    withPlayer('모르는 필드', { email: 'a@example.test' }),
    ...[64, 65].flatMap((count) => [
        withPlayer(`이름 ${count}자`, { djName: 'a'.repeat(count) }),
        withPlayer(`단위 ${count}자`, { danRank: '段'.repeat(count) }),
        withPlayer(`그림 글자 ${count}개`, { iidxId: '😀'.repeat(count) }),
    ]),
    withPlayer('빈 이름', { djName: '' }),
    withPlayer('DJ POINT 가 0 보다 작다', { djPoint: -0.01 }),
    withPlayer('DJ POINT 가 0 이다', { djPoint: 0 }),
    withPlayer('플레이 횟수가 0 보다 작다', { playCountSp: -1 }),
    withPlayer('플레이 횟수가 정수가 아니다', { playCountDp: 0.5 }),
    withPlayer('플레이 횟수가 가장 크다', { playCountDp: Number.MAX_SAFE_INTEGER }),
    withPlayer('플레이 횟수가 너무 크다', { playCountDp: TOO_LARGE }),
    ...Object.keys(RADAR).flatMap((key) => [
        withRadar(`${key} 가 null 이다`, { [key]: null }),
        withRadar(`${key} 가 빠졌다`, { [key]: undefined }),
        withRadar(`${key} 가 0 보다 작다`, { [key]: -0.01 }),
        withRadar(`${key} 가 글자다`, { [key]: '1' }),
    ]),
    withRadar('모르는 축', { EXTRA: 1 }),
    ...Object.keys(SENT_CHART).flatMap((key) => [
        withChart(`${key} 가 null 이다`, { [key]: null }),
        withChart(`${key} 가 빠졌다`, { [key]: undefined }),
    ]),
    withChart('모르는 필드', { memo: '메모' }),
    ...[
        'chart-XYZ',
        `chart-${'A'.repeat(32)}`,
        `chart-${'a'.repeat(31)}`,
        `chart-${'a'.repeat(33)}`,
        `chart-${'a'.repeat(32)}\n`,
        'a'.repeat(32),
    ].map((chartId) => withChart(`chartId ${JSON.stringify(chartId)}`, { chartId })),
    ...[0, 200, 201].map((count) => withChart(`곡명 ${count}자`, { title: 'a'.repeat(count) })),
    ...[200, 201].map((count) => withChart(`곡명의 그림 글자 ${count}개`, { title: '😀'.repeat(count) })),
    ...['B', 'N', 'H', 'A', 'L', 'X', 'h', ''].map((difficulty) => withChart(`패턴 ${JSON.stringify(difficulty)}`, { difficulty })),
    ...[0, 1, 12, 13, 11.5, 300, -1, '12'].map((level) => withChart(`레벨 ${JSON.stringify(level)}`, { level })),
    ...['NO_PLAY', 'FAILED', 'ASSIST', 'EASY', 'CLEAR', 'HARD', 'EX_HARD', 'FULL_COMBO', 'PERFECT', 'hard', 'EXHARD'].map((lamp) =>
        withChart(`램프 ${lamp}`, { lamp }),
    ),
    ...['F', 'E', 'D', 'C', 'B', 'A', 'AA', 'AAA', 'MAX', 'aa', ''].map((scoreGrade) =>
        withChart(`랭크 ${JSON.stringify(scoreGrade)}`, { scoreGrade }),
    ),
    ...[-1, 0, 1.5, '1', Number.MAX_SAFE_INTEGER, TOO_LARGE].flatMap((count) => [
        withChart(`EX SCORE ${JSON.stringify(count)}`, { exScore: count }),
        withChart(`MISS COUNT ${JSON.stringify(count)}`, { missCount: count }),
    ]),
]

const RECORD = { chartId: SENT_CHART.chartId, lamp: 'CLEAR' }
const RECORD_INPUTS: object[] = [
    RECORD,
    { ...RECORD, memo: '', scoreGrade: null },
    { ...RECORD, memo: 'a'.repeat(500), scoreGrade: 'AAA' },
    { ...RECORD, memo: 'a'.repeat(501) },
    { ...RECORD, memo: '😀'.repeat(500) },
    { ...RECORD, memo: '😀'.repeat(501) },
    { ...RECORD, memo: null },
    { ...RECORD, memo: 1 },
    { ...RECORD, scoreGrade: 'MAX' },
    { ...RECORD, scoreGrade: '' },
    { ...RECORD, exScore: 3000, missCount: 1, source: 'eamusement' },
    { ...RECORD, exScore: 'x', updatedAt: 1 },
    { chartId: RECORD.chartId },
    { lamp: 'CLEAR' },
    { ...RECORD, lamp: 'NONE' },
    { ...RECORD, lamp: null },
    { ...RECORD, chartId: 'chart-1' },
    { ...RECORD, chartId: 1 },
    {},
]

type Schema = { safeParse: (input: unknown) => { success: boolean } }
const isValid = (schema: unknown, input: unknown) => (schema as Schema).safeParse(input).success

export const IMPORT_GOLDEN = [
    defineGolden({
        name: 'import-plan',
        file: 'src/entities/iidx-rank/eamusement/eamusement-merge.ts',
        inputs: () => PLAN_CASES,
        call: ({ planImport, summarizeImportChanges }, { current, catalog, charts, observedAt }) => {
            const plan = planImport?.(current, catalog, charts, observedAt) as { changes: unknown[] }
            return { ...plan, shown: summarizeImportChanges?.(plan.changes) }
        },
    }),
    defineGolden({
        name: 'import-input',
        file: 'src/entities/iidx-rank/eamusement/eamusement.dto.ts',
        inputs: () => INPUT_CASES,
        call: ({ ImportInputSchema }, { body }) => isValid(ImportInputSchema, body),
    }),
    defineGolden({
        name: 'record-input',
        file: 'src/entities/iidx-rank/checker/checker.dto.ts',
        inputs: () => RECORD_INPUTS,
        call: ({ RecordInputSchema }, input) => isValid(RecordInputSchema, input),
    }),
]
