import { resolve } from 'node:path'
import { defineGolden } from '../../golden/types'

type Row = Record<string, unknown>
type Service = Record<string, (input: unknown) => Promise<unknown>>
type Create = (deps: unknown) => Service
type Parsed = { success: boolean; data?: unknown; error?: { issues: { path: PropertyKey[] }[] } }
type Schema = { safeParse: (body: unknown) => Parsed }
type Features = { isStale?: boolean; features: Row }
/** What a player and the table look like. The profile is one of another file, of which some parts are replaced. */
type World = { records: Record<string, Row>; features?: Record<string, Features>; profile?: { number: number; changes: Row } }
type Run = { subjectKey: string; digest: unknown }

const SERVER = 'src/server'
const DOMAIN = `${SERVER}/service/domain`
const AI = `${DOMAIN}/ai`
const ANALYSIS_GOLDEN = resolve(import.meta.dir, '../../../../../src/rbms/analysis/golden')
const DAY_MS = 86_400_000
const WEEK_MS = 7 * DAY_MS
const NOW = Date.UTC(2026, 10, 4, 15)
const BELL = String.fromCharCode(7)
/** A letter and the accent that follows it. */
const DECOMPOSED = 'e' + String.fromCharCode(0x301)

const load = async <Loaded>(file: string): Promise<Loaded> => import(resolve(process.cwd(), file))
const readCases = async (name: string) => ((await Bun.file(resolve(ANALYSIS_GOLDEN, name)).json()) as { cases: { input: Row; output: Row }[] }).cases
const readProfile = async ({ number, changes }: { number: number; changes: Row }) => {
    const profile = (await readCases('analysis-weakness-profile.json'))[number]?.output.profile as Row
    return { ...profile, ...changes }
}

const md5Of = (number: number) => number.toString(16).padStart(32, '0')
const LEVELS = ['0', '1', '2', '3', '4', '5', '6', '???']
/** Titles whose order depends on more than their characters. */
const TITLES = ['Äther', 'ether', 'Zebra', 'zebra', '夜明け', 'あさ', 'アサ', '가을', '*star', '_low', 'a b', 'ab', 'A-B', '10th', '9th', '']
const ENTRIES = LEVELS.flatMap((level, place) =>
    [0, 1, 2, 3, 4].map((index) => ({
        md5: md5Of(place * 16 + 5 - index),
        level,
        title: TITLES[(place * 5 + index * 3) % TITLES.length] ?? '',
        artist: `artist ${index}`,
    })),
)
/** With a level without charts, a chart that is listed twice, and a level that the table does not put in an order. */
const TABLE = {
    id: 'insane1',
    name: '표',
    symbol: '★',
    levels: [...LEVELS, 'empty', '?'],
    entries: [...ENTRIES, { md5: md5Of(5), level: '6', title: 'again', artist: '' }, { md5: 'ffff', level: '?', title: 'lost', artist: '' }],
}
const chartsOf = (...levels: string[]) => ENTRIES.filter(({ level }) => levels.includes(level)).map(({ md5 }) => md5)

const record = (clear: string, ex_score = 1500, more: Row = {}) => ({
    ...{ clear, assist_grade: 0, ex_score, minbp: 12, max_combo: 5, total_notes: 1000, played_at: NOW - 3 * DAY_MS, scratch_auto: false },
    ...more,
})
const recordsOf = (levels: string[], clear: string) => Object.fromEntries(chartsOf(...levels).map((md5) => [md5, record(clear)]))
const [FAILED = '', CLOSE = '', EASY = '', ASSISTED = '', HARD = ''] = chartsOf('4')
const RECORDS = {
    ...recordsOf(['0', '1', '2'], 'Hard'),
    ...recordsOf(['3'], 'Easy'),
    [FAILED]: record('Failed', 1333),
    [CLOSE]: record('Failed', 1777, { played_at: NOW - 40 * DAY_MS }),
    [EASY]: record('Easy', 1500, { total_notes: 0 }),
    [ASSISTED]: record('LightAssistEasy', 1501, { assist_grade: 3, played_at: NOW - 28 * DAY_MS }),
    [HARD]: record('Hard'),
}

const featuresOf = (tags: Record<string, number>, more: Row = {}): Features => ({
    features: {
        analysis_version: 2,
        length_ms: 100_000,
        tags: Object.fromEntries(Object.entries(tags).map(([tag, ratio]) => [tag, { notes: 1, ratio }])),
        soflan: { tempo_jumps: 0, long_stops: 0 },
        nps: { p50_2s: 5, p90_2s: 10, max_2s: 14, max_8s: 12, sustained_s: 0 },
        combos: {},
        bpm_main_band: '150-179',
        ...more,
    },
})
const nps = (p90_2s: number, sustained_s = 0) => ({ nps: { p50_2s: 5, p90_2s, max_2s: 20, max_8s: 18, sustained_s } })
const [A = '', B = '', C = '', D = '', E = ''] = chartsOf('5')
const [F = '', G = '', H = ''] = chartsOf('3')
const FEATURES: Record<string, Features> = {
    [FAILED]: featuresOf({ trill: 0.31, jack: 0.31, ln_end: 0.9, with_scratch: 0.8, dense: 0.05, stair: 0.0499, chord_2: 0.31 }),
    [CLOSE]: featuresOf({ trill: 0.15 }, { ...nps(12.51), combos: { 'jack+trill': 0.2, 'trill+dense': 0.1 } }),
    [A]: featuresOf({ trill: 0.1, dense: 0.2 }, { ...nps(11.5, 33.3), soflan: { tempo_jumps: 1, long_stops: 0 } }),
    [B]: featuresOf({ trill: 0.0999 }, { ...nps(15), bpm_main_band: '<120', length_ms: 0 }),
    [C]: { isStale: true, ...featuresOf({ trill: 0.5 }, nps(10)) },
    [D]: featuresOf({}, { ...nps(9, 200), soflan: { tempo_jumps: 0, long_stops: 2 }, combos: { 'jack+trill': 0.0999 } }),
    [E]: featuresOf({ trill: 0.2 }, nps(9, 12.345)),
    [F]: featuresOf({ trill: 0.1 }, nps(8.99)),
    [G]: featuresOf({ trill: 0.1 }, nps(11.51)),
    [H]: featuresOf({ trill: 0.7 }, nps(4)),
}

const item = (key: string, more: Row = {}) => ({
    ...{ key, value: -0.05, unit: 'ex_residual', evidence: 'strong', sample_level: 'low', notes: 400, charts: 6, plays: 8, severity: 0.1 },
    ...{ trend_delta: null, kind: key.split(':')[0], label_tags: [], selectable_for_folder: true, training_kinds: [] },
    ...more,
})
const cell = (key: string, value: number | null, unit = 'ex_residual') => ({
    ...{ key, kind: key.split(':')[0], value, unit, ex_ratio: null, bp_rate: null, timing: null, notes: 1, charts: 1, plays: 1, auto_plays: 0 },
    ...{ p_value: null, q_threshold: null, evidence: 'strong', leaning: null, sample_level: 'low', trend_delta: null, interaction: null },
})
const density = (limit_nps_ex: number | null, more: Row = {}) => ({
    ...{ curve: [], baseline_ex: null, comfort_nps: null, limit_nps_ex, limit_nps_bp: null, max_seen_nps: null, peak_seen_2s: null },
    ...{ ceiling_reached_ex: false, evidence: 'strong' },
    sustained_minus_burst: { value: null, evidence: 'insufficient', sample_level: 'insufficient' },
    ...more,
})
const profileOf = (keys: string[], limit: number | null = 10, more: Row = {}) => ({
    number: 0,
    changes: { weaknesses: keys.map((key) => item(key)), density: density(limit), ...more } as Row,
})
const SELECTABLE = ['tag:trill', 'solo:jack', 'combo:jack+trill', 'density:limit', 'density:sustained', 'bpm:<120', 'soflan:after']

const depsOf = async ({ records, features = {}, profile }: World) => {
    const { createChartTagLoader } = await load<Record<string, (service: unknown) => unknown>>(`${SERVER}/compose/ai-score-features.ts`)
    const readFeaturesMany = async (md5s: string[]) =>
        new Map(md5s.flatMap((md5) => (features[md5] ? [[md5, { isStale: false, ...features[md5] }] as const] : [])))
    const view = await readProfile(profile ?? { number: 0, changes: {} })
    const runs: Run[] = []
    const run = async (input: Run) => {
        runs.push(input)
        return { ok: false, reason: 'credential_not_found' }
    }
    return {
        runs,
        deps: {
            loadTable: (id?: string) => (id === undefined || id === TABLE.id ? TABLE : null),
            loadRecords: async () => records,
            loadChartTags: createChartTagLoader?.({ readFeaturesMany }),
            profile: { view: async () => view },
            results: { findLatest: async () => null },
            runner: { run },
            now: () => NOW,
            newId: () => 'new',
        },
    }
}
const toRun = ([run]: Run[]) => (run ? { subject: run.subjectKey, digest: JSON.stringify(run.digest) } : null)

const WORLDS: World[] = [
    { records: RECORDS, features: FEATURES, profile: profileOf(['tag:trill', 'density:limit', 'soflan:after', 'solo:jack']) },
    ...SELECTABLE.map((key) => ({ records: RECORDS, features: FEATURES, profile: profileOf([key]) })),
    {
        records: RECORDS,
        features: FEATURES,
        profile: profileOf([], null, {
            weaknesses: [
                item('tag:trill', { evidence: 'uncertain' }),
                item('lane:3', { selectable_for_folder: false }),
                item('density:limit', { value: null }),
                item('tag:dense', { value: -0.1, sample_level: 'high' }),
            ],
        }),
    },
    { records: RECORDS },
    { records: {} },
    { records: { elsewhere: record('Max') } },
    { records: recordsOf(LEVELS, 'Max') },
    { records: { ...recordsOf(LEVELS, 'Easy'), ffff: record('Easy') }, features: FEATURES },
]
const [FIRST_WORLD = { records: {} }] = WORLDS

const PLAYER = { language: 'ko', userId: 'player' }
const LONG = '긴😀'
const pick = (more: Row = {}) => ({ md5: FAILED, reason: ' 이유 ', focus_key: 'frontier', ...more })
const RECOMMEND_DIGEST = {
    frontier: { key: 'frontier' },
    weaknesses: [{ key: 'tag:trill' }],
    candidates: [
        { key: `chart.${FAILED}`, md5: FAILED, focus_keys: ['tag:trill'] },
        { key: `chart.${CLOSE}`, md5: CLOSE, focus_keys: [] },
        ...Array.from({ length: 12 }, (_, index) => ({ key: `chart.${index}`, md5: String(index), focus_keys: [] })),
    ],
}

const plan = (steps: Row[], summary = ' 요약 ') => ({ summary, steps })
const step = (more: Row = {}) => ({ week_index: 1, focus: ' 집중 ', chart_md5s: [FAILED], check_key: 'goal', ...more })

type Goal = { kind: string } & Row
const goal = (kind: string, more: Row): Goal => ({ kind, table: 'insane1', ...more })
const GOALS: Goal[] = [
    ...['Easy', 'Hard', 'AssistEasy', 'LightAssistEasy'].flatMap((lamp) =>
        [1, 2, 4, 5].map((count) => goal('lamp_count_at_level', { level: '4', lamp, count })),
    ),
    ...['4', '3', '2', '?'].map((level) => goal('clear_all_level', { level })),
    goal('ex_rate_on_chart', { md5: FAILED, ex_rate: 66.65 }),
    goal('ex_rate_on_chart', { md5: FAILED, ex_rate: 66.66 }),
    goal('ex_rate_on_chart', { md5: EASY, ex_rate: 90 }),
    goal('ex_rate_on_chart', { md5: 'f'.repeat(32), ex_rate: 90.5 }),
    ...ENTRIES.filter(({ title }) => title === '')
        .slice(0, 1)
        .map(({ md5 }) => goal('ex_rate_on_chart', { md5, ex_rate: 100 })),
    ...[-0.05, -0.02, 0, 0.05, -0.1].flatMap((target_residual) =>
        [null, -0.08, 0.01].map((baseline) => goal('weakness_residual', { key: 'tag:trill', target_residual, baseline })),
    ),
    goal('weakness_residual', { key: 'density:sustained', target_residual: -0.01, baseline: -0.02 }),
    goal('weakness_residual', { key: 'fatigue', target_residual: -0.01, baseline: -0.02 }),
    ...[4, 9.5, 10, 11.25, 12, 40].map((target_nps) => goal('density_limit', { target_nps, baseline: 8 })),
    goal('clear_all_level', { table: 'other', level: '4' }),
]
const GOAL_WORLD: World = {
    records: RECORDS,
    features: FEATURES,
    profile: profileOf(['tag:trill'], 10, { cells: [cell('tag:trill', -0.05), cell('density:sustained', null)] }),
}
const DENSITIES = [
    density(null, { max_seen_nps: 18, ceiling_reached_ex: true }),
    density(null, { max_seen_nps: 18 }),
    density(null),
    density(12.5, { max_seen_nps: 18 }),
]

const change = (body: Row, name: string, values: unknown[]) => values.map((value) => ({ ...body, [name]: value }))
const without = (body: Row, name: string) => Object.fromEntries(Object.entries(body).filter(([key]) => key !== name))
const variants = (body: Row) => [
    body,
    ...Object.keys(body).map((name) => without(body, name)),
    ...Object.keys(body).flatMap((name) => change(body, name, [null, 1, 'x', [], {}])),
]
const KEYS = ['tag:trill', 'tag:nope', 'solo:soflan', 'solo:ln_head', 'combo:chord_2+trill', 'combo:trill+chord_2', 'fatigue', 'lane:S', '']
const TABLE_IDS = ['insane1', 'a-b', '-a', 'A', '', 'a'.repeat(64), 'a'.repeat(65), 'a_b', 'a\n']
const GOAL_IDS = ['a'.repeat(30), 'A'.repeat(30), 'a'.repeat(29), 'g'.repeat(30)].map((digits) => `aig_${digits}`)
const MD5 = '0123456789abcdef'.repeat(2)
const LAMP_COUNT = { kind: 'lamp_count_at_level', table: 'insane1', level: ' 12 ', lamp: 'Hard', count: 3 }
const EX_RATE = { kind: 'ex_rate_on_chart', table: 'insane1', md5: ` ${MD5.toUpperCase()} `, ex_rate: 90.5 }
const RESIDUAL = { kind: 'weakness_residual', table: 'insane1', key: 'tag:trill', target_residual: -0.02 }
const DENSITY = { kind: 'density_limit', table: 'insane1', target_nps: 12.5 }
const FOLDER_ITEM = { md5: MD5, memo: ' 메모 ' }
const FOLDER = { name_suffix: ' 이름 ', description: ' 설명 ', items: [FOLDER_ITEM] }
const FILTER = { field: 'lamp', op: 'eq', value: 'Hard' }
const SEARCH = { filters: [FILTER], sort_field: 'bp', sort_dir: 'asc', limit: 5 }

const BODIES: { schema: string; bodies: unknown[] }[] = [
    { schema: 'aiTableQuerySchema', bodies: [{}, [], null, ...change({}, 'table', [...TABLE_IDS, null, 1])] },
    {
        schema: 'aiWeekQuerySchema',
        bodies: [{}, ...change({}, 'week', ['2026-10-19', '2026-1-1', '2026-99-99', '', ' 2026-10-19', '2026-10-19\n', null, 1])],
    },
    {
        schema: 'aiGoalParamsSchema',
        bodies: [
            ...[LAMP_COUNT, without(without({ ...LAMP_COUNT, kind: 'clear_all_level' }, 'lamp'), 'count')].flatMap(variants),
            ...[EX_RATE, RESIDUAL, DENSITY].flatMap(variants),
            ...change(LAMP_COUNT, 'level', ['', '  ', 'x'.repeat(32), 'x'.repeat(33), '😀'.repeat(32), '???']),
            ...change(LAMP_COUNT, 'lamp', ['Failed', 'hard']),
            ...change(LAMP_COUNT, 'count', [0, 1, 1.5, 2000, 2001, '3']),
            ...change(EX_RATE, 'ex_rate', [0, 0.001, 100, 100.01, -1]),
            ...change(EX_RATE, 'md5', [MD5, `${MD5}0`, '']),
            ...change(RESIDUAL, 'key', KEYS),
            ...change(RESIDUAL, 'target_residual', [-0.2, -0.21, 0.05, 0.051]),
            ...change(DENSITY, 'target_nps', [4, 3.99, 40, 40.01]),
            { ...DENSITY, baseline: 5 },
        ],
    },
    {
        schema: 'aiPracticeSourceSchema',
        bodies: [
            ...change({}, 'source', ['recommend', 'tag', 'goal', 'weakness', 'other', null]),
            ...change({ source: 'tag' }, 'tag', ['trill', 'nope', 'Trill', '', 'x'.repeat(32), 'x'.repeat(33), null, 1]),
            ...change({ source: 'tag' }, 'table', [...TABLE_IDS, null]),
            ...change({ source: 'goal' }, 'goal_id', [...GOAL_IDS, null]),
            ...change({ source: 'weakness' }, 'focus_key', [...KEYS, null, 1]),
        ],
    },
    {
        schema: 'aiPracticeFolderCreateSchema',
        bodies: [
            ...variants(FOLDER),
            ...change(FOLDER, 'name_suffix', ['x'.repeat(40), 'x'.repeat(41), ` ${'x'.repeat(40)} `, ' ', '😀'.repeat(21), 'a\nb']),
            ...change(FOLDER, 'description', ['x'.repeat(255), 'x'.repeat(256), '']),
            ...change(FOLDER, 'items', [[{}], [null], [[]], ...[30, 31].map((length) => Array.from({ length }, () => FOLDER_ITEM))]),
            ...[MD5.toUpperCase(), 'x', null].map((md5) => ({ ...FOLDER, items: [FOLDER_ITEM, { md5, memo: '' }] })),
            ...['x'.repeat(100), 'x'.repeat(101), null].map((memo) => ({ ...FOLDER, items: [{ md5: MD5, memo }] })),
        ].map((body) => ({ source: 'recommend', ...body })),
    },
    {
        schema: 'aiRecordQueryAskSchema',
        bodies: [
            {},
            ...change({}, 'question', ['a', '', ' ', null, 1]),
            ...['x', '😀'].flatMap((char) => change({}, 'question', [char.repeat(200), char.repeat(201), ` ${char.repeat(200)} `])),
        ],
    },
    {
        schema: 'aiRecordQueryRunSchema',
        bodies: [
            ...variants(SEARCH),
            ...change(SEARCH, 'filters', [[null], [{}], [{ ...FILTER, field: 'user_id' }], [{ ...FILTER, op: 'like' }]]),
            ...change(SEARCH, 'filters', [[FILTER, { ...FILTER, value: 5 }], Array.from({ length: 20 }, () => FILTER)]),
            ...change(SEARCH, 'limit', [-5, 1.5, 2 ** 53, 1e300]),
        ],
    },
]

type Play = { chart: string; title?: string; md5?: string | null; day?: number } & Row
const sha256Of = (chart: string) => chart.repeat(64)
const MONDAY = Date.UTC(2026, 9, 19)
const play = ({ chart, title = chart, md5 = chart.repeat(32), day = 0, ...more }: Play): Row => ({
    ...{ chartSha256: sha256Of(chart), isTraining: false, chartMd5: md5, title, clear: 4, gauge: 2, exScore: 1500, maxExScore: 2000 },
    ...{ playedAt: Math.floor(MONDAY + day * DAY_MS), fast: 30, slow: 10, judgedNotes: 1000, scratchAuto: false, autoOffset: false },
    ...{ meanOffsetUs: null, ruleVersion: null },
    ...more,
})
const prior = (chart: string, more: Row = {}): Row => ({
    ...{ chartSha256: sha256Of(chart), scratchAuto: false, clear: 4, gauge: 2, exScore: 1400 },
    ...more,
})
const WEEK_LEVELS: Record<string, string> = { ['a'.repeat(32)]: '★12', ['b'.repeat(32)]: '★2', ['c'.repeat(32)]: '★2', ['d'.repeat(32)]: '★???' }
const LETTERS = 'ghijklmnopqrstuv'.split('')
const BUSY_WEEK = {
    rows: [
        play({ chart: 'a', clear: 6, exScore: 1700, meanOffsetUs: 3000.5, ruleVersion: 4 }),
        play({ chart: 'a', clear: 1, exScore: 1800, day: 2, title: 'renamed' }),
        play({ chart: 'b', md5: null, clear: 5, meanOffsetUs: 3000, ruleVersion: 3 }),
        play({ chart: 'c', scratchAuto: true, clear: 3, gauge: 4, meanOffsetUs: -1000, ruleVersion: 4, judgedNotes: 3000 }),
        play({ chart: 'c', scratchAuto: true, clear: 3, gauge: 0, day: 6.999, isTraining: true }),
        play({ chart: 'c', autoOffset: true, meanOffsetUs: 9000, ruleVersion: 4 }),
        play({ chart: 'd', maxExScore: 0, isTraining: true }),
        play({ chart: 'e', clear: 0, exScore: 0 }),
    ],
    priors: [
        ...[prior('a', { exScore: 1600 }), prior('a', { clear: 1, exScore: 1650 }), prior('b', { clear: 1, exScore: 900 })],
        ...[
            prior('c', { clear: 6, exScore: 1900 }),
            prior('c', { scratchAuto: true, clear: 3, gauge: 3, exScore: 1 }),
            prior('d', { exScore: 1499 }),
        ],
    ],
    created: 1,
}
const WEEKS: { rows: Row[]; priors: Row[]; created: number }[] = [
    { rows: [], priors: [], created: 3 },
    BUSY_WEEK,
    // More charts than a list has, whose order only their titles decide.
    {
        rows: LETTERS.map((chart, index) => play({ chart, title: TITLES[index], fast: 1, slow: 2, clear: 2 + (index % 2) })),
        priors: LETTERS.slice(3).map((chart, index) => prior(chart, { clear: 1, exScore: 1500 - (index % 3) })),
        created: 0,
    },
    { rows: [play({ chart: 'a', fast: 0, slow: 0, meanOffsetUs: 50, ruleVersion: 4.5, judgedNotes: 0 })], priors: [prior('a')], created: 0 },
    { rows: ['a', 'b', 'c', 'd'].flatMap((chart, index) => Array.from({ length: 1 + (index % 2) }, () => play({ chart }))), priors: [], created: 0 },
]
const readGrade = async () => {
    const { deriveAssistGrade } = await load<Record<string, (run: Row) => number>>(`${DOMAIN}/score/assist-grade.ts`)
    return (rows: Row[]) => rows.map(({ gauge, ...row }): Row => ({ ...row, assistGrade: deriveAssistGrade?.({ clear: row.clear, gauge }) }))
}

const highlight = (more: Row = {}) => ({ key: 'week.plays', title: ' 제목 ', body: ' 본문 ', tone: 'neutral', ...more })
const review = (highlights: Row[], headline = ' 한 주 ') => ({ headline, highlights, next_week: ' 다음 주 ' })
const WEEK_DIGEST = { week: { key: 'week' }, metrics: [{ key: 'week.plays', value: 1 }], focus: [{ key: 'tag:trill' }] }

const filter = (field: string, op: string, value: string) => ({ field, op, value })
const QUERY_TABLE = {
    id: 'insane1',
    symbol: '★',
    levels: ['1', '2', '12', '13', '???', '★5'],
    entries: [
        ['a', '1', 'Alpha'],
        ['b', '12', 'Ｂｒａｖｏ Song'],
        ['c', '13', 'Charlie'],
        ['d', '???', 'Delta ①'],
        ['e', '12', 'alpha'],
        ['f', '12', 'Charlie'],
        ['a', '13', 'Alpha again'],
    ].map(([md5 = '', level = '', title = '']) => ({ md5: md5.repeat(32), level, title, artist: `by ${title}` })),
}
const ones = (length: number) => Array.from({ length }, () => '1').join()
const VALUES: Record<string, string[]> = {
    level: ['12', '★12', '1, ★13', '1,99', '99', '', '★', '★★5', '★5', ',', ones(20), ones(21)],
    lamp: ['Hard', 'hard', ' EXHARD ', 'Easy, Normal', 'Easy,', 'HARD CLEAR', '', '3', 'NoPlay', 'failed'],
    ex_rate: [
        ...['85.5', '99.99%', ' 90 % ', '90%', '100', '100.00', '100.01', '-1', '90.123', '0', '007', '999', '1e2', '', '.5', '5.', '٣'],
        ...['29.57', '1.005', '0.29', '57.3'],
    ],
    bp: ['0', '10', '007', ' 5 ', '-1', '1.5', '2147483647', '2147483648', '9'.repeat(200), '', '٣'],
    played_at: [
        ...[
            '2026-10-01',
            '2028-02-29',
            '2027-02-29',
            '2026-13-01',
            '2026-04-31',
            '2026/10/01',
            '0000-01-01',
            '1969-12-31',
            '어제',
            '',
            ' 2026-10-01 ',
        ],
        ...['2026-10-01T09:00:00+09:00', '2026-10-01T09:00:00Z', '2026-10-01T09:00:00', '2026-10-01T09:00Z', '2026-10-01t09:00:00z'],
        ...['2026-10-01T09:00:00.1239Z', '1969-12-31T23:59:59.9999Z', '2026-10-01T24:00:00Z', '2026-10-01T23:59:60Z', '2026-10-01T09:00:00-00:00'],
        ...['2026-10-01T09:00:00+24:00', '2026-10-01 09:00:00Z', '2026-02-30T09:00:00Z'],
    ],
    random: ['Off', 'off, MIRROR', 'R-RANDOM', 'RRandom'],
    gauge: ['ExHard', 'class,exclass', '3'],
    scratch_auto: ['true', ' FALSE ', 'yes', '1', ''],
    title: ['Alpha', '  a  ', ' ', 'x'.repeat(100), 'x'.repeat(101), '%_\\', '😀'.repeat(50), '😀'.repeat(51), 'bravo', '1', 'ALPHA'],
    table: ['insane1', ' INSANE1 ', 'satellite', ''],
    tag: ['trill', 'trill, JACK,trill', 'nope', "trill' or 1=1", 'trill,$.x', ''],
    training: ['true', ' false ', 'no'],
}
const OPS = ['eq', 'ne', 'gte', 'lte', 'in', 'contains']
const TABLE_FILTER = filter('table', 'eq', 'insane1')
const FILTERS: Row[][] = [
    [],
    ...Object.entries(VALUES).flatMap(([field, values]) => OPS.flatMap((op) => values.map((value) => [filter(field, op, value)]))),
    ...['bravo', 'ALPHA', '1', 'ⓐ', 'a'].map((title) => [TABLE_FILTER, filter('title', 'contains', title)]),
    [TABLE_FILTER, filter('title', 'contains', 'alpha'), filter('title', 'contains', 'again'), filter('bp', 'lte', '5')],
    [filter('level', 'gte', '2'), filter('level', 'lte', '13'), filter('level', 'ne', '12'), filter('training', 'eq', 'true')],
    [filter('level', 'eq', '99'), filter('bp', 'in', '1'), filter('lamp', 'gte', 'Hard'), filter('ex_rate', 'gte', '101')],
    Array.from({ length: 10 }, (_, index) => filter('bp', 'gte', index === 3 ? 'x' : '1')),
    [filter('random', 'in', 'Off,'.repeat(60))],
    [filter('title', 'contains', `${' '.repeat(150)}${'a'.repeat(51)}`)],
]

const found = (md5: string, more: Row = {}) => ({
    ...{ scoreId: `score-${md5}`, chartSha256: 'f'.repeat(64), chartMd5: md5.repeat(32), title: 'database', artist: 'database', clear: 5 },
    ...{ exScore: 1500, maxExScore: 2000, minbp: 12, playedAt: NOW, random: 'Random', gauge: 2, scratchAuto: false },
    ...more,
})
const FOUND = [
    found('a', { clear: 3, gauge: 0, scratchAuto: true, minbp: 3 }),
    found('b', { clear: 3, gauge: 4, scratchAuto: true, playedAt: NOW - 1, exScore: 1333, maxExScore: 1999 }),
    found('c', { clear: 4, gauge: 9, maxExScore: 0 }),
    found('e', { clear: 1, exScore: 1501 }),
]
const search = (sort_field: string, sort_dir: string, more: Row = {}) => ({
    ...{ filters: [TABLE_FILTER], sort_field, sort_dir, limit: 10, bests: FOUND, played: ['a', 'b', 'c', 'e'] },
    ...more,
})
const SEARCHES = [
    ...['played_at', 'ex_rate', 'bp', 'level', 'lamp'].flatMap((field) => ['asc', 'desc'].map((direction) => search(field, direction))),
    search('level', 'asc', { limit: 3, bests: [], played: ['c'] }),
    search('level', 'desc', { limit: 0, bests: [], played: [] }),
    search('bp', 'asc', { limit: 500, filters: [TABLE_FILTER, filter('lamp', 'gte', 'Easy')], bests: FOUND.slice(1), played: [] }),
    search('bp', 'asc', { filters: [TABLE_FILTER, filter('lamp', 'lte', 'Failed')], bests: [], played: ['a'] }),
    search('bp', 'asc', { filters: [filter('bp', 'in', '1')] }),
]

const createPracticeInputs = (): { world: World; source: Row }[] => {
    const tagged = (tag: string, world: World) => ({ world, source: { source: 'tag', tag } })
    const focused = (focus_key: string, world: World) => ({ world, source: { source: 'weakness', focus_key } })
    return [
        ...['trill', 'soflan', 'dense'].map((tag) => tagged(tag, FIRST_WORLD)),
        tagged('trill', { records: RECORDS }),
        tagged('trill', { records: recordsOf(LEVELS, 'FullCombo'), features: FEATURES }),
        tagged('trill', { records: {}, features: FEATURES }),
        ...SELECTABLE.map((key) => focused(key, { records: RECORDS, features: FEATURES, profile: profileOf([key]) })),
        focused('density:limit', { records: RECORDS, features: FEATURES, profile: profileOf(['density:limit'], null) }),
        { world: FIRST_WORLD, source: { source: 'recommend' } },
    ]
}
const createGoalInputs = (): { world: World; params: Goal }[] => [
    ...GOALS.map((params) => ({ world: GOAL_WORLD, params })),
    ...DENSITIES.map((changed) => ({
        world: { ...GOAL_WORLD, profile: profileOf(['tag:trill'], 10, { density: changed }) },
        params: goal('density_limit', { target_nps: 15, baseline: null }),
    })),
    { world: { records: {} }, params: goal('clear_all_level', { level: '4' }) },
]
const createGoalCheckInputs = (): { world: World; params: Goal }[] => {
    const known = [...SELECTABLE, 'lane:3', 'hand:left', 'fatigue', 'timing:trill', 'bp_context:trill', 'gauge_context:trill']
    const cells = [cell('tag:trill', -0.05), cell('density:sustained', null), cell('lane:3', 0.01)]
    const world = { ...GOAL_WORLD, profile: profileOf(known, 10, { cells }) }
    const goals = [
        ...['4', '99', 'empty', '?', '6'].map((level) => goal('clear_all_level', { level })),
        ...['Failed', 'NoPlay', 'AssistEasy'].map((lamp) => goal('lamp_count_at_level', { level: '4', lamp, count: 1 })),
        ...[5, 6, 7].flatMap((count) => ['4', '6'].map((level) => goal('lamp_count_at_level', { level, lamp: 'Hard', count }))),
        ...[FAILED, 'elsewhere', 'ffff'].map((md5) => goal('ex_rate_on_chart', { md5, ex_rate: 90 })),
        ...[...known, 'tag:stair'].map((key) => goal('weakness_residual', { key, target_residual: 0 })),
    ]
    return [
        ...goals.map((params) => ({ world, params })),
        ...DENSITIES.map((changed) => ({
            world: { ...world, profile: profileOf([], 10, { density: changed }) },
            params: goal('density_limit', { target_nps: 12 }),
        })),
    ]
}

/** Many inputs share a world, so the files only have its number, and one file has all of them. */
const NUMBERED: World[] = []
const numbered = <Input extends { world: World }>(inputs: Input[]) =>
    inputs.map(({ world, ...input }) => {
        const text = JSON.stringify(world)
        const known = NUMBERED.findIndex((candidate) => JSON.stringify(candidate) === text)
        return { ...input, world: known < 0 ? NUMBERED.push(world) - 1 : known }
    })
const worldOf = (number: number) => NUMBERED[number] ?? { records: {} }
const RECOMMEND_INPUTS = numbered(WORLDS.flatMap((world): { world: World; limit?: number }[] => [{ world }, { world, limit: 3 }]))
const PRACTICE_INPUTS = numbered(createPracticeInputs())
const GOAL_INPUTS = numbered(createGoalInputs())
const GOAL_CHECK_INPUTS = numbered(createGoalCheckInputs())

/** Everything that the features make of the records of a player before they ask an AI, and what they leave of its answer. */
export const RBMS_AI_RECORD_GOLDEN = [
    defineGolden({
        name: 'ai-record-order',
        file: `${DOMAIN}/table-snapshot/table-snapshot.data.ts`,
        inputs: () => [
            { texts: [...TITLES, ...TABLE_IDS, '★1', '★10', '★2', '★???', 'ln_head', 'ln_hold_hit', DECOMPOSED, DECOMPOSED.normalize('NFC'), 'e'] },
            { table: 'insane1' },
        ],
        call: ({ getSnapshotTables }, { texts, table }: { texts?: string[]; table?: string }) => {
            const compare = (left: string, right: string) => left.localeCompare(right)
            if (texts) return texts.toSorted(compare)
            const tables = getSnapshotTables?.() as Map<string, { entries: { md5: string; title: string }[] }>
            const entries = tables.get(table ?? '')?.entries ?? []
            return entries.toSorted((left, right) => compare(left.title, right.title) || compare(left.md5, right.md5)).map(({ md5 }) => md5)
        },
    }),
    defineGolden({
        name: 'ai-record-worlds',
        file: `${AI}/table-progress.ts`,
        inputs: () => NUMBERED.map((_, number) => number),
        call: (_, number) => worldOf(number),
    }),
    // The other files leave their tables out.
    defineGolden({
        name: 'ai-record-tables',
        file: `${AI}/table-progress.ts`,
        inputs: () => ['progress', 'query'],
        call: (_, name) => (name === 'query' ? QUERY_TABLE : TABLE),
    }),
    defineGolden({
        name: 'ai-recommend',
        file: `${AI}/recommend.service.ts`,
        inputs: () => RECOMMEND_INPUTS,
        call: async ({ createAiRecommendService }, { world, limit }) => {
            const { deps } = await depsOf(worldOf(world))
            const service = (createAiRecommendService as unknown as Create)(deps)
            const { digest } = (await service.buildDigest?.({ userId: 'player', limit })) as { digest: unknown }
            return { digest: JSON.stringify(digest), view: limit ? null : JSON.stringify(await service.view?.(PLAYER)) }
        },
    }),
    defineGolden({
        name: 'ai-recommend-answer',
        file: `${AI}/recommend.service.ts`,
        inputs: () =>
            [
                [pick(), pick({ reason: '중복' }), pick({ md5: CLOSE, focus_key: `chart.${FAILED}` })],
                [pick({ focus_key: 'tag:trill' }), pick({ md5: CLOSE, focus_key: 'tag:trill' }), pick({ md5: CLOSE, focus_key: 'tag:nope' })],
                [pick({ focus_key: 'unknown' }), pick({ reason: '' }), pick({ reason: 'a\nb' }), pick({ reason: LONG.repeat(151) }), pick()],
                [pick({ reason: LONG.repeat(150) }), pick({ md5: 'elsewhere' })],
                [pick({ md5: 'elsewhere' })],
                [],
                Array.from({ length: 12 }, (_, index) => pick({ md5: String(index) })),
            ].map((picks) => ({ output: { summary: ` ${LONG.repeat(picks.length === 3 ? 251 : 1)} `, picks }, digest: RECOMMEND_DIGEST })),
        call: ({ refineRecommendOutput }, { output, digest }) => JSON.stringify(refineRecommendOutput?.(output, digest)),
    }),
    defineGolden({
        name: 'ai-practice',
        file: `${AI}/practice-folder.service.ts`,
        inputs: () => PRACTICE_INPUTS,
        call: async ({ createAiPracticeFolderService }, { world, source: input }) => {
            const { deps, runs } = await depsOf(worldOf(world))
            const { createAiRecommendService } = await load<Record<string, Create>>(`${AI}/recommend.service.ts`)
            const folders = { list: async () => [] }
            const service = (createAiPracticeFolderService as unknown as Create)({ ...deps, folders, recommend: createAiRecommendService?.(deps) })
            const { value } = (await service.view?.({ ...PLAYER, input })) as { value: { candidates: unknown; notice: unknown } }
            await service.preview?.({ ...PLAYER, input })
            return { candidates: JSON.stringify(value.candidates), notice: value.notice, run: toRun(runs) }
        },
    }),
    defineGolden({
        name: 'ai-practice-answer',
        file: `${AI}/practice-folder.service.ts`,
        inputs: () => {
            const candidates = Array.from({ length: 35 }, (_, index) => ({ md5: String(index) }))
            const answer = (more: Row) => ({ name_suffix: ' 이름 ', description: ' 설명 ', items: [{ md5: '1', memo: ' 메모 ' }], ...more })
            const memos = (md5: string, texts: string[]) => texts.map((memo) => ({ md5, memo }))
            const answers = [
                answer({}),
                answer({ name_suffix: 'x'.repeat(41), description: 'x'.repeat(256) }),
                answer({ name_suffix: 'a\nb', description: 'a\tb' }),
                answer({ name_suffix: '', description: '' }),
                answer({ name_suffix: '😀'.repeat(40), description: '😀'.repeat(255) }),
                answer({ items: [...memos('1', ['x'.repeat(101), '맞는 메모', '또']), ...memos('2', ['\n'])] }),
                answer({ items: memos('99', ['']) }),
                answer({ items: candidates.map(({ md5 }) => ({ md5, memo: '' })) }),
            ]
            const sources = ['recommend', 'tag', 'goal', 'weakness']
            return [
                ...answers.map((output) => ({ output, candidates, source: 'tag', language: 'ko' })),
                ...sources.flatMap((source) => ['ko', 'en', 'ja'].map((language) => ({ output: answers[1], candidates, source, language }))),
            ]
        },
        call: ({ refinePracticeOutput }, { output, ...params }) => JSON.stringify(refinePracticeOutput?.(output, params)),
    }),
    defineGolden({
        name: 'ai-practice-store',
        file: `${AI}/practice-folder.service.ts`,
        inputs: (): Row[] => {
            const items = [FAILED, 'elsewhere', CLOSE, FAILED].map((md5) => ({ md5, memo: ` 메모${BELL}\n둘 ` }))
            return [
                { source: 'recommend', name_suffix: `${DECOMPOSED} 이름`, description: `${DECOMPOSED}\n설명`, items },
                { source: 'recommend', name_suffix: BELL, description: '', items: items.slice(0, 1) },
                { source: 'tag', tag: 'trill', name_suffix: '이름', description: '', items },
                { source: 'weakness', focus_key: 'tag:trill', name_suffix: '이름', description: '', items },
            ]
        },
        call: async ({ createAiPracticeFolderService }, input) => {
            const { deps } = await depsOf(FIRST_WORLD)
            const { createAiRecommendService } = await load<Record<string, Create>>(`${AI}/recommend.service.ts`)
            const calls: Record<string, { input?: Row & { items?: Row[] }; previewHash?: string }> = {}
            const catching = (name: string, answer: unknown) => async (params: object) => {
                calls[name] = params
                return answer
            }
            const folders = {
                create: catching('created', { ok: true, value: { id: 'folder', name: 'name' } }),
                replaceItems: catching('replaced', { ok: true, value: { item_count: 1 } }),
            }
            const db = { findLinkedFolderId: async () => null, claimLink: catching('linked', 'folder') }
            const service = (createAiPracticeFolderService as unknown as Create)({
                ...deps,
                db,
                folders,
                recommend: createAiRecommendService?.(deps),
            })
            await service.create?.({ userId: 'player', input })
            const items = calls.replaced?.input?.items?.map(({ md5, title, artist, note }) => ({ md5, title, artist, note }))
            return { folder: calls.created?.input, items, hash: calls.linked?.previewHash }
        },
    }),
    defineGolden({
        name: 'ai-goal',
        file: `${AI}/goal-plan.service.ts`,
        inputs: () => GOAL_INPUTS,
        call: async ({ createAiGoalService }, { world, params }) => {
            const { deps, runs } = await depsOf(worldOf(world))
            const db = { findActiveGoal: async () => ({ id: 'aig_1', params, createdAt: 5 }) }
            const service = (createAiGoalService as unknown as Create)({ ...deps, db })
            const { goal: shown, notice, remaining } = (await service.planView?.({ ...PLAYER, goalId: 'aig_1' })) as Row
            await service.interpret?.({ ...PLAYER, goalId: 'aig_1' })
            const folder = await service.remainingCandidates?.({ userId: 'player', goalId: 'aig_1', limit: 60 })
            return { goal: JSON.stringify(shown), remaining: JSON.stringify(remaining), notice, run: toRun(runs), folder: JSON.stringify(folder) }
        },
    }),
    defineGolden({
        name: 'ai-goal-check',
        file: `${AI}/goal-plan.service.ts`,
        inputs: () => GOAL_CHECK_INPUTS,
        call: async ({ createAiGoalService }, { world, params }) => {
            const { deps } = await depsOf(worldOf(world))
            const db = { listActiveGoals: async () => [], insertGoal: async () => undefined }
            const service = (createAiGoalService as unknown as Create)({ ...deps, db })
            const created = (await service.create?.({ userId: 'player', input: params })) as Row & { value?: { params: unknown } }
            return created.ok ? { params: JSON.stringify(created.value?.params) } : { reason: created.reason, field: created.field ?? null }
        },
    }),
    defineGolden({
        name: 'ai-goal-answer',
        file: `${AI}/goal-plan.service.ts`,
        inputs: () => {
            const digest = { goal: { key: 'goal' }, pace: { key: 'pace' }, remaining: [{ md5: FAILED, key: 'chart.1' }, { md5: CLOSE }] }
            const outputs = [
                plan([
                    step({ week_index: 3 }),
                    step({ week_index: 1, chart_md5s: [CLOSE, 'elsewhere', FAILED, CLOSE] }),
                    step({ week_index: 3, focus: '다시' }),
                ]),
                plan([...[0, 9, 8].map((week_index) => step({ week_index })), step({ week_index: 2, check_key: 'pace', chart_md5s: [] })]),
                plan(
                    [step({ check_key: 'unknown' }), ...['a\nb', 'x'.repeat(301), 'x'.repeat(300)].map((focus) => step({ focus }))],
                    'x'.repeat(501),
                ),
                plan([step({ check_key: 'unknown' })]),
                plan([]),
            ]
            return outputs.map((output) => ({ output, digest }))
        },
        call: ({ refineGoalPlanOutput }, { output, digest }) => JSON.stringify(refineGoalPlanOutput?.(output, digest)),
    }),
    defineGolden({
        name: 'ai-week-start',
        file: `${AI}/weekly-summary.service.ts`,
        inputs: () => {
            const moments = [MONDAY, MONDAY - 1, MONDAY + WEEK_MS - 1, MONDAY + WEEK_MS, Date.UTC(2027, 0, 1), Date.UTC(2028, 1, 29)]
            const current = ['2026-10-12', '2026-10-19', '2026-10-20', '2026-10-26']
            const weeks = [...current, '2026-02-30', '2026-13-01', '0000-01-03', '1969-12-29', '2024-02-26']
            return [...moments.map((now) => ({ now, week: null })), ...weeks.map((week) => ({ now: MONDAY + 2 * DAY_MS, week }))]
        },
        call: ({ resolveWeekStart }, { now, week }) => resolveWeekStart?.(week ?? undefined, now),
    }),
    defineGolden({
        name: 'ai-weekly',
        file: `${AI}/weekly-summary.service.ts`,
        inputs: () => WEEKS.map((week) => ({ ...week, levels: WEEK_LEVELS })),
        call: async ({ summarizeWeek, summarizeTraining }, { rows, priors, levels, created }) => {
            const grade = await readGrade()
            const levelLabelOf = (md5: string) => levels[md5] ?? null
            const summary = summarizeWeek?.({ rows: grade(rows), priors: grade(priors), levelLabelOf })
            return { summary: JSON.stringify(summary), training: JSON.stringify(summarizeTraining?.(rows, created)) }
        },
    }),
    defineGolden({
        name: 'ai-weekly-digest',
        file: `${AI}/weekly-summary.service.ts`,
        // The plays are those of a profile, and the weaknesses are measured in the two weeks.
        inputs: () =>
            [
                { profile: 0, keys: ['tag:jack', 'density:limit', 'tag:stair', 'tag:trill'], now: NOW },
                { profile: 0, keys: ['tag:stream'], now: NOW - WEEK_MS },
                { profile: 2, keys: ['tag:trill', 'fatigue', 'timing:stream'], now: NOW },
                { profile: 0, keys: [], now: NOW },
            ].map((input) => ({ ...input, week: BUSY_WEEK, levels: WEEK_LEVELS })),
        call: async ({ createAiWeeklySummaryService }, { profile, keys, now, week, levels }) => {
            const grade = await readGrade()
            const summaries = (await readCases('analysis-trace-summary.json')).map(({ output }) => output)
            const stored = (await readCases('analysis-weakness-profile.json'))[profile]?.input.plays as Row[]
            const plays = stored.map(({ chart_sha256, played_at, is_training, run }) => ({
                ...{ chartSha256: chart_sha256, playedAt: played_at, isTraining: is_training },
                summary: summaries[run as number],
            }))
            const weaknesses = keys.map((key: string) => item(key))
            const { deps, runs } = await depsOf({ records: {}, profile: { number: 0, changes: { weaknesses } } })
            const weeks = [grade(week.rows)]
            const db = {
                listScoresBetween: async () => weeks.shift() ?? [],
                listPriorBests: async () => grade(week.priors),
                countTrainingChartsCreated: async () => 2,
            }
            const service = (createAiWeeklySummaryService as unknown as Create)({
                ...deps,
                ...{ db, now: () => now, levelLabelOf: (md5: string) => levels[md5] ?? null },
                plays: { analyzedPlaysInWindow: async () => ({ plays, stale: 1, failed: 0 }) },
            })
            await service.interpret?.(PLAYER)
            return toRun(runs)
        },
    }),
    defineGolden({
        name: 'ai-weekly-answer',
        file: `${AI}/weekly-summary.service.ts`,
        inputs: () =>
            [
                review([highlight(), highlight({ key: 'tag:trill' }), highlight({ key: 'unknown' })], 'x'.repeat(501)),
                review([
                    ...[{ title: 'x'.repeat(81) }, { body: 'x'.repeat(401) }, { body: '' }].map(highlight),
                    highlight({ title: 'x'.repeat(80), body: 'x'.repeat(400) }),
                ]),
                review(Array.from({ length: 8 }, () => highlight())),
                review([highlight({ key: '' })]),
                review([]),
            ].map((output) => ({ output, digest: WEEK_DIGEST })),
        call: ({ refineWeeklyOutput }, { output, digest }) => JSON.stringify(refineWeeklyOutput?.(output, digest)),
    }),
    defineGolden({
        name: 'ai-record-filters',
        file: `${AI}/record-query.compiler.ts`,
        inputs: () => FILTERS,
        call: ({ compileRecordQuery }, filters) => {
            const compiled = compileRecordQuery?.({ filters, sort_field: 'bp', sort_dir: 'asc', limit: 5 }, [QUERY_TABLE]) as {
                ok: boolean
                issues: unknown
                query: { conditions: unknown; entries?: { title: string }[] }
            }
            if (!compiled.ok) return { issues: compiled.issues }
            return { conditions: compiled.query.conditions, charts: compiled.query.entries?.map(({ title }) => title) ?? null }
        },
    }),
    defineGolden({
        name: 'ai-record-question',
        file: `${AI}/record-query.service.ts`,
        inputs: () => [
            '클리어한 판',
            '  클리어한 \t\n  판 ',
            'Ｆｕｌｌ　ｗｉｄｔｈ\xa0①',
            `a${String.fromCharCode(0xfeff)}b`,
            '"인용"\\',
            DECOMPOSED,
        ],
        call: async ({ createAiRecordQueryService }, question) => {
            const { deps, runs } = await depsOf({ records: {} })
            const service = (createAiRecordQueryService as unknown as Create)({ ...deps, loadTables: () => [QUERY_TABLE], db: {} })
            await service.ask?.({ ...PLAYER, question })
            return toRun(runs)
        },
    }),
    defineGolden({
        name: 'ai-record-answer',
        file: `${AI}/record-query.service.ts`,
        inputs: () => SEARCHES,
        call: async ({ createAiRecordQueryService }, { bests, played, ...search }) => {
            const { deps } = await depsOf({ records: {} })
            const db = { listTableBestRecords: async () => bests, listPlayedMd5s: async () => (played as string[]).map((md5) => md5.repeat(32)) }
            const service = (createAiRecordQueryService as unknown as Create)({ ...deps, loadTables: () => [QUERY_TABLE], db })
            return JSON.stringify(await service.run?.({ userId: 'player', plan: search }))
        },
    }),
    defineGolden({
        name: 'ai-record-input',
        file: `${SERVER}/dto/ai.ts`,
        inputs: () => BODIES.flatMap(({ schema, bodies }) => bodies.map((body) => ({ schema, body }))),
        call: (exports, { schema, body }) => {
            const parsed = (exports as unknown as Record<string, Schema>)[schema]?.safeParse(body)
            return parsed?.success ? { data: parsed.data } : { field: parsed?.error?.issues[0]?.path.join('.') || 'body' }
        },
    }),
]
