import { defineGolden } from '../../golden/types'

type Schema = { safeParse: (body: unknown) => { error?: { issues: { path: PropertyKey[] }[] } } }
type Body = Record<string, unknown>
/** What one place of a body is replaced with. Without a value, the place is missing. The first input of a schema has the whole body. */
type Change = { schema: string; path: (string | number)[]; value?: unknown }

const INT_MAX = 2_147_483_647
const VALUES: { value?: unknown }[] = [
    {},
    ...[null, '', 'a', 'A', 'x'.repeat(400), '0'.repeat(63), 'ab'.repeat(32), -1, 0, 1, 1.5, INT_MAX, INT_MAX + 1, 2 ** 53, 1e300, true, [], {}].map(
        (value) => ({ value }),
    ),
]
const QUERY_VALUES: { value?: unknown }[] = [
    {},
    ...[
        '',
        ' ',
        'a',
        'true',
        'TRUE',
        'yes',
        '-1',
        '0',
        '1',
        ' 2 ',
        '2.0',
        '1.5',
        '1e2',
        '100',
        '101',
        '200',
        '201',
        '500',
        '501',
        '9007199254740992',
    ].map((value) => ({ value })),
]

const JUDGE = {
    ...{ pgreat: 15, great: 11, good: 3, bad: 0, poor: 3, miss: 0, fast: 15, slow: 14, combobreak: 3 },
    ...{ epg: 11, lpg: 4, egr: 4, lgr: 7, egd: 0, lgd: 3, ebd: 0, lbd: 0, epr: 0, lpr: 3, ems: 0, lms: 0, avgjudge: 117_968, empty_poor: 0 },
}
const OPTIONS = {
    ...{ gauge: 'Normal', random: 'Random', random_p2: null, scratch_auto: false, lntype: 0, input_device: 'keyboard', assist: ['A'] },
    ...{ option: 0, judge_rate: 100, offset_ms: 0, constant: false, hispeed: 2, lift: 0, lane_cover: 0, total_override: 0 },
    ...{ autoplay: false, auto_offset: false, scratch_left: false, green_number: 800 },
}
const SCORE = {
    ...{
        api_version: 1,
        chart: { md5: 'a'.repeat(32), sha256: 'b'.repeat(64), title: 'title', artist: 'artist', level: 12 },
        player: { id: 'tester' },
    },
    ...{ mode: 'BEAT_7K', clear: 'Normal', ex_score: 41, max_ex_score: 64, judge: JUDGE, max_combo: 9, total_notes: 32, passnotes: 32, minbp: 3 },
    ...{ gauge_value: 100, options: OPTIONS, played_at: 1_791_970_074_354, client: 'rbms/0.0.0', replay_id: null, seed: 1, judge_algorithm: 'Combo' },
    ...{ rule: '', skin: 'NORMAL', client_build_sha256: '0'.repeat(64), client_platform: 'macos', extra: { a: 1 } },
}
const REPLAY = {
    ...{ api_version: 1, format: 'rbms-us-v1', chart: { md5: 'a'.repeat(32), sha256: 'b'.repeat(64) }, score_id: null, mode: 'BEAT_7K' },
    ...{ random: 'Random', random_p2: null, seed: 1, lntype: 0, offset_ms: 0, judge_rate: 100, scratch_auto: false, constant: false, gauge: 'Hard' },
    ...{ client_build_sha256: '0'.repeat(64), events: [{ t_us: 0, lane: 1, press: true }], event_count: 1, duration_us: 0, size: 0, extra: {} },
}
const SETTING = { api_version: 1, name: 'player', format: 'ron', content: '()', updated_at: 1, base_updated_at: null, extra: {} }
const BUILD = { sha256: 'a'.repeat(64), version: '1', platform: 'macos', channel: 'stable', released_at: 1, trusted: true, note: '' }
const BLOCKLIST = { source: { id: 'pack-1', label: 'Pack' }, charts: [{ md5: 'a'.repeat(32), sha256: 'b'.repeat(64), path: 'a.bms' }] }

const isRecord = (value: unknown): value is Body => typeof value === 'object' && value !== null && !Array.isArray(value)

const pathsOf = (value: unknown, path: Change['path'] = []): Change['path'][] => {
    const inner = isRecord(value) ? Object.keys(value) : Array.isArray(value) ? value.map((_, index) => index) : []
    return [...(path.length > 0 ? [path] : []), ...inner.flatMap((key) => pathsOf((value as Body)[key], [...path, key]))]
}

const valueAt = (body: unknown, path: Change['path']) => path.reduce<unknown>((value, key) => (value as Body)[key], body)

/** Lists the values of an object without their names, which some readers take for the object. */
const listsOf = (schema: string, body: unknown): Change[] =>
    pathsOf(body).flatMap((path) => {
        const value = valueAt(body, path)
        return isRecord(value) ? [{ schema, path, value: Object.values(value) }] : []
    })

export const changesOf = (schema: string, body: unknown, values = VALUES): Change[] => [
    { schema, path: [], value: body },
    ...pathsOf(body).flatMap((path) => values.map((value) => ({ schema, path, ...value }))),
    ...listsOf(schema, body),
]

const applyChange = (body: unknown, { path, ...change }: Change): unknown => {
    const [key, ...rest] = path
    if (key === undefined) return change.value
    const copy = Array.isArray(body) ? [...body] : { ...(body as Body) }
    if (rest.length > 0) Object.assign(copy, { [key]: applyChange((body as Body)[key], { ...change, path: rest }) })
    else if ('value' in change) Object.assign(copy, { [key]: change.value })
    else if (Array.isArray(copy)) copy.splice(Number(key), 1)
    else delete copy[key]
    return copy
}

const wholeBodies = new Map<string, unknown>()

/** Which field of a body the original refuses first, or `null` if it accepts everything. */
export const defineInputs = (name: string, file: string, inputs: Change[]) =>
    defineGolden<Change>({
        name,
        file,
        inputs: () => inputs,
        call: (exports, change) => {
            if (change.path.length === 0) wholeBodies.set(change.schema, change.value)
            const body = applyChange(wholeBodies.get(change.schema), change)
            const { error } = (exports as unknown as Record<string, Schema>)[change.schema]?.safeParse(body) ?? {}
            return error ? error.issues[0]?.path.map(String).join('.') || 'body' : null
        },
    })

type Judge = Partial<typeof JUDGE>
type Claim = { clear?: string; ex_score?: number; max_ex_score?: number; minbp?: number; total_notes?: number; mode?: string; judge?: Judge }

const NO_JUDGE = Object.fromEntries(Object.keys(JUDGE).map((key) => [key, 0])) as typeof JUDGE
const JUDGES: Judge[] = [
    {},
    { pgreat: 100 },
    { pgreat: 90, great: 10 },
    { pgreat: 90, good: 10 },
    { pgreat: 90, bad: 10 },
    { pgreat: 90, poor: 10 },
    { pgreat: 100, miss: 3 },
    { epg: 40, lpg: 60, pgreat: 7 },
    { epg: 50, lpr: 3, poor: 0, ems: 2 },
    { pgreat: 1_500_000_000 },
    { bad: INT_MAX, miss: INT_MAX },
]
const createClaims = (): Claim[] => [
    ...JUDGES.flatMap((judge) =>
        ['Failed', 'ExHard', 'FullCombo', 'Perfect', 'Max'].flatMap((clear) =>
            ['BEAT_7K', ' popn-9k '].map((mode) => ({ clear, mode, judge, total_notes: judge.pgreat === 1_500_000_000 ? 1_500_000_000 : 100 })),
        ),
    ),
    ...[0, 189, 190, 191].map((ex_score) => ({ ex_score, total_notes: 100, judge: { pgreat: 90, great: 10 } })),
    ...[0, 199, 200, 201].map((max_ex_score) => ({ max_ex_score, total_notes: 100, judge: { pgreat: 90 } })),
    ...[0, 14, 15, 16, 100].map((minbp) => ({ minbp, total_notes: 100, judge: { ebd: 1, lbd: 7, epr: 2, lpr: 3, lms: 2 } })),
    ...[0, 99, 100].map((total_notes) => ({ total_notes, judge: { pgreat: 90, great: 10 } })),
]

type Verdict = { options?: Partial<typeof OPTIONS>; rule?: string; trust?: string; isBuildRequired?: boolean }
const createVerdicts = (): Verdict[] => [
    ...['trusted', 'unknown', 'untrusted'].flatMap((trust) => [true, false].map((isBuildRequired) => ({ trust, isBuildRequired }))),
    ...['', 'BEATORAJA', 'beatoraja', 'LR2', ' BEATORAJA'].map((rule) => ({ rule })),
    ...[[], ['AUTO_SCRATCH'], ['CUSTOM_JUDGE'], ['AUTO_SCRATCH', 'CUSTOM_JUDGE'], ['auto_scratch'], ['']].flatMap((assist) =>
        [true, false].map((scratch_auto) => ({ options: { assist, scratch_auto } })),
    ),
    ...[-1, 0, 100, 101].map((judge_rate) => ({ options: { judge_rate } })),
    ...[-1, 0, 0.5].map((total_override) => ({ options: { total_override } })),
    { options: { autoplay: true } },
    { options: { autoplay: true, scratch_auto: true, assist: ['A'], judge_rate: 130, total_override: 260 }, rule: 'LR2', trust: 'unknown' },
]

const LAMP_IDS = Array.from({ length: 13 }, (_, index) => index - 1)
const GAUGE_IDS = Array.from({ length: 11 }, (_, index) => index - 1)

export const RBMS_PLAY_GOLDEN = [
    defineInputs('play-score-input', 'src/server/dto/score.ts', [
        ...changesOf('scoreSubmissionSchema', SCORE),
        ...changesOf('rankingQuerySchema', { limit: '5', page: '1', rival_of: 'a', lnmode: '1', include_scratch_auto: 'false' }, QUERY_VALUES),
        ...changesOf('bestQuerySchema', { player: 'a', lnmode: '1', include_scratch_auto: 'false' }, QUERY_VALUES),
    ]),
    defineInputs('play-replay-input', 'src/server/dto/replay.ts', [
        ...changesOf('replayUploadSchema', REPLAY),
        ...changesOf('replayListQuerySchema', { player: 'a', limit: '5' }, QUERY_VALUES),
    ]),
    defineInputs('play-setting-input', 'src/server/dto/setting.ts', changesOf('settingPutSchema', SETTING)),
    defineInputs('play-build-input', 'src/server/dto/admin.ts', changesOf('clientBuildSchema', BUILD)),
    defineInputs('play-blocklist-input', 'src/server/dto/chart-blocklist.ts', changesOf('chartBlocklistRegisterSchema', BLOCKLIST)),
    defineInputs('play-player-input', 'src/server/dto/fe.ts', [
        ...changesOf('rivalPutSchema', { rivals: ['a', 'b'] }),
        ...changesOf('playerScoresQuerySchema', { since: '0', mode: 'BEAT_7K', limit: '5', page: '1' }, QUERY_VALUES),
    ]),
    defineGolden<Claim>({
        name: 'play-contradiction',
        file: 'src/server/service/domain/score/score.service.ts',
        inputs: createClaims,
        call: ({ findSubmissionIntegrityFailure }, { judge, ...claim }) =>
            findSubmissionIntegrityFailure?.({
                ...{ clear: 'Normal', ex_score: 0, max_ex_score: 0, minbp: 0, total_notes: 0, mode: 'BEAT_7K' },
                ...claim,
                judge: { ...NO_JUDGE, ...judge },
            }) ?? null,
    }),
    defineGolden<Verdict>({
        name: 'play-verdict',
        file: 'src/server/service/domain/score/ranked-policy.ts',
        inputs: createVerdicts,
        call: ({ rankedPolicy, submissionMessage }, { options, rule = '', trust = 'trusted', isBuildRequired = false }) => {
            const { ranked, flags } = rankedPolicy?.({
                options: { ...OPTIONS, assist: [], ...options },
                rule,
                buildTrust: trust,
                isGuest: false,
                requireTrustedBuild: isBuildRequired,
            }) as { ranked: boolean; flags: string[] }
            return { ranked, flags, message: submissionMessage?.(ranked, flags) }
        },
    }),
    defineGolden<{ clear: number; gauge: number }>({
        name: 'play-assist-grade',
        file: 'src/server/service/domain/score/assist-grade.ts',
        inputs: () => LAMP_IDS.flatMap((clear) => GAUGE_IDS.map((gauge) => ({ clear, gauge }))),
        call: ({ deriveAssistGrade }, run) => deriveAssistGrade?.(run),
    }),
]
