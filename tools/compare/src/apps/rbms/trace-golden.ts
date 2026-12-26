import { resolve } from 'node:path'
import { defineGolden } from '../../golden/types'
import { changesOf, defineInputs } from './play-golden'

type Row = Record<string, unknown>
type Functions = Record<string, (...input: any[]) => any>
type Schemas = Record<string, { parse: (body: unknown) => any }>

/** Copies of what the game sends, which lie beside the tool in the repository of the hub. */
const CONTRACT_DIR = resolve(import.meta.dir, '../../../../../contract/rbms')
const TRACE_SCHEMA = 'src/server/dto/trace.ts'
const PATTERN_SCHEMA = 'src/server/dto/chart-pattern.ts'
const CHECK_FILE = 'src/server/service/domain/trace/trace-check.ts'
const BACKSLASH = String.fromCharCode(92)
export const TRACE_NAMES = [
    ...['abandoned', 'bad', 'charge-note', 'empty-poor-exceeds-poor', 'failed', 'hell-charge-note'],
    ...['long-note', 'normal', 'popn-9k', 'random', 'scratch-auto'],
]
const CHART_NAMES = ['basic-160', 'scratch-mix', 'soflan-ln']

const load = async <Exports>(file: string): Promise<Exports> => import(resolve(process.cwd(), file))
const readTrace = async (name: string): Promise<Row> => Bun.file(resolve(CONTRACT_DIR, `client-requests/trace-${name}.json`)).json()

const MD5 = 'a'.repeat(32)
const SHA256 = 'b'.repeat(64)
const SPEED = { hispeed: 2.5, constant: false, lane_cover: 0.2, lift: 0, hidden: 0, offset_ms: -3, auto_offset: false, green_ms: 801, green: 481 }
const TRACE = {
    ...{ format: 'rbms-trace', version: 1, score_id: 'sc_1', chart: { md5: MD5, sha256: SHA256 }, mode: 'BEAT_7K', lntype: 0, random: 'Off' },
    auto_lanes: [false, true],
    notes: { time_us: [0, 5], lane: [0, 7], kind: [0, 3], state: [0, 5], err_us: [0, -5] },
    empty_poors: { time_us: [-5], lane: [7] },
    gauge: { interval_ms: 500, selected: 1, series: [[100, 99.5], []] },
    gauge_bounds: [{ min: 0, max: 100, border: 80 }],
    failed_at_ms: 5,
    play_time_ms: 9000,
    speed: { start: SPEED, end: SPEED, changes: [{ t_ms: -5, field: 'green', value: 300.5 }] },
    tempo: [{ t_us: 0, bpm: 150, stop_us: 0, scroll: 1 }],
}
const PATTERN = {
    ...{ format: 'rbms-chart-pattern', version: 1, parser_version: 5, md5: MD5, sha256: SHA256, mode: 'BEAT_7K', declared_ln: 'cn' },
    ...{ has_undefined_ln: false, uses_control_flow: false, init_bpm: 150, total: 300, rank: 2, play_level: 12, playable_notes: 2 },
    notes: { time_us: [0, 0, 5], lane: [0, 7, 1], kind: [0, 0, 3], section: [0, 0, 0.5] },
    tempo: [
        { t_us: 0, bpm: 150, stop_us: 0, scroll: 1 },
        { t_us: 5, bpm: 75.5, stop_us: 1, scroll: 0.5 },
    ],
}
const DAY_US = 86_400_000_000
const FACE = String.fromCodePoint(0x1f600)
const at = (schema: string, places: [(string | number)[], unknown][]) => places.map(([path, value]) => ({ schema, path, value }))

/** What the general changes do not reach. */
const EDGES = {
    trace: at('traceUploadSchema', [
        [['notes', 'lane', 0], 63],
        [['notes', 'lane', 0], 64],
        [['notes', 'kind', 1], 4],
        [['notes', 'state', 1], 6],
        [['notes', 'time_us', 1], DAY_US],
        [['notes', 'time_us', 1], DAY_US + 1],
        [['notes', 'err_us', 0], Number.MIN_SAFE_INTEGER],
        [['notes', 'err_us'], [1]],
        [['empty_poors', 'lane'], []],
        [['gauge', 'selected'], 15],
        [['gauge', 'selected'], 16],
        [['gauge', 'series'], Array.from({ length: 16 }, () => [])],
        [['gauge', 'series'], Array.from({ length: 17 }, () => [])],
        [['gauge_bounds'], Array.from({ length: 17 }, () => TRACE.gauge_bounds[0])],
        [['auto_lanes'], Array.from({ length: 64 }, () => false)],
        [['auto_lanes'], Array.from({ length: 65 }, () => false)],
        [['mode'], FACE.repeat(8)],
        [['mode'], FACE.repeat(9)],
        [['score_id'], 'a'.repeat(36)],
        [['score_id'], 'a'.repeat(37)],
        [['chart', 'md5'], MD5.toUpperCase()],
        [['tempo', 0, 't_us'], DAY_US + 1],
        [['play_time_ms'], Number.MAX_SAFE_INTEGER],
        [['random'], 'off'],
    ]),
    pattern: at('chartPatternDocumentSchema', [
        [['notes', 'lane', 2], 8],
        [
            ['notes', 'lane'],
            [7, 0, 1],
        ],
        [
            ['notes', 'lane'],
            [7, 7, 1],
        ],
        [
            ['notes', 'time_us'],
            [0, 6, 5],
        ],
        [
            ['notes', 'section'],
            [0, 0],
        ],
        [['notes', 'section', 2], -0.5],
        [['notes', 'time_us', 2], DAY_US + 1],
        [['tempo'], [PATTERN.tempo[1], PATTERN.tempo[0]]],
        [['tempo'], [PATTERN.tempo[0], PATTERN.tempo[0]]],
        [['declared_ln'], 'mgq'],
        [['declared_ln'], 'hcn'],
        [['mode'], 'BEAT_14K'],
        [['md5'], MD5.toUpperCase()],
    ]),
}

type Comparison = { trace: string; changes?: Row; path_hash?: string; score: Row }

const COUNT_NAMES = ['pgreat', 'great', 'good', 'bad', 'poor', 'epg', 'lpg', 'egr', 'lgr', 'egd', 'lgd', 'ebd', 'lbd', 'emptyPoor']

/** Traces with the runs that they belong to, and with runs that differ from them in one thing. */
const createComparisons = async (): Promise<Comparison[]> => {
    const { countTraceJudgements } = await load<Functions>(CHECK_FILE)
    const scoreOf = (trace: Row): Row => {
        const { md5, sha256 } = trace.chart as { md5: string; sha256: string }
        return {
            ...countTraceJudgements?.(trace),
            ...{ id: trace.score_id, chartSha256: sha256, chartMd5: md5, mode: trace.mode, lntype: trace.lntype, random: trace.random },
            ...{ scratchAuto: (trace.auto_lanes as boolean[]).some(Boolean), playedAt: 0 },
        }
    }
    const own = await Promise.all(TRACE_NAMES.map(async (name): Promise<Comparison> => ({ trace: name, score: scoreOf(await readTrace(name)) })))
    const differing = async (name: string): Promise<Comparison[]> => {
        const score = scoreOf(await readTrace(name))
        const others = { mode: 'BEAT_14K', lntype: 2, random: 'Mirror', scratchAuto: !score.scratchAuto, chartSha256: SHA256 }
        return [
            ...COUNT_NAMES.map((count) => ({ trace: name, score: { ...score, [count]: Number(score[count]) + 1 } })),
            ...Object.entries(others).map(([field, value]) => ({ trace: name, score: { ...score, [field]: value } })),
            ...[MD5, SHA256, String(score.chartSha256), String(score.chartMd5)].map((path_hash) => ({ trace: name, path_hash, score })),
            { trace: name, score: { ...score, chartMd5: null } },
            { trace: name, score: { ...score, chartMd5: null }, path_hash: MD5 },
            // The same run as if an empty gauge had ended it, or the player had left.
            ...[null, 3000].map((failed_at_ms) => ({ trace: name, changes: { failed_at_ms }, score })),
            { trace: name, changes: { auto_lanes: [false, true] }, score },
            { trace: name, changes: { mode: 'POPN_9K' }, score: { ...score, mode: 'POPN_9K', bad: 9, ebd: 9, poor: 9, lbd: 9 } },
            { trace: name, changes: { mode: 'popn-9k' }, score: { ...score, mode: 'popn-9k', bad: 9, great: 9 } },
        ]
    }
    return [...own, ...(await Promise.all(['normal', 'abandoned', 'failed', 'bad', 'popn-9k'].map(differing))).flat()]
}

type Text = { schema: string; file?: string; text?: string }

/** Bodies that say the same in another way, and fields that nobody asked for. */
const createTexts = (): Text[] => {
    const escaped = ['u001f', '"', 'u2028', '/', 'ud83d', 'ude00', 'u007f'].map((character) => `${BACKSLASH}${character}`).join('')
    const rewritten = JSON.stringify({ unknown: [1], ...TRACE, tempo: [{ scroll: 1, bpm: 1e21, stop_us: 0, t_us: 5, more: 'a' }] })
        .replace('99.5', '-0.0')
        .replace('"play_time_ms":9000', '"play_time_ms":9.0e3')
        .replace('300.5', '1.0E-7')
        .replace('BEAT_7K', () => escaped)
    return [
        ...TRACE_NAMES.map((name) => ({ schema: 'traceUploadSchema', file: `client-requests/trace-${name}` })),
        { schema: 'traceUploadSchema', text: JSON.stringify(TRACE) },
        { schema: 'traceUploadSchema', text: rewritten },
        ...CHART_NAMES.map((name) => ({ schema: 'chartPatternDocumentSchema', file: `training-chart/${name}.pattern` })),
        { schema: 'chartPatternDocumentSchema', text: JSON.stringify(Object.fromEntries(Object.entries({ ...PATTERN, extra: 1 }).toReversed())) },
        { schema: 'chartPatternDocumentSchema', text: JSON.stringify({ ...PATTERN, play_level: null, declared_ln: null, total: 260.5 }) },
    ]
}

export const RBMS_TRACE_GOLDEN = [
    defineInputs('trace-input', TRACE_SCHEMA, [
        ...changesOf('traceUploadSchema', TRACE),
        ...EDGES.trace,
        ...changesOf('traceRecomputeSchema', { limit: 5, after: 'tr_1' }),
        ...at('traceRecomputeSchema', [
            [['limit'], 200],
            [['limit'], 201],
            [['after'], 'a'.repeat(37)],
        ]),
    ]),
    defineInputs('trace-sharing-input', 'src/server/dto/ai-play.ts', changesOf('aiShareSettingPutSchema', { rival_segments: true })),
    defineInputs('chart-pattern-input', PATTERN_SCHEMA, [
        ...changesOf('chartPatternDocumentSchema', PATTERN),
        ...EDGES.pattern,
        ...changesOf('chartPatternRecomputeSchema', { limit: 5, after: MD5 }),
        ...at('chartPatternRecomputeSchema', [
            [['limit'], 200],
            [['limit'], 201],
        ]),
    ]),
    defineGolden<Comparison>({
        name: 'trace-mismatch',
        file: CHECK_FILE,
        inputs: createComparisons,
        call: async ({ findTraceMismatch }: Functions, { trace: name, changes, path_hash, score }) => {
            const trace: Row = { ...(await readTrace(name)), ...changes }
            return findTraceMismatch?.({ trace, pathHash: path_hash ?? (trace.chart as Row).md5, score })
        },
    }),
    defineGolden<string>({
        name: 'trace-summary',
        file: 'src/server/service/domain/trace/trace-analysis.ts',
        inputs: () => TRACE_NAMES,
        call: async ({ analyzeTrace }: Functions, name) => {
            const trace = await readTrace(name)
            return analyzeTrace?.({ trace, chartSha256: (trace.chart as Row).sha256, pattern: null, training: null }).summary
        },
    }),
    defineGolden<Text>({
        name: 'trace-text',
        file: TRACE_SCHEMA,
        inputs: createTexts,
        call: async (_, { schema, file, text }) => {
            const schemas = await load<Schemas>(schema === 'traceUploadSchema' ? TRACE_SCHEMA : PATTERN_SCHEMA)
            const body = text ?? (await Bun.file(resolve(CONTRACT_DIR, `${file}.json`)).text())
            const stored = JSON.stringify(schemas[schema]?.parse(JSON.parse(body)))
            return { size: Buffer.byteLength(stored), sha256: new Bun.CryptoHasher('sha256').update(stored).digest('hex') }
        },
    }),
]
