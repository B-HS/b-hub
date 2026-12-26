/**
 * How the golden files in this folder were made. Copy it to `tools/compare/src/apps/rbms/golden-training.ts`, add the entries of
 * `RBMS_TRAINING_GOLDEN` to `RBMS_GOLDEN`, and run `RBMS_ORIGIN_DIR=<the original> bun run golden rbms` in `tools/compare`.
 */
import { resolve } from 'node:path'
import { defineGolden } from '../../golden/types'

const TRAINING_DIR = 'src/server/service/domain/training'
const KINDS = [
    ...['stream', 'chord_stream', 'trill', 'stair', 'jack', 'chord_jack', 'scratch_solo'],
    ...['scratch_mixed', 'scratch_run', 'ln_hold', 'ln_release', 'burst', 'rest'],
]
const HINTS = ['all', 'left', 'right', 'center', 'wide', 'adjacent']
const SHAPES = ['flat', 'rising', 'dip', 'front_dip']
const INTENSITIES = ['build', 'push', 'over']
/** The first one is no key of a weakness, so that a section of it may be of any kind. */
const KEYS = ['any', 'warmup', 'tag:trill', 'solo:scratch_run', 'combo:ln_head+jack', 'hand:left', 'fatigue', 'density:limit', 'tag:chord_3']
const SEED_MAX = 0xffffffff
const RANDOM_PLANS = 120

type Section = {
    focus_key: string
    kind: string
    weight: number
    lane_hint: string
    chord_size: number
    scratch_ratio: number
    ln_ratio: number
    bpm_ratio: number
    intent: string
}

type Request = {
    id: string
    userId: string
    createdAt: number
    intensity: string
    density: { limit_nps_ex: number | null; max_seen_nps: number | null }
    plan: { description: string; base_bpm: number; level: number; shape: string; sections: Section[]; advice: string }
}

const createSection = (section: Partial<Section>): Section => ({
    ...{ focus_key: 'any', kind: 'stream', weight: 3, lane_hint: 'all', chord_size: 2, scratch_ratio: 0, ln_ratio: 0, bpm_ratio: 1 },
    ...{ intent: '구간의 "의도" · intent' },
    ...section,
})

const createRequest = (index: number, request: Partial<Omit<Request, 'plan'>> & { plan?: Partial<Request['plan']> }): Request => ({
    id: `tc_${(index * 0x1f3d5b79 + 0xabc).toString(16).padStart(32, '7')}`,
    userId: `account-${index}`,
    createdAt: 1_793_836_799_999 + index * 86_400_000,
    intensity: 'push',
    density: { limit_nps_ex: 12, max_seen_nps: 16 },
    ...request,
    plan: { description: '', base_bpm: 150, level: 0.5, shape: 'dip', sections: [], advice: '', ...request.plan },
})

/** A generator of its own, so that the inputs do not depend on the one that is tested. */
const createDraw = (seed: number) => {
    let state = seed
    const draw = () => {
        state = (state * 48271) % 2147483647
        return state / 2147483647
    }
    const between = (min: number, max: number, decimals = 0) => Number((min + draw() * (max - min)).toFixed(decimals))
    const pick = <Item>(items: readonly Item[]) => items[Math.floor(draw() * items.length)] as Item
    return { draw, between, pick }
}

const createRandomRequest = (index: number) => {
    const { draw, between, pick } = createDraw(index * 7919 + 17)
    const sections = Array.from({ length: between(3, 12) }, (_, at) =>
        createSection({
            focus_key: at === 0 && draw() < 0.6 ? 'warmup' : draw() < 0.6 ? 'any' : pick([...KEYS, 'tag:unknown']),
            kind: pick(KINDS),
            weight: between(-1, 13, 1),
            lane_hint: pick(HINTS),
            chord_size: between(0, 6, 1),
            scratch_ratio: draw() < 0.5 ? 0 : between(-0.1, 0.7, 2),
            ln_ratio: draw() < 0.5 ? 0 : between(-0.1, 0.7, 2),
            bpm_ratio: pick([0.5, 0.75, 1, 1, 1, 1.25, 1.5, 2, 0.625, 3]),
        }),
    )
    const density = { limit_nps_ex: draw() < 0.2 ? null : between(1, 40, 2), max_seen_nps: draw() < 0.3 ? null : between(1, 70, 2) }
    const plan = { base_bpm: between(80, 240, 1), level: between(-0.2, 1.2, 2), shape: pick(SHAPES), sections }
    return { intensity: pick(INTENSITIES), density, plan }
}

/** Every kind with every hint, at a density that it can lay and at one that it cannot. */
const listKindRequests = () =>
    KINDS.flatMap((kind, at) =>
        HINTS.map((lane_hint, hint) => {
            const mixed = { scratch_ratio: hint % 2 === 0 ? 0 : 0.3, ln_ratio: hint % 3 === 0 ? 0 : 0.4 }
            const section = createSection({ kind, lane_hint, chord_size: 2 + (hint % 3), ...mixed })
            return {
                density: { limit_nps_ex: hint < 3 ? 6 + at : 24 + at, max_seen_nps: null },
                plan: {
                    shape: SHAPES[hint % SHAPES.length],
                    sections: [createSection({ focus_key: 'warmup', weight: 1 }), section, section, section],
                },
            }
        }),
    )

const listRequests = () =>
    [
        ...listKindRequests(),
        ...Array.from({ length: RANDOM_PLANS }, (_, index) => createRandomRequest(index)),
        { plan: { sections: [createSection({}), createSection({ focus_key: 'warmup' }), createSection({ focus_key: 'tag:unknown' })] } },
        { plan: { sections: [createSection({ kind: 'rest' }), createSection({ kind: 'rest' }), createSection({ kind: 'rest' })] } },
        { plan: { base_bpm: 220, sections: Array.from({ length: 12 }, () => createSection({ bpm_ratio: 0.5, weight: 10 })) } },
        // A power of two whose shortest text is not the closest one. The seed is made from the text.
        { plan: { sections: [createSection({ scratch_ratio: 2 ** -24 }), createSection({}), createSection({})] } },
        { plan: { sections: Array.from({ length: 13 }, () => createSection({})) } },
        { plan: { sections: Array.from({ length: 13 }, (_, at) => createSection(at === 0 ? { focus_key: 'tag:unknown' } : {})) } },
    ].map((request, index) => createRequest(index, request))

const canonicalJsonOf = (value: unknown): string => {
    if (Array.isArray(value)) return `[${value.map(canonicalJsonOf).join(',')}]`
    if (value === null || typeof value !== 'object') return JSON.stringify(value)
    const entries = Object.entries(value).toSorted(([left], [right]) => (left < right ? -1 : 1))
    return `{${entries.map(([key, entry]) => `${JSON.stringify(key)}:${canonicalJsonOf(entry)}`).join(',')}}`
}

const sha256Of = (text: string) => new Bun.CryptoHasher('sha256').update(text).digest('hex')

const importOriginal = (name: string) => import(resolve(process.cwd(), TRAINING_DIR, name))

export const RBMS_TRAINING_GOLDEN = [
    defineGolden({
        name: 'training-random',
        file: `${TRAINING_DIR}/prng.ts`,
        inputs: () => [0, 1, 422499019, 0x7fffffff, 0x80000000, SEED_MAX].flatMap((seed) => [0, 1, 11].map((index) => ({ seed, index }))),
        call: ({ sectionRandomOf }, { seed, index }) => {
            const random = sectionRandomOf?.(seed, index) as () => number
            return Array.from({ length: 20 }, () => random())
        },
    }),
    defineGolden({
        name: 'training-kinds',
        file: `${TRAINING_DIR}/training-constants.ts`,
        inputs: () => [
            ...KEYS,
            ...['chord_2', 'chord_4plus', 'jack', 'stair', 'stream', 'scratch_solo', 'scratch_chord', 'scratch_mixed', 'with_scratch'],
            ...['ln_end', 'ln_hold_hit', 'ln_release_then_hit', 'soflan', 'dense', 'mine_near'].map((tag) => `tag:${tag}`),
            ...['tag:', 'tag', ':jack', 'tag:jack:jack', 'timing:jack', 'bp_context:dense', 'gauge_context:trill', 'solo:unknown', 'cooldown'],
            ...['combo:jack', 'combo:jack+trill', 'combo:trill+jack', 'combo:jack+unknown', 'combo:jack+trill+stair', 'combo:chord_2+chord_3'],
            ...['lane:3', 'lane', 'bpm:150', 'soflan:up', 'density:sustained', 'density:other', 'constructor', '__proto__:x', ''],
        ],
        call: ({ trainingKindsOfKey }, key) => trainingKindsOfKey?.(key),
    }),
    defineGolden({
        name: 'training-bounds',
        file: `${TRAINING_DIR}/spec.ts`,
        inputs: () =>
            INTENSITIES.flatMap((intensity) =>
                [null, 0.5, 1.85, 7, 12.345, 33.335, 59.9, 80].flatMap((limit_nps_ex) =>
                    [null, 9.99].map((max_seen_nps) => ({ intensity, density: { limit_nps_ex, max_seen_nps } })),
                ),
            ),
        call: ({ trainingBoundsOf }, { density, intensity }) => trainingBoundsOf?.(density, intensity),
    }),
    defineGolden({
        name: 'training-chart',
        file: `${TRAINING_DIR}/spec.ts`,
        inputs: listRequests,
        call: async ({ trainingBoundsOf, correctTrainingPlan, trainingSpecInputOf }, { density, plan, ...request }) => {
            const { aiTrainingPlanOutputSchema } = await import(resolve(process.cwd(), 'src/server/dto/training.ts'))
            // Plans with too many sections already fail here.
            if (!aiTrainingPlanOutputSchema.safeParse(plan).success) return null
            const { synthesizeTraining } = await importOriginal('synthesize.ts')
            const { writeTrainingBms } = await importOriginal('bms-writer.ts')
            const { buildTrainingPatternDocument } = await importOriginal('pattern-document.ts')
            const allowed = { kinds: KINDS, lane_hints: HINTS, keys: KEYS }
            const correct = () => {
                try {
                    return correctTrainingPlan?.(plan, { allowed, bounds: trainingBoundsOf?.(density, request.intensity) }) as {
                        spec: object
                        corrections: object[]
                    }
                } catch {
                    return null
                }
            }
            const corrected = correct()
            if (!corrected) return null
            const { spec, notes } = synthesizeTraining(
                trainingSpecInputOf?.({ ...request, plan: corrected.spec, corrections: corrected.corrections }),
            )
            const { lines, md5, sha256 } = writeTrainingBms(spec, notes)
            const document = buildTrainingPatternDocument({ spec, lines, md5, sha256 })
            return { spec, md5, sha256, pattern_sha256: sha256Of(canonicalJsonOf(document)) }
        },
    }),
]
