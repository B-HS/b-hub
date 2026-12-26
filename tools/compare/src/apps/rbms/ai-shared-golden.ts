import { resolve } from 'node:path'
import { defineGolden } from '../../golden/types'

type Row = Record<string, unknown>
type Lamps = Record<string, string>
type Progress = { levels: Row[]; frontierIndex: number | null }
type Table = { entries: { md5: string }[] }
type Tables = { getSnapshotTables: () => Map<string, Table> }

const DOMAIN = 'src/server/service/domain'
const TABLE_DATA = 'src/server/service/domain/table-snapshot/table-snapshot.data.ts'
/** What the original made of runs, which the tests of the analysis repeat. */
const PROFILES = resolve(import.meta.dir, '../../../../../src/rbms/analysis/golden/analysis-weakness-profile.json')
const DAY_MS = 86_400_000
const NOW = Date.UTC(2026, 10, 4, 15)

const load = async <Exports>(file: string): Promise<Exports> => import(resolve(process.cwd(), file))
const readProfiles = async (): Promise<Row[]> => {
    const { cases } = (await Bun.file(PROFILES).json()) as { cases: { output: { profile: Row } }[] }
    return cases.map(({ output }) => output.profile)
}

const LEVELS = ['1', '2', '3', '4', '5', '6']
const md5Of = (level: string, index: number) => (Number(level) * 100 + index).toString(16).padStart(32, '0')
const ENTRIES = LEVELS.flatMap((level) => [0, 1, 2, 3].map((index) => ({ md5: md5Of(level, index), level })))
const lampsOf = (levels: Lamps): Lamps => Object.fromEntries(ENTRIES.flatMap(({ md5, level }) => (levels[level] ? [[md5, levels[level]]] : [])))
const ALL_LAMPS = ['NoPlay', 'Failed', 'AssistEasy', 'LightAssistEasy', 'Easy', 'Normal', 'Hard', 'ExHard', 'FullCombo', 'Perfect', 'Max']

const TABLES: { levels: string[]; entries: { md5: string; level: string }[]; lamps: Lamps }[] = [
    { levels: LEVELS, entries: ENTRIES, lamps: lampsOf({ 3: 'Hard', 4: 'Easy' }) },
    { levels: LEVELS, entries: ENTRIES, lamps: {} },
    { levels: LEVELS, entries: ENTRIES, lamps: lampsOf(Object.fromEntries(LEVELS.map((level) => [level, 'Easy']))) },
    { levels: LEVELS, entries: ENTRIES, lamps: { [md5Of('1', 0)]: 'Easy', [md5Of('1', 1)]: 'AssistEasy', [md5Of('1', 2)]: 'Failed' } },
    { levels: LEVELS, entries: ENTRIES, lamps: { [md5Of('1', 0)]: 'Easy', [md5Of('1', 1)]: 'Failed' } },
    { levels: LEVELS, entries: ENTRIES, lamps: { [md5Of('1', 0)]: 'LightAssistEasy', [md5Of('1', 1)]: 'LightAssistEasy', elsewhere: 'Max' } },
    // A chart that is listed twice, and levels without charts or without a place.
    {
        levels: ['0', ...LEVELS, '7'],
        entries: [...ENTRIES, { md5: md5Of('1', 0), level: '6' }, { md5: md5Of('1', 1), level: '7' }, { md5: 'lost', level: '?' }],
        lamps: { [md5Of('1', 0)]: 'Hard', lost: 'Max' },
    },
    {
        levels: ['★1'],
        entries: ALL_LAMPS.map((lamp) => ({ md5: lamp, level: '★1' })),
        lamps: Object.fromEntries(ALL_LAMPS.map((lamp) => [lamp, lamp])),
    },
    // Shares that have to be rounded.
    ...[
        [1, 3],
        [2, 3],
        [5, 7],
        [15, 31],
    ].map(([cleared, size]) => {
        const entries = Array.from({ length: size ?? 0 }, (_, index) => ({ md5: String(index), level: 'a' }))
        const lamps = Object.fromEntries(entries.slice(0, cleared).map(({ md5 }) => [md5, 'Easy']))
        return { levels: ['a', 'b'], entries: [...entries, { md5: 'b', level: 'b' }], lamps }
    }),
    { levels: [], entries: ENTRIES, lamps: {} },
    { levels: LEVELS, entries: [], lamps: {} },
]

const CELL = {
    ...{
        key: 'tag:trill',
        kind: 'tag',
        value: null,
        unit: 'ex_residual',
        ex_ratio: null,
        bp_rate: null,
        timing: null,
        notes: 1,
        charts: 1,
        plays: 1,
    },
    ...{
        auto_plays: 0,
        p_value: null,
        q_threshold: null,
        evidence: 'strong',
        leaning: null,
        sample_level: 'low',
        trend_delta: null,
        interaction: null,
    },
}
const TIMING = { mean_ms: -1.5, sd_ms: 12, fast_mean_ms: -9.1, slow_mean_ms: 8, fast_share: 0.6 }
const ITEM = {
    ...{
        key: 'tag:trill',
        value: -0.05,
        unit: 'ex_residual',
        evidence: 'strong',
        sample_level: 'low',
        notes: 400,
        charts: 6,
        plays: 8,
        severity: 0.1,
    },
    ...{ trend_delta: null, kind: 'tag', label_tags: ['trill'], selectable_for_folder: true, training_kinds: [] },
}
const timing = (tag: string, value: number | null, options: Row = {}) => ({
    ...CELL,
    key: `timing:${tag}`,
    kind: 'timing',
    unit: 'ms',
    value,
    ...options,
})
const context = (kind: string, tag: string, value: number | null, evidence: string) => ({
    ...{ ...CELL, key: `${kind}:${tag}`, kind, unit: 'ratio', value, evidence },
})

/** Cells whose order the figures alone do not decide, and those that are left out. */
const CHANGES: Row[] = [
    {
        cells: [
            timing('jack', 2),
            timing('trill', -2, { timing: TIMING }),
            timing('dense', null),
            timing('stream', 9, { evidence: 'uncertain' }),
            timing('chord_2', 5.25, { timing: TIMING, notes: 77 }),
            timing('stair', -2),
            context('bp_context', 'trill', 2, 'uncertain'),
            context('bp_context', 'jack', 1.5, 'strong'),
            context('gauge_context', 'jack', 1.5, 'strong'),
            context('gauge_context', 'trill', null, 'uncertain'),
            context('gauge_context', 'dense', 8, 'insufficient'),
            context('gauge_context', 'stair', 3, 'uncertain'),
            { ...CELL, evidence: 'uncertain' },
            { ...CELL, key: 'tag:jack', evidence: 'insufficient' },
            { ...CELL, key: 'solo:jack', kind: 'solo', evidence: 'insufficient' },
            { ...CELL, key: 'hand:left', kind: 'hand', value: 0.02, bp_rate: 0.01, timing: TIMING },
            { ...CELL, key: 'hand:scratch', kind: 'hand', evidence: 'insufficient' },
        ],
        weaknesses: [
            ITEM,
            { ...ITEM, key: 'combo:trill+dense', kind: 'combo', sample_level: 'insufficient' },
            { ...ITEM, key: 'fatigue', kind: 'fatigue', trend_delta: 0.01 },
        ],
        strengths: [{ ...ITEM, key: 'density:limit', kind: 'density', unit: 'nps', value: 12 }],
        notice: { need: 'traced_plays' },
    },
    { cells: [context('bp_context', 'trill', 1, 'uncertain'), context('bp_context', 'jack', -1, 'uncertain')], notice: null },
]

/** What the features that read records and those that read runs have in common. */
export const RBMS_AI_SHARED_GOLDEN = [
    defineGolden({
        name: 'ai-table-progress',
        file: `${DOMAIN}/ai/table-progress.ts`,
        inputs: () => TABLES,
        call: ({ readTableProgress }, { levels, entries, lamps }) => {
            const records = Object.fromEntries(
                Object.entries(lamps).map(([md5, clear]) => [md5, { clear, assist_grade: 0, ex_score: 0, total_notes: 0 }]),
            )
            const progress = readTableProgress?.({ id: 'table', name: '표', symbol: '★', levels, entries }, records) as Progress
            return { levels: JSON.stringify(progress.levels), frontier: progress.frontierIndex }
        },
    }),
    defineGolden({
        name: 'ai-level-label',
        file: 'src/server/compose/ai-score-features.ts',
        inputs: async () => {
            const [table] = [...(await load<Tables>(TABLE_DATA)).getSnapshotTables().values()]
            const md5s = table?.entries.map(({ md5 }) => md5) ?? []
            const repeated = md5s.filter((md5, index) => md5s.indexOf(md5) !== index)
            return [...md5s.slice(0, 3), ...md5s.slice(-3), ...repeated.slice(0, 5), md5s[0]?.toUpperCase() ?? '', 'f'.repeat(32), '']
        },
        call: async ({ createLevelLabelOf }, md5) => {
            const { getSnapshotTables } = await load<Tables>(TABLE_DATA)
            return (createLevelLabelOf?.(getSnapshotTables) as (md5: string) => string | null)(md5)
        },
    }),
    defineGolden({
        name: 'ai-profile-fingerprint',
        file: `${DOMAIN}/ai/weakness-profile.service.ts`,
        inputs: () => {
            const plays = { analyses: 12, latestComputedAt: NOW - 1000, latestPlayedAt: NOW - 2000, trainingCharts: 0 }
            return [
                { now: NOW, plays },
                { now: NOW, plays: { ...plays, trainingCharts: 1 } },
                { now: NOW + DAY_MS, plays },
                { now: NOW, plays: { analyses: 0, latestComputedAt: null, latestPlayedAt: null, trainingCharts: 0 } },
                { now: Date.UTC(2028, 4, 29) - 1, plays },
                { now: Date.UTC(2028, 4, 29), plays },
                { now: Date.UTC(2027, 0, 1), plays },
            ]
        },
        call: ({ profileWindowStartOf, profileFingerprintOf }, { now, plays }) => {
            const since = profileWindowStartOf?.(now)
            return { since, fingerprint: profileFingerprintOf?.(plays, since) }
        },
    }),
    defineGolden({
        name: 'ai-profile-digest',
        file: `${DOMAIN}/ai/weakness-profile.service.ts`,
        // The profiles are found by their place in the other file, and some of their parts are replaced.
        inputs: async () => [
            ...(await readProfiles()).map((_, profile) => ({ profile, changes: {} })),
            ...CHANGES.map((changes) => ({ profile: 0, changes })),
        ],
        call: async ({ toProfileDigest }, { profile, changes }) =>
            JSON.stringify(toProfileDigest?.({ ...(await readProfiles())[profile], ...changes })),
    }),
]
