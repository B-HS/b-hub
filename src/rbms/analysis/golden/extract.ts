import { resolve } from 'node:path'

/**
 * The functions of the original (R-BMS, commit 5404662) whose results the tests of this folder repeat, in the form that
 * `tools/compare/src/golden` reads. To write the files again:
 *
 * 1. Copy this file next to `tools/compare/src/apps/rbms/golden.ts` and add `...ANALYSIS_GOLDEN` to its list.
 * 2. Put the `contract` folder of the original at `.cache/origins/contract` of this repository.
 * 3. Run `RBMS_ORIGIN_DIR=<R-BMS> bun run golden rbms` in `tools/compare` and move `golden/rbms/analysis-*.json` here.
 */

type Exports = Record<string, (...input: any[]) => any>
type Note = [timeUs: number, lane: number, kind: number]
type TempoPoint = { t_us: number; bpm: number; stop_us: number; scroll: number }
type Chart = { notes: Note[]; tempo: TempoPoint[]; bpm: number }

const ANALYSIS_DIR = 'src/server/service/domain/analysis'
const TRACE_FILE = 'src/server/service/domain/trace/trace-analysis.ts'
const SECOND = 1_000_000
const SCRATCH = 7
const [NORMAL, LONG_HEAD, LONG_END, CHARGE_END] = [0, 1, 2, 3]
const MINE = 3
const DAY_MS = 86_400_000
const NOW = 1_793_750_400_000

const load = (file: string): Promise<Exports> => import(resolve(process.cwd(), file))
const loadAnalysis = (name: string) => load(`${ANALYSIS_DIR}/${name}.ts`)
const readContract = (file: string) => Bun.file(resolve(process.cwd(), '../contract', file)).json()
const range = (length: number) => Array.from({ length }, (_, index) => index)

/** The same numbers every time (mulberry32). */
const createRandom = (seed: number) => {
    let state = seed >>> 0
    return () => {
        state = (state + 0x6d2b79f5) >>> 0
        let mixed = Math.imul(state ^ (state >>> 15), state | 1)
        mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61)
        return ((mixed ^ (mixed >>> 14)) >>> 0) / 4_294_967_296
    }
}

const ordered = (notes: Note[]) => notes.toSorted((a, b) => a[0] - b[0] || a[1] - b[1])

/** One measure of a pattern that charts have, on a step of time. */
const MEASURES: ((start: number, step: number, random: () => number) => Note[])[] = [
    (start, step, random) => range(16).map((at) => [start + at * step, Math.floor(random() * 7), NORMAL]),
    (start, step) => range(16).map((at) => [start + at * step, 1 + (at % 2) * 3, NORMAL]),
    (start, step) => range(14).map((at) => [start + at * step, at < 7 ? at : 13 - at, NORMAL]),
    (start, step) => range(8).flatMap((at) => [0, 2, 4, 6].slice(0, 2 + (at % 3)).map((lane): Note => [start + 2 * at * step, lane, NORMAL])),
    (start, step) =>
        range(8).flatMap((at): Note[] => [[start + 2 * at * step, 5, NORMAL], ...(at % 2 ? [] : [[start + 2 * at * step, 1, NORMAL] as Note])]),
    (start, step) => range(16).map((at) => [start + at * step, at % 2 ? 3 : SCRATCH, NORMAL]),
    (start, step) =>
        range(6).flatMap((at): Note[] => [[start + 2 * at * step, SCRATCH, NORMAL], ...(at % 3 ? [] : [[start + 2 * at * step, 4, NORMAL] as Note])]),
    (start, step) => [
        [start, 0, LONG_HEAD],
        ...range(11).map((at): Note => [start + (at + 1) * step, 2 + (at % 5), NORMAL]),
        [start + 12 * step, 0, LONG_END],
        [start + 13 * step, 1, NORMAL],
        [start + 13 * step, 5, NORMAL],
    ],
    (start, step) => [
        [start, 3, LONG_HEAD],
        [start, 6, LONG_HEAD],
        [start + 4 * step, 3, LONG_END],
        [start + 5 * step, 4, NORMAL],
        [start + 8 * step, 6, LONG_END],
        [start + 8 * step, 2, NORMAL],
        [start + 12 * step, SCRATCH, NORMAL],
    ],
    (start) => [[start, 0, NORMAL]],
    (start, step) => range(24).map((at) => [start + Math.floor((at * step) / 2), [0, 3, 1, 5, 2, 6, 4][at % 7] ?? 0, NORMAL]),
]

/** A chart whose measures follow each other at random, with changes of the tempo if it has any. */
const createChart = (seed: number, measures: number, options: { bpm?: number; isSoflan?: boolean; hasMines?: boolean } = {}): Chart => {
    const random = createRandom(seed)
    const bpm = options.bpm ?? 130 + (seed % 5) * 20
    const notes: Note[] = []
    const tempo: TempoPoint[] = [{ t_us: 0, bpm, stop_us: 0, scroll: 1 }]
    let [start, current] = [2 * SECOND, bpm]
    for (const index of range(measures)) {
        if (options.isSoflan && index % 5 === 4) {
            current = [bpm, bpm * 1.5, bpm / 2, bpm * 1.1][Math.floor(random() * 4)] ?? bpm
            const stop = random() < 0.3 ? 250_000 : 0
            tempo.push({ t_us: start, bpm: current, stop_us: stop, scroll: random() < 0.25 ? 0.75 : 1 })
            start += stop
        }
        const step = 15_000_000 / current
        const measure = MEASURES[Math.floor(random() * MEASURES.length)]
        notes.push(...(measure?.(start, step, random) ?? []).map(([time, lane, kind]): Note => [Math.trunc(time), lane, kind]))
        if (options.hasMines && index % 3 === 0) notes.push([Math.trunc(start + step / 2), 6, MINE])
        start += Math.trunc(16 * step)
    }
    return { notes: ordered(notes), tempo, bpm }
}

const createDocument = ({ notes, tempo, bpm }: Chart, options: object = {}) => ({
    md5: 'a'.repeat(32),
    sha256: 'b'.repeat(64),
    declared_ln: null as string | null,
    init_bpm: bpm,
    notes: { time_us: notes.map(([time]) => time), lane: notes.map(([, lane]) => lane), kind: notes.map(([, , kind]) => kind) },
    tempo,
    ...options,
})

const chartOf = (notes: Note[], tempo: TempoPoint[] = [], bpm = 150): Chart => ({ notes: ordered(notes), tempo, bpm })
const point = (seconds: number, bpm: number, stop_us = 0, scroll = 1): TempoPoint => ({ t_us: seconds * SECOND, bpm, stop_us, scroll })

const createDocuments = async () => {
    const contracts = await Promise.all(['basic-160', 'scratch-mix', 'soflan-ln'].map((name) => readContract(`training-chart/${name}.pattern.json`)))
    const beats = (lanes: number[], gap: number, start = 0): Note[] => lanes.map((lane, at) => [start + at * gap, lane, NORMAL])
    return [
        ...contracts,
        createDocument(createChart(1, 40, { hasMines: true })),
        createDocument(createChart(2, 50, { isSoflan: true }), { declared_ln: 'cn' }),
        createDocument(createChart(3, 60, { isSoflan: true, hasMines: true, bpm: 119.5 }), { declared_ln: 'hcn' }),
        createDocument(createChart(4, 30, { bpm: 222.22 }), { declared_ln: 'ln' }),
        createDocument(chartOf([])),
        createDocument(chartOf([[0, 0, MINE]], [], 0)),
        createDocument(chartOf([[0, SCRATCH, NORMAL]], [point(0, -5)], -1)),
        // Runs that share a note, and gaps on both sides of what still counts as a sixteenth.
        createDocument(chartOf(beats([0, 1, 2, 3, 2, 1, 0, 1, 0, 1, 0, 4], 100_000))),
        createDocument(chartOf([...beats([0, 1, 0, 1], 101_000), ...beats([0, 1, 0, 1], 101_001, 5 * SECOND)])),
        createDocument(
            chartOf([
                ...beats([2, 2, 2], 202_000),
                ...beats([2, 2, 2], 202_001, 5 * SECOND),
                ...beats([0, 3, 1, 5, 2, 6, 0, 4], 100_000, 9 * SECOND),
            ]),
        ),
        // Tempo that stands still or runs backwards, stops that overlap, and points at one time.
        createDocument(
            chartOf(
                beats(
                    range(60).map((at) => (at * 5) % 8),
                    250_000,
                ),
                [
                    point(1, 0),
                    point(2, -150),
                    point(3, 150, 100_000),
                    point(3, 187.5, 99_999),
                    point(4, 187.4, 3_000_000),
                    point(5, 187.4, 0, 2),
                    point(9, 187.4, 0, -1),
                    point(12, 210),
                ],
            ),
        ),
        // Long notes that are never closed, never opened, or start again.
        createDocument(
            chartOf([
                [0, 0, LONG_HEAD],
                [SECOND, 0, LONG_HEAD],
                [2 * SECOND, 0, LONG_END],
                [2 * SECOND, 1, LONG_END],
                [2 * SECOND + 50_000, 2, NORMAL],
                [2 * SECOND + 50_000, 5, NORMAL],
                [3 * SECOND, 6, LONG_HEAD],
                [4 * SECOND, 3, NORMAL],
                [86_400 * SECOND, 3, NORMAL],
            ]),
            { declared_ln: 'cn' },
        ),
        // A short change of the tempo inside a long stop, and a long note that either hand may have held.
        createDocument(
            chartOf(
                [
                    [0, 0, LONG_HEAD],
                    [SECOND, 0, LONG_END],
                    [SECOND + 90_000, 3, NORMAL],
                    [SECOND + 90_000, 5, NORMAL],
                    ...beats([1, 2, 4, 1], SECOND, 6_500_000),
                ],
                [point(4, 150, 3_000_000), point(5, 200), point(5.1, 200)],
            ),
        ),
        // Shares and averages that end in a five.
        createDocument(chartOf(range(32).map((at): Note => [at * 1_000_500 + 500, at < 5 ? SCRATCH : at % 7, at < 9 ? LONG_HEAD : NORMAL]))),
        createDocument(
            chartOf(
                range(400).map((at): Note => [10 * SECOND + Math.floor(at / 4) * 60_000, (at % 4) * 2, NORMAL]),
                [],
                250,
            ),
        ),
    ]
}

type Skill = { miss: number; good: number; great: number; late: number; spread: number; weak: (note: Note, at: number, notes: Note[]) => number }

const SPEED = { hispeed: 2.5, constant: false, lane_cover: 0.2, lift: 0, hidden: 0, offset_ms: -3, auto_offset: false, green_ms: 801, green: 481 }
const GAUGE_BOUNDS = [
    { min: 2, max: 100, border: 60 },
    { min: 2, max: 100, border: 80 },
    { min: 0, max: 100, border: 0 },
]

/** A run of a chart by a player who misses more where a note is hard. */
const createTrace = (seed: number, chart: Chart, skill: Skill, options: Record<string, unknown> = {}) => {
    const random = createRandom(seed * 7919)
    const notes = chart.notes.filter(([, , kind]) => kind !== MINE)
    const lastMs = Math.ceil((notes.at(-1)?.[0] ?? 0) / 1000)
    const states = notes.map((note, at) => {
        if (note[2] === LONG_END) return 0
        const roll = random() / skill.weak(note, at, notes)
        if (roll < skill.miss) return random() < 0.6 ? 5 : 4
        if (roll < skill.miss + skill.good) return 3
        return roll < skill.miss + skill.good + skill.great ? 2 : 1
    })
    const errors = states.map((state) => (state === 0 || state === 5 ? 0 : Math.round((random() + random() - 1) * state * skill.spread - skill.late)))
    let level = 100
    let next = 0
    const samples = range(Math.floor(lastMs / 500) + 2).map((sample) => {
        for (; next < notes.length && (notes[next]?.[0] ?? 0) <= sample * 500_000; next += 1)
            level = Math.min(100, Math.max(0, level + (states[next] === 5 ? -6.1 : states[next] === 4 ? -3.3 : 0.16)))
        return Math.fround(level)
    })
    return {
        format: 'rbms-trace',
        version: 1,
        score_id: `score_${seed}`,
        chart: { md5: 'a'.repeat(32), sha256: 'b'.repeat(64) },
        mode: 'BEAT_7K',
        lntype: 0,
        random: 'Off',
        auto_lanes: [] as boolean[],
        notes: {
            time_us: notes.map(([time]) => time),
            lane: notes.map(([, lane]) => lane),
            kind: notes.map(([, , kind]) => kind),
            state: states,
            err_us: errors,
        },
        empty_poors: { time_us: range(seed % 4).map((at) => (at + 3) * 1_234_567), lane: range(seed % 4) },
        gauge: {
            interval_ms: 500,
            selected: 2,
            series: [samples.map((value) => Math.max(2, value / 3)), samples.map((value) => Math.max(2, value - 11)), samples],
        },
        gauge_bounds: GAUGE_BOUNDS,
        failed_at_ms: null as number | null,
        play_time_ms: lastMs + 1000,
        speed: { start: SPEED, end: { ...SPEED, green: 300, green_ms: 500 }, changes: [] as object[] },
        tempo: chart.tempo,
        ...options,
    }
}

type Trace = ReturnType<typeof createTrace>
type Run = { trace: Trace; pattern?: object; training?: object[]; chart_sha256?: string }

const steady: Skill = { miss: 0.03, good: 0.05, great: 0.25, late: 0, spread: 9000, weak: () => 1 }
const isTight = ([time]: Note, at: number, notes: Note[]) => time - (notes[at - 1]?.[0] ?? 0) < 70_000

/** Runs of one player. What is hard for them shows in most, but not in the same way. */
const createPlayerRuns = (): Run[] =>
    range(14).map((at) => {
        const chart = createChart(100 + at, 26, { isSoflan: at % 2 === 0, bpm: 120 + at * 9 })
        const skill: Skill = {
            miss: 0.02 + at * 0.004,
            good: 0.05,
            great: 0.2 + (at % 3) * 0.05,
            late: 2500 - at * 90,
            spread: 8000 + at * 500,
            weak: (note, index, notes) => (note[1] === SCRATCH ? 4 : 1) * (isTight(note, index, notes) ? 3 : 1) * (note[1] === 0 ? 0.5 : 1),
        }
        const isAuto = at === 5 || at === 9
        const trace = createTrace(at + 1, isAuto ? { ...chart, notes: chart.notes.filter(([, lane]) => lane !== SCRATCH) } : chart, skill, {
            auto_lanes: isAuto ? range(8).map((lane) => lane === SCRATCH) : [],
            random: ['Off', 'Mirror', 'Random'][at % 3],
        })
        return { trace }
    })

const createHits = (times: number[], errors: number[], states: number[], lanes: number[] = times.map((_, at) => at % 7)) => ({
    time_us: times,
    lane: lanes,
    kind: times.map(() => NORMAL),
    state: states,
    err_us: errors,
})

const createEdgeRuns = (): Run[] => {
    const chart = createChart(7, 12, { isSoflan: true, hasMines: true })
    const base = createTrace(21, chart, steady)
    const pattern = createDocument(chart)
    const small = (options: Record<string, unknown>) => ({ ...createTrace(22, chartOf([[SECOND, 0, NORMAL]], [point(0, 150)]), steady), ...options })
    const curve = (values: number[], interval_ms = 500, bounds = GAUGE_BOUNDS) => ({
        gauge: { interval_ms, selected: 0, series: [values, values, values] },
        gauge_bounds: bounds,
    })
    const errors = [-1, 0, -3, -2, -1500, -500, 500, 1500, 150_999, 151_000, -150_999, -151_000, 2, -7, 1, -999]
    const isScratch = range(8).map((lane) => lane === SCRATCH)
    const withoutScratch = { ...chart, notes: chart.notes.filter(([, lane]) => lane !== SCRATCH) }
    const auto = createTrace(23, withoutScratch, steady, { auto_lanes: isScratch })
    return [
        { trace: base, pattern },
        { trace: base, pattern, chart_sha256: 'c'.repeat(64) },
        { trace: auto, pattern },
        { trace: { ...auto, random: 'AllScratch' }, pattern },
        {
            trace: { ...auto, random: 'AllScratch', notes: { ...auto.notes, time_us: auto.notes.time_us.map((time, at) => (at ? time : time + 1)) } },
            pattern,
        },
        { trace: { ...auto, auto_lanes: [] }, pattern },
        { trace: small({ mode: 'BEAT_14K' }) },
        { trace: small({ notes: createHits([], [], []), play_time_ms: 0, tempo: [] }) },
        { trace: small({ notes: createHits([5 * SECOND], [-1], [2]), play_time_ms: 0 }) },
        // Errors whose means end in a half on either side of zero.
        ...range(8).map((at) => ({
            trace: small({
                notes: createHits([SECOND, 9 * SECOND], errors.slice(2 * at, 2 * at + 2), [1 + (at % 4), 2], [3, 3]),
                play_time_ms: 10_000,
            }),
        })),
        {
            trace: small({
                // Not in order, and on lanes that seven keys do not have.
                notes: createHits(
                    range(48).map((at) => ((at * 29) % 48) * 180_000),
                    range(48).map((at) => ((at * 7919) % 90_001) - 45_000),
                    range(48).map((at) => [1, 2, 3, 4, 5, 5, 1, 0][at % 8] ?? 0),
                    range(48).map((at) => [7, 12, 0, 8, 3, 63, 6, 1][at % 8] ?? 0),
                ),
                empty_poors: { time_us: [-1, -9_000_000_000, 0, 5 * SECOND, Number.MAX_SAFE_INTEGER], lane: [0, 1, 2, 3, 4] },
                play_time_ms: 9001,
                tempo: [point(4, 300, 200_000), point(0, 150), point(4, 75), point(6, 75, 0, 0.5), point(7, 75)],
                speed: {
                    start: SPEED,
                    end: SPEED,
                    changes: [
                        { t_ms: 7000, field: 'green', value: 300 },
                        { t_ms: 6999, field: 'hispeed', value: 1.5 },
                        { t_ms: 3999, field: 'hispeed', value: 2 },
                        { t_ms: 4000, field: 'lane_cover', value: 0.1 },
                    ],
                },
            }),
            training: [
                { index: 0, kind: 'trill', focus_key: 'tag:trill', from_us: 0, to_us: 3_333_333 },
                { index: 1, kind: 'rest', focus_key: 'warmup', from_us: 3_333_333, to_us: 3_333_333 },
                { index: 2, kind: 'jack', focus_key: 'tag:jack', from_us: 3_333_333, to_us: 9_000_999 },
            ],
        },
        { trace: small({ notes: createHits([1, 2], [Number.MAX_SAFE_INTEGER, Number.MIN_SAFE_INTEGER], [2, 3], [1, 1]) }), training: [] },
        // Times that are as far from one change of the tempo as from the next, or that begin the last third, and more runs of misses than are listed.
        {
            trace: small({
                notes: createHits(
                    range(90).map((at) => at * 250_000 + 5 * SECOND),
                    range(90).map((at) => at * 100 - 4500),
                    range(90).map((at) => (at % 8 < 3 + (at > 60 ? 1 : 0) ? 5 : 1 + (at % 2))),
                ),
                play_time_ms: 30_000,
                tempo: [point(0, 150), point(10, 200), point(14, 150)],
            }),
        },
        // Notes that come all at once.
        {
            trace: small({
                notes: createHits(
                    range(300).map((at) => 20 * SECOND + Math.floor(at / 3) * 9000),
                    range(300),
                    range(300).map((at) => 1 + (at % 41 === 0 ? 4 : at % 2)),
                ),
                play_time_ms: 60_000,
            }),
        },
        ...[
            { ...curve([100, 100, 100, 95, 88, 80, 80, 80, 80, 80, 80, 80, 80, 80, 80, 80, 80, 80, 80, 80, 80, 60, 60]) },
            { ...curve([100, 85.3, 85.3, 100, 85, 100, 84.99995, 100, 20, 30, 10, 30, 10]), play_time_ms: 6400 },
            { ...curve([50, 20, 0, 0, 0]), failed_at_ms: 999 },
            { ...curve([50, 20, 0, 0, 0]), failed_at_ms: 0 },
            { ...curve([50, 20, 0, 0, 0]), failed_at_ms: -1200 },
            { ...curve([50, 20, 0, 0, 0]), failed_at_ms: 1_000_000 },
            { ...curve([]), failed_at_ms: null },
            { ...curve([1, 50, 2], 333, GAUGE_BOUNDS.slice(0, 1)) },
            {
                ...curve([90, 10, 90], 9000, [
                    { min: 0, max: 0, border: 0 },
                    { min: 100, max: 0, border: 80 },
                ]),
            },
            { ...curve([3.00005, 2.99995, 0.00005], 700), gauge: { interval_ms: 700, selected: 9, series: [[3.00005], [0.12345], [-0.00005]] } },
        ].map((options) => ({ trace: small({ notes: createHits([SECOND, 2 * SECOND], [5, 5], [1, 1]), ...options }) })),
        {
            trace: {
                ...base,
                notes: { ...base.notes, state: base.notes.state.map((state, at) => (at > 60 ? 0 : state)) },
                ...curve([100, 40, 90, 30]),
            },
        },
        // Drops that share notes, some of which lie where a drop begins or ends. The notes are not in order.
        {
            trace: small({
                notes: createHits(
                    range(300).map((at) => ((at * 77) % 300) * 20_000 + (at % 3)),
                    range(300).map((at) => at * 50 - 7000),
                    range(300).map((at) => [1, 2, 5, 1, 3, 4, 0][at % 7] ?? 0),
                    range(300).map((at) => (at * 5) % 8),
                ),
                play_time_ms: 7000,
                ...curve(
                    range(45).map((at) => (at % 2 ? 20 : 100)),
                    100,
                ),
            }),
        },
        // Numbers that are too large to be rounded.
        ...[
            [1e305, 0, 0],
            [0, 1e305],
        ].map((values) => ({ trace: small(curve(values, 500, [{ min: 0, max: 1e305, border: 0 }])) })),
    ]
}

const CONTRACT_TRACES = [
    'normal',
    'random',
    'scratch-auto',
    'abandoned',
    'failed',
    'bad',
    'empty-poor-exceeds-poor',
    'long-note',
    'charge-note',
    'hell-charge-note',
    'popn-9k',
]

/** The runs of the player come first, since the profiles name them by their place. */
const createRuns = async () => {
    const { traceUploadSchema } = (await load('src/server/dto/trace.ts')) as unknown as { traceUploadSchema: { parse: (trace: unknown) => Trace } }
    const contracts = await Promise.all(CONTRACT_TRACES.map((name) => readContract(`client-requests/trace-${name}.json`)))
    return [...createPlayerRuns(), ...contracts.map((trace): Run => ({ trace })), ...createEdgeRuns()].map((run) => ({
        ...run,
        trace: traceUploadSchema.parse(run.trace),
    }))
}

const analyzeRun = (analyzeTrace: (input: object) => { summary: object }, { trace, pattern, training, chart_sha256 }: Run) =>
    analyzeTrace({ trace, chartSha256: chart_sha256 ?? trace.chart.sha256, pattern: pattern ?? null, training: training ?? null }).summary

type Play = { run: number; chart_sha256: string; played_at: number; is_training: boolean; scratch_auto?: boolean; metrics?: object }
type Profile = { plays: Play[]; window: Record<string, number>; keys: string[] }

const WINDOW = { from_ms: NOW - 90 * DAY_MS, to_ms: NOW, recent_from_ms: NOW - 30 * DAY_MS, days: 90, stale: 3 }
const KEYS = [
    'tag:trill',
    'tag:dense',
    'density:limit',
    'density:sustained',
    'fatigue',
    'timing:stream',
    'lane:S',
    'warmup',
    'tag:trill',
    'bp_context:dense',
]
const hashOf = (index: number) =>
    String((index * 37) % 1000)
        .padStart(3, '0')
        .padEnd(64, 'c')

const cell = (notes: number, ex_score: number, bp = 0) => ({ notes, ex_score, bp, fast: 0, slow: 0 })
const tally = (pgreat: number, good: number) => {
    const none = { pgreat: 0, great: 0, good: 0, bad: 0 }
    const notes = pgreat + good
    return { ...none, pgreat, good, poor: 0, fast: none, slow: none, notes, ex_score: 2 * pgreat, ex_ratio: notes ? pgreat / notes : null }
}
const moments = (n: number, err: number) => ({
    ...{ n, sum_us: n * err, sumsq_ms2: n * (err / 1000) ** 2 },
    ...{ fast_n: err >= 0 ? n : 0, fast_sum_us: err >= 0 ? n * err : 0, slow_n: err < 0 ? n : 0, slow_sum_us: err < 0 ? n * err : 0 },
})
const NO_RUNS = { histogram: { '1': 0, '2': 0, '3-4': 0, '5-9': 0, '10+': 0 }, longest: 0, runs: [], context_tags: {}, context_notes: 0 }
const NO_CELL = cell(0, 0)

/** Figures of which each profile below sets the ones it is about. */
const BLANK = {
    ...{ overall: tally(320, 80), by_tag: {}, by_lane: {}, by_nps: {}, timing_by_tag: {}, timing_by_lane: {}, by_hand: {}, timing_by_hand: {} },
    ...{ by_combo: {}, by_tag_solo: {}, by_bpm_band: {}, soflan_phase: { events: 0, before: NO_CELL, after: NO_CELL, settled: NO_CELL } },
    ...{ fatigue: { first_third_ex_ratio: null, last_third_ex_ratio: null, delta: null }, bp_runs: NO_RUNS },
    ...{ gauge_drop_contexts: [], gauge_drop_tag_totals: {}, gauge_drop_notes: 0 },
}

const playOf = (index: number, metrics: object, options: Partial<Play> = {}): Play => ({
    ...{ run: 0, chart_sha256: hashOf(index), played_at: NOW - DAY_MS, is_training: false, metrics: { ...BLANK, ...metrics } },
    ...options,
})
const bins = (entries: [string, number, number][], notes = 50) =>
    Object.fromEntries(entries.map(([key, ex_score, bp]) => [key, { ...cell(notes, ex_score, bp), burst: NO_CELL, sustained: NO_CELL }]))

const createProfiles = (): Profile[] => {
    const real = (count: number, charts: number, options: (at: number) => Partial<Play> = () => ({})) =>
        range(count).map((at): Play => ({
            run: at % 14,
            chart_sha256: hashOf(at % charts),
            played_at: NOW - at * DAY_MS,
            is_training: false,
            ...options(at),
        }))
    const trills = (shares: number[], notes = 100, options: Partial<Play> = {}) =>
        shares.map((share, at) => playOf(at, { by_tag: { trill: tally(Math.round(share * notes), notes - Math.round(share * notes)) } }, options))
    const curves = (entries: [string, number, number][], options: Partial<Play> = {}) =>
        range(5).map((at) => playOf(at, { by_nps: bins(entries) }, options))
    const old = { played_at: NOW - 60 * DAY_MS }
    const plays: Play[][] = [
        real(14, 14),
        real(14, 14).toReversed(),
        real(90, 23),
        real(300, 61, (at) => ({ is_training: at % 9 === 0, played_at: NOW - at * DAY_MS * 0.29 })),
        real(30, 30, (at) => ({ scratch_auto: at % 2 === 0 })),
        real(6, 2),
        [],
        range(11).map((at) => ({ run: 14 + at, chart_sha256: hashOf(at), played_at: NOW - at * DAY_MS * 9, is_training: at > 8 })),
        range(20).map((at) => ({ run: 25 + at, chart_sha256: hashOf(at), played_at: NOW - at * DAY_MS * 4, is_training: false })),
        trills([0.5, 0.52, 0.48, 0.51, 0.49, 0.5]),
        trills([0.6, 1, 0.7, 0.95, 0.75, 0.85]),
        // The same everywhere, so that nothing is known about how much it varies.
        trills([0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5]),
        trills(
            range(20).map((at) => 0.9 + (at % 3) * 0.01),
            150,
        ),
        [...trills([0.5, 0.52, 0.48, 0.51, 0.49]), ...trills([0.7, 0.71, 0.7, 0.71, 0.7], 100, old)],
        [
            ...curves([
                ['4', 90, 0],
                ['8', 88, 1],
                ['12', 85, 2],
                ['16', 75, 5],
                ['20', 60, 8],
            ]),
            ...curves(
                [
                    ['4', 90, 0],
                    ['8', 90, 0],
                    ['12', 70, 0],
                ],
                old,
            ),
        ],
        curves([
            ['4', 90, 5],
            ['8', 90, 5],
            ['12', 90, 5],
        ]),
        curves([
            ['32', 70, 0],
            ['36', 90, 2],
            ['39', 91, 1],
            ['40+', 60, 9],
        ]),
        curves([
            ['0', 80, 0],
            ['1', 85, 0],
            ['5', 85, 3],
            ['7', 90, 3],
            ['9', 40, 3],
        ]),
        range(6).map((at) =>
            playOf(at, {
                by_tag: { chord_2: tally(75 + at, 25 - at), trill: tally(75 - at, 25 + at), stream: tally(40, 10) },
                by_combo: { 'chord_2+trill': cell(100, 120 + (at % 2), 3), 'trill+dense': cell(90, 171 + (at % 3), 1) },
                by_hand: { left: cell(200, 300), right: cell(200, 340) },
                timing_by_hand: { left: moments(200, 333), right: moments(200, -334) },
                timing_by_tag: { trill: moments(100, 3000 + at * 100), stream: moments(100, 200 * at), jack: moments(100, -2500.5) },
                bp_runs: { ...NO_RUNS, context_tags: { trill: 10 + (at % 2), stream: 8, scratch_run: 9 }, context_notes: 20, longest: at },
                gauge_drop_tag_totals: { trill: 6, chord_2: 7 + at },
                gauge_drop_notes: 9 + at,
                soflan_phase: { events: 2, before: cell(100, 180), after: cell(100, 120 + at), settled: cell(100, 170 + at) },
                fatigue: { first_third_ex_ratio: 0.85, last_third_ex_ratio: 0.75, delta: -0.1 - at * 0.005 },
                by_bpm_band: { '150-179': cell(400, 640) },
                by_nps: {
                    '10': { ...cell(120, 190), burst: cell(60, 105 + at), sustained: cell(60, 90) },
                    '11': { ...cell(20, 30), burst: cell(9, 9), sustained: cell(9, 12) },
                },
            }),
        ),
        // Weaknesses of the same severity.
        range(6).map((at) =>
            playOf(at, {
                by_tag: { chord_2: tally(50 + at, 50 - at), stair: tally(50 + at, 50 - at) },
                by_tag_solo: { stair: cell(100, 100 + 2 * at) },
            }),
        ),
    ]
    return plays.map((entries) => ({ plays: entries, window: WINDOW, keys: KEYS }))
}

const weaknessKeys = async () => {
    const [{ PATTERN_TAGS }, { COMBO_TAGS }] = (await Promise.all([loadAnalysis('pattern-tags'), loadAnalysis('tag-combos')])) as unknown as [
        { PATTERN_TAGS: string[] },
        { COMBO_TAGS: string[] },
    ]
    return [
        ...['tag', 'solo', 'timing', 'bp_context', 'gauge_context', 'lane'].flatMap((kind) => PATTERN_TAGS.map((tag) => `${kind}:${tag}`)),
        ...COMBO_TAGS.flatMap((first) => COMBO_TAGS.map((second) => `combo:${first}+${second}`)),
        ...[...'012345678S', 's'].map((lane) => `lane:${lane}`),
        ...['left', 'right', 'shared', 'scratch', 'both'].map((hand) => `hand:${hand}`),
        ...['<120', '120-149', '150-179', '180-209', '210+', '210'].map((band) => `bpm:${band}`),
        ...['soflan:after', 'soflan:settled', 'soflan:before', 'density:limit', 'density:sustained', 'density:burst'],
        ...[
            'fatigue',
            'fatigue:',
            'FATIGUE',
            '',
            ':',
            'tag:',
            'tag',
            'tag:trill:trill',
            ' tag:trill',
            'combo:trill',
            'combo:trill+dense+dense',
            'combo:mine_near+trill',
        ],
        `tag:${'x'.repeat(70)}`,
    ]
}

const STATISTICS: { name: string; input: unknown[] }[] = [
    ...[0.1, 0.25, 0.5, 1, 1.5, 2, 9.75, 60, 150.5].map((x) => ({ name: 'logGamma', input: [x] })),
    ...[
        [0, 1, 1],
        [1, 2, 3],
        [0.2, 2, 0.5],
        [0.9, 2, 0.5],
        [0.5, 30, 0.5],
        [0.999, 149.5, 0.5],
        [1e-9, 0.5, 0.5],
    ].map((input) => ({ name: 'regularizedIncompleteBeta', input })),
    ...[-8, -2.5, -0.1, 0, 0.7, 2.015, 12.706, 60].flatMap((t) => [1, 4, 22, 300].map((df) => ({ name: 'twoSidedTPValue', input: [t, df] }))),
    ...[[0.01, 0.04, 0.03, 0.005], [0.5, 0.5, 0.02, 0.02, 0.1], [], [1], [0.05, 0.1]].map((p) => ({ name: 'benjaminiHochberg', input: [p, 0.1] })),
    ...['increasing', 'decreasing'].flatMap((direction) => [
        { name: 'isotonicRegression', input: [[1, 3, 2, 2, 5, 4.5, 0.1], [1, 2, 3, 4, 5, 6, 7], direction] },
        { name: 'isotonicRegression', input: [[0.9, 0.88, 0.89, 0.7], [0, 0, 0, 1], direction] },
        {
            name: 'firstCrossingOf',
            input: [
                [
                    { x: 5, y: 0.9 },
                    { x: 9, y: 0.88 },
                    { x: 15, y: 0.6 },
                ],
                0.7767,
                direction,
            ],
        },
        { name: 'firstCrossingOf', input: [[{ x: 5, y: 0.9 }], 0.95, direction] },
    ]),
    ...[
        [],
        [{ value: 0.3, weight: 0 }],
        [{ value: 0.3, weight: 5 }],
        [
            { value: 0.3, weight: 5 },
            { value: 0.3 + 1e-14, weight: 7 },
        ],
        [
            { value: -0.3, weight: 500 },
            { value: -0.21, weight: 71 },
            { value: 0.02, weight: 300 },
        ],
        [
            { value: 4, weight: 1 },
            { value: -4, weight: 1 },
        ],
    ].map((clusters) => ({ name: 'clusterRobustTest', input: [clusters] })),
]

const VALUES: { file: string; name: string; input: unknown[] }[] = [
    ...[0.00005, -0.00005, 0.12345, -0.12345, 1.00005, -1.00015, 2.5, -2.5, 1e-9].flatMap((value) =>
        [0, 1, 4].map((decimals) => ({ file: 'play-cells', name: 'roundToDecimals', input: [value, decimals] })),
    ),
    ...[
        [0, 0],
        [0, 40],
        [40, 40],
        [1333, 2000],
        [77, 600],
    ].map((input) => ({ file: 'sample', name: 'wilsonInterval', input })),
    ...[
        [10, 2000],
        [9, 2000],
        [10, 1999],
    ].map(([plays, notes]) => ({ file: 'sample', name: 'timingEvidence', input: [{ plays, notes }] })),
    ...[500, 1000.4, 0, 0.83333, 799.5].map((time) => ({ file: 'play-metrics', name: 'describeGreenNumber', input: [time] })),
    ...[[], [-1], [-1, 0], [-3, -2, -2, 7], [-2500, -500, 500, 1500, 200_000], [150_999, 151_000, -150_999, -151_000]].map((errors) => ({
        file: 'play-metrics',
        name: 'summarizeTiming',
        input: [errors],
    })),
    ...[
        null,
        [],
        { nps: { p50_2s: 1, p90_2s: 2.5, max_2s: 3, max_8s: 2, sustained_s: 0 }, combos: { 'chord_2+dense': 0.5 }, bpm_main_band: '210+', more: 1 },
        { nps: { p50_2s: 1, p90_2s: 2.5, max_2s: 3, max_8s: 2 }, combos: {}, bpm_main_band: '210+' },
        { nps: { p50_2s: 'x', p90_2s: 2.5, max_2s: 3, max_8s: 2, sustained_s: 0 }, combos: {}, bpm_main_band: '210+' },
        { nps: { p50_2s: 1, p90_2s: 2.5, max_2s: 3, max_8s: 2, sustained_s: 0 }, combos: { jack: null }, bpm_main_band: '210+' },
        { nps: { p50_2s: 1, p90_2s: 2.5, max_2s: 3, max_8s: 2, sustained_s: 0 }, combos: {}, bpm_main_band: '210' },
    ].map((features) => ({ file: 'chart-features', name: 'readChartFeatureExtras', input: [features] })),
]

export const ANALYSIS_GOLDEN = [
    {
        name: 'analysis-chart-features',
        file: `${ANALYSIS_DIR}/chart-features.ts`,
        inputs: createDocuments,
        call: async ({ computeChartFeatures, toPatternInput }: Exports, document: object) => {
            const [{ classifyPattern }, { localDensitiesOf }] = await Promise.all([loadAnalysis('pattern-tags'), loadAnalysis('local-density')])
            const input = toPatternInput?.(document)
            return {
                features: computeChartFeatures?.(document),
                tags: classifyPattern?.(input).map((tags: string[]) => tags.join(' ')),
                densities: localDensitiesOf?.(input.notes).map(({ nps2, nps8, context }: Record<string, unknown>) => [nps2, nps8, context]),
            }
        },
    },
    {
        name: 'analysis-trace-summary',
        file: TRACE_FILE,
        inputs: createRuns,
        // As it is stored, where a number that is too large has become `null`.
        call: ({ analyzeTrace }: Exports, run: Run) => JSON.parse(JSON.stringify(analyzeRun(analyzeTrace as never, run))),
    },
    {
        name: 'analysis-weakness-profile',
        file: `${ANALYSIS_DIR}/weakness-profile.ts`,
        inputs: createProfiles,
        call: async ({ computeWeaknessProfile, measureProfileKeys }: Exports, { plays, window, keys }: Profile) => {
            const [{ analyzeTrace }, { aggregateTagEvidence }, runs] = await Promise.all([load(TRACE_FILE), loadAnalysis('sample'), createRuns()])
            const summaries = runs.map((run) => JSON.parse(JSON.stringify(analyzeRun(analyzeTrace as never, run))))
            const entries = plays.map(({ run, scratch_auto, metrics, ...play }) => {
                const summary = summaries[run]
                return {
                    chartSha256: play.chart_sha256,
                    playedAt: play.played_at,
                    isTraining: play.is_training,
                    summary: {
                        ...summary,
                        scratch_auto: scratch_auto ?? summary.scratch_auto,
                        metrics: summary.metrics && { ...summary.metrics, ...metrics },
                    },
                }
            })
            const { from_ms, to_ms, recent_from_ms, days, stale } = window
            const range = { fromMs: from_ms, toMs: to_ms, recentFromMs: recent_from_ms, days, stale }
            const samples = entries.flatMap(({ summary }) =>
                summary.metrics ? [{ scratchAuto: summary.scratch_auto, overall: summary.metrics.overall, byTag: summary.metrics.by_tag }] : [],
            )
            return {
                profile: computeWeaknessProfile?.(entries, range),
                measured: measureProfileKeys?.(entries, range, keys),
                evidence: aggregateTagEvidence?.(samples),
            }
        },
    },
    {
        name: 'analysis-weakness-key',
        file: `${ANALYSIS_DIR}/weakness-key.ts`,
        inputs: weaknessKeys,
        call: async ({ parseWeaknessKey, isFolderSelectableKind }: Exports, key: string) => {
            const { trainingKindsOfKey } = await load('src/server/service/domain/training/training-constants.ts')
            const parsed = parseWeaknessKey?.(key)
            return parsed && { ...parsed, is_folder_selectable: isFolderSelectableKind?.(parsed.kind), training_kinds: trainingKindsOfKey?.(key) }
        },
    },
    {
        name: 'analysis-statistics',
        file: `${ANALYSIS_DIR}/profile-stats.ts`,
        inputs: () => STATISTICS,
        call: (functions: Exports, { name, input }: (typeof STATISTICS)[number]) => functions[name]?.(...input),
    },
    {
        name: 'analysis-values',
        file: `${ANALYSIS_DIR}/play-cells.ts`,
        inputs: () => VALUES,
        call: async (_: Exports, { file, name, input }: (typeof VALUES)[number]) => (await loadAnalysis(file))[name]?.(...input),
    },
]
