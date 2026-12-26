import { resolve } from 'node:path'
import type { CapturedResponse, CompareCase, CompareSuite, Normalizer, UpstreamFixture } from '../../../types'

/** Copies of what the game sends, which lie beside the tool in the repository of the hub. */
const CONTRACT_DIR = process.env.RBMS_CONTRACT_DIR ?? resolve(import.meta.dir, '../../../../../../contract/rbms')
const ORIGIN = 'https://rbms.example.test'
const AI = '/api/fe/me/ai'
const SECOND_MS = 1000
/** The contract has a fixed day. A profile only has the last 90 days, so the plays are sent as if they were a week old. */
const FIRST_PLAYED_AT = Date.now() - 7 * 24 * 60 * 60 * SECOND_MS
/** The traces of the contract with the runs that they were recorded with. */
const RUNS = {
    abandoned: 'abandoned',
    bad: 'bad',
    'charge-note': 'charge-note',
    'empty-poor-exceeds-poor': 'empty-poor-exceeds-poor',
    failed: 'failed',
    'hell-charge-note': 'hell-charge-note',
    'long-note': 'long-note',
    normal: 'trace-normal',
    'popn-9k': 'popn-9k',
    random: 'normal',
    'scratch-auto': 'scratch-auto',
}
type RunName = keyof typeof RUNS

type Row = Record<string, unknown>
type Case = CompareCase<string>
export type Trace = Row & { chart: { md5: string; sha256: string }; notes: Record<string, number[]> }
type Digest = {
    play?: { run_end: string }
    problems?: { segment_id: string }[]
    gaps?: { segment_id: string }[]
    gauges?: { gauge: string }[]
    options?: { option: string }[]
}

const readContract = async <Body>(path: string): Promise<Body> => Bun.file(resolve(CONTRACT_DIR, `client-requests/${path}.json`)).json()
const runs = Object.fromEntries(
    await Promise.all(
        Object.entries(RUNS).map(async ([name, score]) => [
            name,
            { trace: await readContract(`trace-${name}`), score: await readContract(`score-${score}`) },
        ]),
    ),
) as Record<RunName, { trace: Trace; score: Row }>
const RUN_NAMES = Object.keys(RUNS) as RunName[]

/** The hub reads plays and their summaries one after the other, so that it can stop when those get too large. */
const SUMMARIES = { reason: '판을 읽은 다음에 요약을 따로 읽는다' }
type Options = { method?: string; json?: unknown; actor?: string | null; headers?: Record<string, string> }
export const call = (name: string, path: string, { actor = 'owner', headers, ...options }: Options = {}): Case => ({
    name,
    extraStatements: { count: 1, ...SUMMARIES },
    request: { path: `${AI}${path}`, headers: { origin: ORIGIN, ...headers }, ...options, ...(actor ? { actor } : {}) },
})
/** The address of a play whose score was sent before. */
const ofRun = (name: string, run: string, path: string, options: Options = {}): Case => ({
    name,
    extraStatements: { count: path.startsWith('compare') ? 2 : 0, ...SUMMARIES },
    request: (saved) => ({
        path: `${AI}/plays/${saved[run]}/${path}`,
        actor: options.actor ?? 'owner',
        method: options.method,
        json: options.json,
        headers: { origin: ORIGIN, ...options.headers },
    }),
})
const post = (options: Options = {}): Options => ({ method: 'POST', ...options })

/** Sends a run with its trace. The original notes when a token of the game was used, and the hub has another one for scripts. */
const play = (run: RunName, player: string, actor: string, seconds: number, isTraced = true): Case[] => {
    const { trace, score } = runs[run]
    const saved = `${player}-${run}`
    const send: Case = {
        name: `${saved} 의 점수`,
        request: {
            method: 'POST',
            path: '/api/scores',
            json: { ...score, player: { id: player }, played_at: FIRST_PLAYED_AT + seconds * SECOND_MS },
            actor,
        },
        save: ({ body }: CapturedResponse) => ({ [saved]: (JSON.parse(body) as { score_id?: string }).score_id ?? '' }),
        ignoredTables: ['rbms_api_token'],
    }
    const upload: Case = {
        name: `${saved} 의 추적`,
        request: ({ [saved]: score_id }) => ({
            method: 'POST',
            path: `/api/charts/${trace.chart.sha256}/traces`,
            json: { ...trace, score_id },
            actor,
        }),
        ignoredTables: ['rbms_api_token'],
    }
    return isTraced ? [send, upload] : [send]
}

export const patternOf = ({ chart, notes, tempo }: Trace) => ({
    ...{ format: 'rbms-chart-pattern', version: 1, parser_version: 5, ...chart, mode: 'BEAT_7K', declared_ln: null, has_undefined_ln: false },
    ...{ uses_control_flow: false, init_bpm: 150, total: 260.5, rank: 2, play_level: null, playable_notes: notes.lane?.length },
    notes: {
        ...{ time_us: notes.time_us, lane: notes.lane, kind: notes.kind?.map((kind) => (kind === 3 ? 2 : kind)) },
        section: notes.time_us?.map((time) => time / 1_600_000),
    },
    tempo,
})

const insight = (key: string) => ({ key, title: ' 제목 ', body: ' 본문 ', tone: 'neutral' })
const LONG = '가'.repeat(700)
/** What the AI answers, by the beginning of what it is told to do. */
const ANSWERS: [string, (digest: Digest) => Row][] = [
    [
        'You write a rhythm game',
        () => ({
            headline: LONG,
            ...{ strengths: [insight('unknown')], weaknesses: [], habits: [insight('timing.bias'), insight('fatigue'), insight('made.up')] },
            ...{ practice_focus: [{ key: 'tag:trill', action: 'a' }], caveats: [' 표본이 적습니다. '] },
        }),
    ],
    [
        'You coach a rhythm game',
        ({ play, problems = [] }) => ({
            // Nothing is left of this answer about a play that ended early.
            ...{ summary: play?.run_end === 'left' ? ' ' : ' 요약 ', next_try: LONG },
            segments: [{ segment_id: 's99' }, ...problems].map(({ segment_id }) => ({ segment_id, diagnosis: ' 진단 ', advice: ' 조언 ' })),
        }),
    ],
    [
        'You explain where one play',
        ({ gaps = [] }) => ({
            ...{ summary: ' 요약 ', takeaway: ' 연습 ' },
            gaps: [{ segment_id: 's99' }, ...gaps].map(({ segment_id }) => ({ segment_id, explanation: ' 설명 ' })),
        }),
    ],
    [
        'You explain the timing habits',
        () => ({
            ...{ summary: ' 요약 ', offset_direction: 'earlier', offset_reasoning: ' 이유 ', green_direction: 'slower', green_reasoning: ' 녹색 ' },
            notes: [insight('timing.offset'), insight('lane.3')],
        }),
    ],
    [
        'You advise a rhythm game',
        ({ gauges = [], options = [] }) => ({
            summary: ' 요약 ',
            gauge_advice: [{ gauge: 'hazard' }, ...gauges].map(({ gauge }) => ({ gauge, reasoning: ' 이유 ' })),
            option_advice: [{ option: 'spiral' }, ...options].map(({ option }) => ({ option, reasoning: ' 이유 ' })),
        }),
    ],
]
const answerTo = (request: string) => {
    const { system, messages } = JSON.parse(request) as { system: string; messages: { content: string }[] }
    const [, create] = ANSWERS.find(([beginning]) => JSON.stringify(system).includes(beginning)) ?? []
    const text = JSON.stringify(create?.(JSON.parse(messages[0]?.content ?? '{}')))
    return JSON.stringify({
        content: [{ type: 'text', text }],
        stop_reason: 'end_turn',
        usage: { input_tokens: 100, output_tokens: 40, cache_read_input_tokens: 20 },
    })
}
const UPSTREAM: UpstreamFixture[] = [{ match: /\/v1\/messages/, body: answerTo }]

/** A profile is stored with the moment at which it was made, and named by when its plays were analyzed. */
export const PROFILE_VALUES: Normalizer[] = [
    { pattern: /(?<="fingerprint":")[0-9a-f]{64}/g, label: 'fingerprint' },
    { pattern: /(?<=\\?"to\\?": ?)1\d{12}/g, label: 'now' },
]

const OF_PLAYER = ['/report', '/judge-habit', '/gauge-advice']
const PLAIN = '/plays/sc_seed-plain'
/** Stops the comparison if the original has nothing to say, since then both sides agree whatever the hub does. */
export const requireFrom = (entry: Case, what: string, isFilled: (data: Row) => boolean): Case => ({
    ...entry,
    save: ({ body }) => {
        const { data } = JSON.parse(body) as { data?: Row }
        if (!data || !isFilled(data)) throw new Error(`원본의 답이 비어 있습니다: ${entry.name} (${what})`)
        return {}
    },
})
const visits = (who: string, actor: string | null) => [
    ...[...OF_PLAYER, `${PLAIN}/coach`, `${PLAIN}/compare`].flatMap((path) => [
        call(`${who} ${path}`, path, { actor }),
        call(`${who} ${path} 해석`, path, post({ actor, json: {} })),
    ]),
    call(`${who} 프로필`, '/profile', { actor }),
]
const everything = (who: string) => [
    ...OF_PLAYER.map((path) => call(`${who} ${path}`, path)),
    ...RUN_NAMES.map((run) => ofRun(`${who} ${run} 코치`, `owner-${run}`, 'coach')),
    ...RUN_NAMES.map((run) => ofRun(`${who} ${run} 비교`, `owner-${run}`, 'compare')),
    ...['p1', 'p2', 'p3', 'p4', 'P1', 'nobody'].map((rival) =>
        ofRun(`${who} ${rival} 와 비교`, 'owner-normal', `compare?against=rival&rival=${rival}`),
    ),
    requireFrom(call(`${who} 프로필`, '/profile'), '최근 90일의 판', ({ window }) => (window as { plays: number }).plays > 0),
]

const playSuite: CompareSuite<string> = {
    name: 'ai-play',
    upstream: UPSTREAM,
    cases: [
        ...visits('비로그인', null),
        ...visits('게임의 토큰', 'game'),
        ...visits('기록이 없는 사람', 'admin'),
        ...visits('추적이 없는 사람', 'owner'),
        call('다른 점수와의 비교', '/plays/sc_seed-other/compare'),
        call('게임이 친 판', '/plays/sc_seed-auto/coach'),
        ...['sc_none', 'a%20b', 'x'.repeat(37), '%ED%95%9C'].flatMap((id) => [
            call(`${id} 코치`, `/plays/${id}/coach`),
            call(`${id} 비교 해석`, `/plays/${id}/compare`, post({ json: { against: 'nobody' } })),
        ]),
        ...[
            'against=friend',
            'against=',
            'against=rival&rival=a%20b',
            'against=rival&rival=',
            'against=rival',
            'against=friend&against=best',
            'more=1',
        ].map((query) => call(`비교의 ${query}`, `${PLAIN}/compare?${query}`)),
        ...[{ against: 'friend' }, { against: null }, { rival: null }, { rival: 'a b' }, [], { more: 'x'.repeat(5000) }].map((json, index) =>
            call(`비교의 틀린 본문 ${index}`, `${PLAIN}/compare`, post({ json })),
        ),
        {
            name: '곡의 패턴',
            request: {
                ...{ method: 'PUT', path: `/api/admin/chart-patterns/${runs.normal.trace.chart.md5}`, actor: 'script' },
                json: patternOf(runs.normal.trace),
            },
            ignoredTables: ['rbms_api_token'],
            extraStatements: { count: 1, reason: '관리자에게 이어진 게임 계정을 찾는다' },
        },
        ...RUN_NAMES.flatMap((run, index) => play(run, 'owner', 'game', index)),
        ...play('random', 'p1', 'p1', 0),
        ...play('random', 'p2', 'p2', 0),
        ...play('scratch-auto', 'p3', 'p3', 0),
        ...play('random', 'p4', 'p4', 0, false),
        ...play('normal', 'p3', 'p3', 5, false),
        ...everything('처음의'),
        ofRun('남의 판의 코치', 'p1-random', 'coach'),
        ofRun('남의 판의 비교 해석', 'p1-random', 'compare', post({ json: {} })),
        ...OF_PLAYER.map((path) => call(`${path} 해석`, path, post())),
        ...(['normal', 'failed', 'popn-9k'] as const).map((run) => ofRun(`${run} 코치 해석`, `owner-${run}`, 'coach', post())),
        ofRun('가장 좋은 판과의 비교 해석', 'owner-normal', 'compare', post({ json: {} })),
        ofRun('라이벌과의 비교 해석', 'owner-bad', 'compare', post({ json: { against: 'rival', rival: 'p1' } })),
        ofRun('같은 판과의 비교 해석', 'owner-normal', 'compare', post({ json: { against: 'rival', rival: 'p1' } })),
        ofRun('공유하지 않는 라이벌과의 비교 해석', 'owner-normal', 'compare', post({ json: { against: 'rival', rival: 'p3' } })),
        ofRun('저장된 코치 해석', 'owner-normal', 'coach', post()),
        ofRun('버려지는 코치 해석', 'owner-abandoned', 'coach', post()),
    ].map((entry) => ({ ...entry, normalize: PROFILE_VALUES })),
}

/** Reading what is stored has limits of its own, so it comes in another suite. */
const storedSuite: CompareSuite<string> = {
    name: 'ai-play-stored',
    upstream: UPSTREAM,
    cases: [
        ...RUN_NAMES.flatMap((run, index) => play(run, 'owner', 'game', index)),
        ...play('random', 'p1', 'p1', 0),
        ...OF_PLAYER.map((path) => call(`${path} 해석`, path, post())),
        ofRun('코치 해석', 'owner-normal', 'coach', post()),
        ofRun('비교 해석', 'owner-bad', 'compare', post({ json: { against: 'rival', rival: 'p1' } })),
        ...OF_PLAYER.map((path) => call(`해석이 있는 ${path}`, path)),
        ofRun('해석이 있는 코치', 'owner-normal', 'coach'),
        ofRun('해석이 있는 비교', 'owner-bad', 'compare?against=rival&rival=p1'),
        ...play('normal', 'owner', 'game', 100),
        ...OF_PLAYER.map((path) => call(`판이 늘어난 ${path}`, path)),
        ...Array.from({ length: 31 }, (_, index) => call(`프로필의 한도 ${index}`, '/profile', { actor: 'admin' })),
        ...Array.from({ length: 31 }, (_, index) => call(`틀린 점수의 한도 ${index}`, '/plays/a%20b/coach', { actor: 'admin' })),
    ].map((entry) => ({ ...entry, normalize: PROFILE_VALUES })),
}

export const RBMS_AI_PLAY_SUITES = [playSuite, storedSuite]
