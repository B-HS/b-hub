import { resolve } from 'node:path'
import { CACHE_DIR, SIDES, type Side } from '../../config'

type Row = Record<string, unknown>
type Play = { run: number; chart_sha256: string; played_at: number }

const RBMS_DIR = resolve(import.meta.dir, '../../../../../src/rbms')
const GOLDEN_DIR = resolve(import.meta.dir, '../../../golden/rbms')
const DAY_MS = 86_400_000
/** When the plays of the golden files were analyzed. */
const GOLDEN_NOW = Date.UTC(2026, 10, 4)
const OWNER = 'rbms-user-owner'
/** A play whose summary has the results of the parts of a training chart. */
const TRAINING_RUN = 42

export const TRAINING_IDS = { full: `tc_${'a'.repeat(32)}`, old: `tc_${'b'.repeat(32)}`, foreign: `tc_${'c'.repeat(32)}` }

const readJson = async <Content>(...path: string[]): Promise<Content> => Bun.file(resolve(...path)).json()
const { cases: profiles } = await readJson<{ cases: { input: { plays: Play[] } }[] }>(GOLDEN_DIR, 'analysis-weakness-profile.json')
const { cases: summaries } = await readJson<{ cases: { output: Row }[] }>(GOLDEN_DIR, 'analysis-trace-summary.json')
const { spec } = await readJson<{ spec: Row & { sections: Row[] } }>(RBMS_DIR, 'synthesis/contract/basic-160.spec.json')
const chart = new Uint8Array(await Bun.file(resolve(RBMS_DIR, 'synthesis/contract/basic-160.bms')).arrayBuffer())

/** Profiles only have the plays of the last weeks, so these move with the calendar. */
const shift = Math.floor((Date.now() - GOLDEN_NOW) / DAY_MS) * DAY_MS
const plays = (profiles[0]?.input.plays ?? []).map((play) => ({ ...play, played_at: play.played_at + shift - DAY_MS }))
const [firstPlay] = plays
if (!firstPlay) throw new Error('골든 파일에 판이 없습니다')

const target = (value: number, unit = 'ex_residual') => ({ value, unit, notes: 900, charts: 12, evidence: 'strong' })
const snapshot = (targets: Row) => ({ profile_version: 1, fingerprint: 'f'.repeat(64), computed_at: 1_767_225_600_000, targets })
const planned = {
    ...{ focus_key: 'warmup', kind: 'stream', weight: 1, lane_hint: 'all', chord_size: 1, scratch_ratio: 0, ln_ratio: 0, bpm_ratio: 1, intent: 'i' },
}
const request = {
    ...{ focus_key: 'auto', intensity: 'push', advice: '조언', description: '설명' },
    plan: { description: '설명', base_bpm: 160, shape: 'flat', level: 0.5, sections: [planned], advice: '조언' },
}
/** The first generator stored less, and laid a slow end. */
const { bounds: _, ...oldSpec } = spec
const oldSections = spec.sections.map(({ actual_rps: _rps, ...section }, index) => (index === 0 ? { ...section, focus_key: 'cooldown' } : section))
const { level: _level, shape: _shape, ...oldPlan } = request.plan

const write = (value: unknown): string => {
    if (typeof value === 'number') return String(value)
    if (value instanceof Uint8Array) return `X'${Buffer.from(value).toHex()}'`
    const text = typeof value === 'string' ? value : JSON.stringify(value)
    return `'${text.replaceAll('\\', '\\\\').replaceAll("'", "''")}'`
}
const insert = (table: string, rows: Row[]) =>
    rows.map((row) => `INSERT INTO ${table} (${Object.keys(row).join(', ')}) VALUES (${Object.values(row).map(write).join(', ')});`).join('\n')

const createChart = (id: string, account: string, sha256: string, patch: Row = {}) => ({
    ...{ id, account, md5: id.slice(3), sha256, title: 'R-BMS Training · 2026-01-01 · PUSH', play_level: 12, bpm: 160, note_count: 300 },
    ...{ length_ms: 58_000, generator_version: 3, spec, request, profile_snapshot: snapshot({}), bms: chart, provider: 'anthropic' },
    ...{ model: 'claude-test', created_at: 1_767_225_600_000 },
    ...patch,
})
const charts = [
    createChart(TRAINING_IDS.full, OWNER, firstPlay.chart_sha256, {
        profile_snapshot: snapshot({ 'density:limit': target(12, 'nps'), 'lane:S': target(-0.05), 'tag:trill': target(0.1), 'tag:stair': target(0) }),
    }),
    createChart(TRAINING_IDS.old, OWNER, 'd'.repeat(64), {
        ...{ spec: { ...oldSpec, generator_version: 1, sections: oldSections }, generator_version: 1, created_at: 1_767_225_500_000 },
        request: { ...request, plan: oldPlan },
    }),
    createChart(TRAINING_IDS.foreign, 'rbms-user-admin', 'e'.repeat(64)),
]

const score = (id: string, chart_sha256: string, played_at: number, patch: Row = {}) => ({
    ...{ id, account: OWNER, chart_sha256, mode: 'BEAT_7K', clear: 5, ex_score: 1234, max_ex_score: 2000, notes: 1000, minbp: 7, random: 'Mirror' },
    ...{ played_at, created_at: '2026-01-02' },
    ...patch,
})
const analyzed = [
    ...plays.map((play, index) => ({ id: `tr_${index}`, run: play.run, chart_sha256: play.chart_sha256, played_at: play.played_at })),
    { id: 'tr_training', run: TRAINING_RUN, chart_sha256: firstPlay.chart_sha256, played_at: firstPlay.played_at - 1000 },
]
const scores = [
    ...analyzed.map(({ id, chart_sha256, played_at }) => score(`sc_${id}`, chart_sha256, played_at)),
    // The highest score has to be guessed from the notes, or cannot be known.
    score('sc_guessed', 'd'.repeat(64), 1_767_225_700_000, { ex_score: 667, max_ex_score: 0, notes: 1000 }),
    score('sc_unknown', 'd'.repeat(64), 1_767_225_800_000, { ex_score: 5, max_ex_score: 0, notes: 0 }),
    score('sc_first', 'd'.repeat(64), 1_767_225_600_000, { ex_score: 1, max_ex_score: 3 }),
    score('sc_other', 'd'.repeat(64), 1_767_225_900_000, { account: 'rbms-user-p1' }),
]

const tables: [string, Row[]][] = [
    ['score', scores],
    ['replay', [{ id: 're_1', account: OWNER, chart_sha256: 'd'.repeat(64), score_id: 'sc_first' }]],
    [
        'play_trace',
        analyzed.map(({ id, chart_sha256, played_at }) => ({
            ...{ id, score_id: `sc_${id}`, account: OWNER, chart_sha256, played_at, format_version: 1, note_count: 1, byte_size: 1 },
            ...{ stored_size: 1, data: 'not gzip', created_at: 1 },
        })),
    ],
    [
        'play_analysis',
        analyzed.map(({ id, run }) => ({
            ...{ trace_id: id, analysis_version: 3, summary: summaries[run]?.output, pattern_join: 'absent', computed_at: 5 },
        })),
    ],
    ['training_chart', charts],
    ['user_folder', [{ id: `uf_${'a'.repeat(30)}`, account: OWNER, name: '훈련곡', description: '', item_count: 1, updated_at: 1_767_225_600_000 }]],
    [
        'user_folder_item',
        [{ folder_id: `uf_${'a'.repeat(30)}`, md5: TRAINING_IDS.full.slice(3), title: '', artist: '', note: '', created_at: '2026-01-02' }],
    ],
]

const PLAY_SEEDS: Record<Side, string> = { origin: 'play-seed.sql', rust: 'play-hub-seed.sql' }
const NAMES: Record<Side, { prefix: string; account: string }> = {
    origin: { prefix: '', account: 'user_id' },
    rust: { prefix: 'rbms_', account: 'account_id' },
}
const createSeed = async (side: Side) => {
    const { prefix, account: column } = NAMES[side]
    const rename = ({ account, ...row }: Row): Row => (account === undefined ? row : { ...row, [column]: account })
    const path = resolve(CACHE_DIR, 'seeds', `training-${side}.sql`)
    await Bun.write(path, tables.map(([table, rows]) => insert(prefix + table, rows.map(rename))).join('\n'))
    return [resolve(import.meta.dir, PLAY_SEEDS[side]), path]
}
const [origin, rust] = await Promise.all(SIDES.map(createSeed))

/** Two charts of the owner and one of somebody else, with enough plays for a profile. The dates depend on today, so the files are written anew. */
export const RBMS_TRAINING_SEEDS: Record<Side, string[]> = { origin: origin ?? [], rust: rust ?? [] }
