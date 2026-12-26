import { resolve } from 'node:path'
import { defineGolden } from '../../golden/types'

type Row = Record<string, unknown>

const PLAN = 'src/server/service/domain/ai/training-plan.service.ts'
const SERVICE = 'src/server/service/domain/training/training.service.ts'
const DTO = 'src/server/dto/training.ts'
/** What the original made of runs, which the tests of the analysis repeat. */
const PROFILES = resolve(import.meta.dir, '../../../../../src/rbms/analysis/golden/analysis-weakness-profile.json')
const NOW = Date.UTC(2026, 10, 4, 12)

const readProfiles = async (): Promise<Row[]> => {
    const { cases } = (await Bun.file(PROFILES).json()) as { cases: { output: { profile: Row } }[] }
    return cases.map(({ output }) => output.profile)
}

const weakness = (key: string, kind: string, training_kinds: string[], patch: Row = {}) => ({
    ...{ key, value: -0.05, unit: 'ex_residual', evidence: 'strong', sample_level: 'medium', notes: 900, charts: 12, plays: 30, severity: 1 },
    ...{ trend_delta: null, kind, label_tags: [], selectable_for_folder: true, training_kinds },
    ...patch,
})
const TAGS = ['trill', 'jack', 'stair', 'stream', 'scratch_solo', 'chord_2', 'chord_3', 'dense', 'soflan']
/** More than are told, a pair for each side of a tag, and some that no chart can train. */
const WEAKNESSES = [
    ...TAGS.map((tag) => weakness(`tag:${tag}`, 'tag', ['stream'])),
    weakness('combo:jack+trill', 'combo', ['jack', 'trill'], { trend_delta: 0.5, value: 12 }),
    weakness('combo:trill+dense', 'combo', ['trill'], { sample_level: 'insufficient' }),
    weakness('combo:chord_2+stair', 'combo', ['chord_stream']),
    weakness('timing:trill', 'timing', []),
    weakness('tag:ln_head', 'tag', ['ln_hold'], { sample_level: 'insufficient', value: null }),
    weakness('fatigue', 'fatigue', ['chord_stream', 'burst']),
]
const STRENGTHS = [10, 1.5, 0, null, -1].map((value, index) => weakness(`lane:${index + 1}`, 'lane', [], { value }))
const CHANGES: Row = { weaknesses: WEAKNESSES, strengths: STRENGTHS }
const HISTORY = [
    { created_at: NOW, focus_keys: ['tag:trill'], kinds: ['stream', 'trill'], result_delta: 0.0312 },
    { created_at: NOW - 1, focus_keys: [], kinds: ['rest'], result_delta: null },
    { created_at: NOW - 2, focus_keys: ['tag:jack', 'fatigue'], kinds: ['jack'], result_delta: -1 },
    { created_at: NOW - 3, focus_keys: ['tag:stair'], kinds: ['stair'], result_delta: 0 },
]
type PlanCase = { profile: number; changes: Row; history: typeof HISTORY; request: { focus_key: string; intensity: string }; frontier: string | null }
const ask = (profile: number, changes: Row, focus_key: string, intensity = 'push', options: Partial<PlanCase> = {}): PlanCase => ({
    ...{ profile, changes, history: [], request: { focus_key, intensity }, frontier: '★12' },
    ...options,
})

const section = (focus_key: string, patch: Row = {}) => ({
    ...{ focus_key, kind: 'stream', weight: 1, lane_hint: 'all', chord_size: 2, scratch_ratio: 0, ln_ratio: 0, bpm_ratio: 1, intent: ' a\tb\n ' },
    ...patch,
})
const PLAN_KEYS = ['tag:trill', 'tag:jack', 'warmup']
const plan = (keys: string[], patch: Row = {}) => ({
    ...{ description: '첫 줄\n둘째 줄', base_bpm: 150.5, level: 1.4, shape: 'dip' },
    sections: keys.map((key) => section(key)),
    advice: '조언\x07 끝',
    ...patch,
})

const REQUESTS = [
    ...['auto', 'tag:trill', 'combo:jack+trill', 'combo:trill+jack', 'fatigue', 'density:limit', 'weird:trill', 'tag:nope', 'Auto', ' auto', ''].map(
        (focus_key) => ({ focus_key, intensity: 'push' }),
    ),
    { focus_key: `tag:${'a'.repeat(61)}`, intensity: 'push' },
    ...['build', 'over', 'max', 'PUSH', null, 1].map((intensity) => ({ focus_key: 'auto', intensity })),
    { focus_key: 'auto', intensity: 'push', extra: 1 },
    { focus_key: 'auto' },
    { intensity: 'push' },
    { focus_key: null, intensity: 'push' },
    { focus_key: ['auto'], intensity: 'push' },
    ['auto', 'push'],
    null,
    'auto',
]

const NOTES = [
    [
        ['warmup', '몸풀기'],
        ['tag:trill', '트릴 연습'],
        ['tag:jack', '잭'],
        ['tag:trill', '다시'],
    ],
    [
        ['warmup', '몸풀기'],
        ['cooldown', '끝'],
    ],
    [
        ['tag:trill', ''],
        ['tag:jack', '둘째'],
    ],
    [['fatigue', '  가\t나  ']],
    [
        ['combo:jack+trill', '😀'.repeat(100)],
        ['cooldown', ''],
    ],
]

type Schema = { safeParse: (value: unknown) => { success: boolean; data?: unknown } }

/** What a plan for a training chart is asked with, which ones are accepted, and what the folder says about the chart. */
export const RBMS_TRAINING_PLAN_GOLDEN = [
    defineGolden({
        name: 'training-plan-digest',
        file: PLAN,
        inputs: async () => [
            ...(await readProfiles()).map((_, profile) => ask(profile, {}, 'auto', ['build', 'push', 'over'][profile % 3])),
            ask(0, CHANGES, 'auto', 'push', { history: HISTORY }),
            ask(0, CHANGES, 'auto', 'build', { history: HISTORY.slice(0, 1), frontier: null }),
            ...['tag:trill', 'tag:jack', 'tag:ln_head', 'combo:jack+trill', 'fatigue', 'timing:trill', 'tag:mine_near'].map((key) =>
                ask(0, CHANGES, key, 'over'),
            ),
            ask(0, { weaknesses: [] }, 'auto'),
            ask(0, { weaknesses: WEAKNESSES.slice(-3, -1) }, 'auto'),
        ],
        call: async ({ trainingPlanDigestOf, trainableWeaknessesOf, focusWeaknessOf }, { profile, changes, history, request, frontier }) => {
            const changed = { ...(await readProfiles())[profile], ...changes }
            const trainable = trainableWeaknessesOf?.(changed) as unknown[]
            const canTrain = request.focus_key === 'auto' ? trainable.length > 0 : focusWeaknessOf?.(changed, request.focus_key) !== null
            return canTrain ? JSON.stringify(trainingPlanDigestOf?.(changed, history, request, { frontierLevel: frontier })) : null
        },
    }),
    defineGolden({
        name: 'training-plan-refine',
        file: PLAN,
        inputs: () => [
            plan(['warmup', 'tag:trill', 'tag:jack']),
            plan(['warmup', 'tag:trill']),
            plan(['tag:stair', 'tag:trill', 'lane:1', 'tag:jack', 'tag:trill']),
            plan(['tag:stair', 'tag:trill', 'lane:1', 'tag:jack']),
            plan(['tag:trill', 'warmup', 'warmup']),
            plan(['tag:trill', 'tag:trill', 'tag:trill'], { description: '가'.repeat(255), advice: '\x00'.repeat(3) }),
            plan([], { sections: PLAN_KEYS.map((key) => section(key, { intent: '😀'.repeat(100) })) }),
        ],
        call: ({ refineTrainingPlanOutput }, output) => refineTrainingPlanOutput?.(output, { allowed: { keys: PLAN_KEYS } }),
    }),
    defineGolden({
        name: 'training-request',
        file: PLAN,
        inputs: () => REQUESTS,
        call: async ({ trainingPlanSubjectKey }, request) => {
            const { trainingChartCreateSchema } = (await import(resolve(process.cwd(), DTO))) as { trainingChartCreateSchema: Schema }
            const { success, data } = trainingChartCreateSchema.safeParse(request)
            return success ? trainingPlanSubjectKey?.(data) : null
        },
    }),
    defineGolden({
        name: 'training-folder-note',
        file: SERVICE,
        inputs: () => NOTES.map((sections) => sections.map(([focus_key, intent]) => ({ focus_key, intent }))),
        call: ({ trainingFolderNoteOf, trainingFocusKeysOf }, sections) => ({
            note: trainingFolderNoteOf?.({ spec: { sections } }),
            focus_keys: trainingFocusKeysOf?.({ sections }),
        }),
    }),
]
