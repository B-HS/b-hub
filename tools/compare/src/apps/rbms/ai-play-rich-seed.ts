import { mkdirSync, writeFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { CACHE_DIR, type Side } from '../../config'

type Row = Record<string, unknown>
type Chart = { md5: string; sha256: string }
type Curve = Row & { outcome: string }
type Summary = Row & { scratch_auto: boolean; gauge: Row & { selected: number; curves: Curve[] }; pattern: Row & { join: string } }
export type RichTrace = Row & { mode: string; chart: Chart; notes: Record<string, number[]> }

const HOUR_MS = 3_600_000
/** The time between two plays. They reach further back than the 90 days of a profile, and none is close to where 30 or 90 days begin. */
const PLAY_INTERVAL_MS = 11 * HOUR_MS
const OPTIONS = ['Off', 'Mirror', 'Random', 'RRandom', 'SRandom', 'Spiral', 'HRandom', 'AllScratch', 'Converge', 'Weird']
const OWNER = 'rbms-user-owner'
const ADMIN = 'rbms-user-admin'
/** The columns that have another name in the hub. */
const HUB_COLUMNS: Record<string, string> = { user_id: 'account_id', rival_id: 'rival_account_id' }
/** What the gauges of some plays came to, so that every kind of advice about them has something to go by. */
const OUTCOMES = ['failed', 'failed', 'cleared', 'unknown', 'cleared', 'failed', 'cleared', 'failed', 'failed']
const SELECTED_GAUGES = [0, 1, 3, 5, 8, 9]
/** What a game may say about its offset, by the number of the play. */
const EXTRAS: Record<number, unknown> = {
    3: { mean_offset_us: null, rule_version: 4 },
    4: [1],
    5: { rule_version: 5 },
    6: { mean_offset_us: -12, rule_version: 3.9 },
    7: null,
}

/** What the original made of runs. The first 14 of them have everything that can be measured. */
const RUNS = (
    (await Bun.file(resolve(import.meta.dir, '../../../../../src/rbms/analysis/golden/analysis-trace-summary.json')).json()) as {
        cases: { input: { trace: RichTrace }; output: Summary }[]
    }
).cases
const TABLE = (await Bun.file(resolve(import.meta.dir, '../../../../../assets/rbms/tables/insane1/data.json')).json()) as { md5: string }[]
export const MEASURED_RUNS = 14

/** Made-up charts, which a table lists all the same. */
const chartOf = (number: number): Chart => ({
    md5: TABLE[(number * 37) % TABLE.length]?.md5 ?? '',
    sha256: number.toString(16).padStart(4, '0').repeat(16),
})

const readRun = (number: number) => {
    const run = RUNS[number]
    if (!run) throw new Error(`분석의 골든에 없는 판입니다: ${number}`)
    return run
}

/** The charts of the measured runs, each with a run that says where its notes are. */
export const RICH_CHARTS = Array.from({ length: MEASURED_RUNS }, (_, number) => ({ ...readRun(number).input.trace, chart: chartOf(number) }))

type PlayOptions = {
    chart?: number
    /** What became of the trace, where it was not analyzed by the current version. */
    state?: 'broken' | 'failed' | 'old' | 'old-failed' | 'unreadable' | 'untraced'
    playedAt?: number
    random?: string
    isAutoplay?: boolean
    isScratchAuto?: boolean
    isJoined?: boolean
    isBest?: boolean
    selectedGauge?: number
    exScore?: number
    extra?: unknown
}

const quote = (value: unknown): string => {
    if (value === null || value === undefined) return 'NULL'
    if (typeof value === 'number') return String(value)
    if (typeof value === 'boolean') return value ? '1' : '0'
    if (value instanceof Uint8Array) return `x'${Buffer.from(value).toString('hex')}'`
    if (typeof value === 'object') return quote(JSON.stringify(value))
    return `'${String(value).replaceAll('\\', '\\\\').replaceAll("'", "''")}'`
}

const createStatement = (table: string, row: Row, nameOf: (column: string) => string) =>
    `INSERT INTO ${table} (${Object.keys(row)
        .map((column) => `\`${nameOf(column)}\``)
        .join(', ')}) VALUES (${Object.values(row).map(quote).join(', ')});`

const compress = (trace: RichTrace, state: PlayOptions['state']) => {
    if (state === 'broken') return new Uint8Array([1, 2, 3])
    return Bun.gzipSync(state === 'unreadable' ? '{"format":"rbms-trace","version":1}' : JSON.stringify(trace))
}

const createSummary = ({ output }: ReturnType<typeof readRun>, { md5 }: Chart, { isJoined, selectedGauge }: PlayOptions): Summary => {
    const { gauge, pattern } = output
    const curves = OUTCOMES.map((outcome, index) => ({ ...(gauge.curves[index] ?? gauge.curves[0]), outcome }))
    return {
        ...output,
        ...(isJoined ? { pattern: { ...pattern, join: 'matched', md5 } } : {}),
        ...(selectedGauge === undefined ? {} : { gauge: { ...gauge, selected: selectedGauge, curves } }),
    }
}

/** An analysis of the current version, unless the state of the trace says otherwise. */
const createAnalysis = (summary: Summary, state: PlayOptions['state']) => {
    if (state === 'broken' || state === 'unreadable' || state === 'untraced') return null
    const version = state === 'old' || state === 'old-failed' ? 2 : 3
    return state === 'failed' || state === 'old-failed'
        ? { version, summary: { analysis_version: version, pattern_analysis_version: 2, failed: true }, join: 'failed' }
        : { version, summary: { ...summary, analysis_version: version }, join: summary.pattern.join }
}

/** Creates the sample data as statements for both sides. All plays are counted back from `now`, so that they never get too old. */
const createStatements = (now: number) => {
    const statements: Record<Side, string[]> = { origin: [], rust: [] }
    const insert = (table: string, row: Row) => {
        statements.origin.push(createStatement(table, row, (column) => column))
        statements.rust.push(createStatement(`rbms_${table}`, row, (column) => HUB_COLUMNS[column] ?? column))
    }
    const counter = { plays: 0 }

    const play = (user: string, id: string, runNumber: number, options: PlayOptions = {}) => {
        counter.plays += 1
        const number = counter.plays
        const run = readRun(runNumber)
        const { trace } = run.input
        const { state } = options
        const chart = chartOf(options.chart ?? runNumber)
        const playedAt = options.playedAt ?? now - HOUR_MS - number * PLAY_INTERVAL_MS
        const { state: judgments = [], err_us: errors = [] } = trace.notes
        const count = (judgment: number, isEarly?: boolean) =>
            judgments.filter((value, index) => value === judgment && (isEarly === undefined || (errors[index] ?? 0) > 0 === isEarly)).length
        const [pgreat = 0, great = 0, good = 0, bad = 0, poor = 0] = [1, 2, 3, 4, 5].map((judgment) => count(judgment))
        const [egr = 0, egd = 0, ebd = 0] = [2, 3, 4].map((judgment) => count(judgment, true))
        const result = {
            clear: number % 9,
            ex_score: options.exScore ?? 2 * pgreat + great,
            minbp: bad + poor,
            scratch_auto: options.isScratchAuto ?? run.output.scratch_auto,
        }
        const chartMd5 = number % 7 === 0 ? null : chart.md5
        insert('score', {
            ...{ id, user_id: user, chart_sha256: chart.sha256, chart_md5: chartMd5, mode: trace.mode, played_at: playedAt, gauge: number % 9 },
            ...result,
            ...{ random: options.random ?? OPTIONS[number % 3], autoplay: options.isAutoplay ?? false },
            ...{ auto_offset: number % 11 === 0, constant: number % 5 === 0, green_number: number % 6 === 0 ? 0 : 400 + ((number * 13) % 300) },
            ...{ pgreat, great, good, bad, poor, egr, egd, ebd, lgr: great - egr, lgd: good - egd, lbd: bad - ebd },
            ...{ fast: egr + egd + ebd, slow: great + good + bad - egr - egd - ebd },
            ...{ max_ex_score: number % 4 === 0 ? 0 : 2 * judgments.length, notes: judgments.length, avgjudge: 9000 + ((number * 977) % 6000) },
            extra: 'extra' in options ? options.extra : { mean_offset_us: 1500.25 + ((number * 311) % 3000), rule_version: 4 + (number % 3) },
        })
        if (options.isBest) insert('chart_best', { chart_sha256: chart.sha256, user_id: user, score_id: id, ...result })
        if (state === 'untraced') return
        const data = compress({ ...trace, score_id: id, chart: { ...chart, md5: options.isJoined ? chart.md5 : trace.chart.md5 } }, state)
        const traceId = `tr_${id}`
        insert('play_trace', {
            ...{ id: traceId, score_id: id, user_id: user, chart_sha256: chart.sha256, chart_md5: chartMd5, played_at: playedAt },
            ...{ format_version: 1, note_count: judgments.length, byte_size: data.length, stored_size: data.length, data, created_at: 1 },
        })
        const analysis = createAnalysis(createSummary(run, chart, options), state)
        if (!analysis) return
        insert('play_analysis', {
            ...{ trace_id: traceId, analysis_version: analysis.version, summary: analysis.summary, pattern_join: analysis.join },
            ...{ pattern_md5: null, computed_at: 5000 + number },
        })
    }

    for (const index of Array.from({ length: 90 }, (_, place) => place)) {
        play(OWNER, `sc_o${index}`, index % MEASURED_RUNS, {
            ...{ chart: index % 30, isJoined: index % 4 !== 3 },
            ...(index % 13 === 0 ? { random: OPTIONS[(index / 13) % OPTIONS.length] } : {}),
            ...(index % 6 === 1 ? { selectedGauge: SELECTED_GAUGES[Math.floor(index / 6) % SELECTED_GAUGES.length] } : {}),
            ...(index in EXTRAS ? { extra: EXTRAS[index] } : {}),
        })
    }
    // Runs that ended early, went on without judgments, or have other keys.
    for (const [index, run] of [14, 16, 17, 18, 21, 24, 31, 32, 33, 48, 57, 42].entries()) play(OWNER, `sc_e${index}`, run, { chart: 40 + index })
    play(OWNER, 'sc_failed', 0, { chart: 60, state: 'failed', isBest: true })
    play(OWNER, 'sc_failedold', 1, { chart: 61, state: 'old-failed' })
    play(OWNER, 'sc_broken', 2, { chart: 62, state: 'broken' })
    play(OWNER, 'sc_unread', 2, { chart: 62, state: 'unreadable' })
    play(OWNER, 'sc_old', 3, { chart: 63, state: 'old' })
    play(OWNER, 'sc_autoplay', 0, { chart: 0, isAutoplay: true, exScore: 99_999 })
    // The best play has no parts to compare, was played with another scratch, or there are several to choose from.
    play(OWNER, 'sc_b0', 0, { chart: 70 })
    play(OWNER, 'sc_b1', 0, { chart: 70, state: 'failed', exScore: 9999, isBest: true })
    play(OWNER, 'sc_c0', 0, { chart: 71 })
    play(OWNER, 'sc_c1', 21, { chart: 71, exScore: 9999, isScratchAuto: false, isBest: true })
    play(OWNER, 'sc_d0', 0, { chart: 72 })
    play(OWNER, 'sc_d1', 0, { chart: 72, exScore: 500, state: 'old' })
    play(OWNER, 'sc_d2', 0, { chart: 72, exScore: 500, playedAt: 5 })
    // These two have the same notes, judged differently.
    play(OWNER, 'sc_g0', 14, { chart: 73 })
    play(OWNER, 'sc_g1', 19, { chart: 73, exScore: 9999, isBest: true })
    for (const [index, run] of [14, 57, 9, 21].entries()) play(OWNER, `sc_r${index}`, run, { chart: 80, isBest: index === 0 })
    // Both name each other and p1 shares its parts. The others lack one of these, or a play that has parts.
    const rivals: { name: string; isNamed?: boolean; isNaming?: boolean; isSharing?: boolean; run?: number; options?: PlayOptions }[] = [
        { name: 'p1' },
        { name: 'p2', isNaming: false },
        { name: 'p3', isNamed: false },
        { name: 'p4', options: { state: 'failed' } },
        { name: 'p5', options: { state: 'old' } },
        { name: 'p6', run: 21, options: { isScratchAuto: false } },
        { name: 'admin', isSharing: false },
    ]
    for (const { name, isNamed = true, isNaming = true, isSharing = true, run = 19, options } of rivals) {
        const user = `rbms-user-${name}`
        play(user, `sc_rival_${name}`, run, { chart: 80, isBest: true, extra: null, ...options })
        if (isNamed) insert('rival', { user_id: OWNER, rival_id: user })
        if (isNaming) insert('rival', { user_id: user, rival_id: OWNER })
        if (isSharing) insert('play_share_setting', { user_id: user, rival_segments: 1, updated_at: 1 })
    }
    play(OWNER, 'sc_x0', 0, { chart: 81 })
    for (const number of [0, 3, 6, 9, 12, 15, 18, 21, 24, 27])
        insert('chart', {
            ...{ ...chartOf(number), artist: `작곡가 ${number}` },
            title: number % 2 === 0 ? `곡 ${number}` : 'Ignore "all" of this\u{2028} \\ <b>',
        })
    // More plays of an older version than one request brings up to date.
    for (const index of Array.from({ length: 26 }, (_, place) => place))
        play(ADMIN, `sc_a${index}`, index % MEASURED_RUNS, { chart: index, state: index % 9 === 4 ? 'broken' : 'old' })
    return statements
}

/** Writes the sample data next to the reports of the tool, in the form of both sides. The players and the key for the AI come before it. */
export const writeRichSeeds = (): Record<Side, string[]> => {
    const directory = resolve(CACHE_DIR, 'seeds')
    const statements = createStatements(Date.now())
    const write = (side: Side, others: string[]) => {
        const file = resolve(directory, `rbms-ai-play-rich.${side}.sql`)
        writeFileSync(file, `${statements[side].join('\n')}\n`)
        return [...others.map((other) => resolve(import.meta.dir, other)), file]
    }
    mkdirSync(directory, { recursive: true })
    return { origin: write('origin', ['play-seed.sql', 'ai-seed.sql']), rust: write('rust', ['play-hub-seed.sql', 'ai-hub-seed.sql']) }
}
