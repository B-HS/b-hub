import type { CompareCase, CompareSuite, UpstreamFixture } from '../../../types'
import { RICH_CHARTS, writeRichSeeds } from '../ai-play-rich-seed'
import { PROFILE_VALUES, call, patternOf, requireFrom, type Trace } from './ai-play'

type Case = CompareCase<string>
type Row = Record<string, unknown>
type Keyed = { key: string; segment_id: string }
type Digest = Record<string, Keyed[]> & { trace_timing: { lanes: Keyed[] } }

const OF_PLAYER = ['/report', '/judge-habit', '/gauge-advice']
const VIEWS = [...OF_PLAYER, '/profile']
const POST = { method: 'POST' }
const hasSome = (value: unknown) => Array.isArray(value) && value.length > 0
const GAUGES = ['easy', 'normal', 'hard', 'hazard', 'class', 'ex_hard', 'assist_easy']
const OPTIONS = ['off', 'mirror', 'random', 'spiral', 'converge']

const explain = ({ key }: Keyed) => ({ key, title: ' 제목 ', body: ' 본문 ', tone: 'weakness' })
/** Answers about everything that the AI was told of, by the beginning of what it is told to do. */
const ANSWERS: [string, (digest: Digest) => Row][] = [
    [
        'You write a rhythm game',
        ({ strengths = [], weaknesses = [], habits = [], lanes = [], hands = [], timing = [], context = [], preferred = [] }) => ({
            ...{ headline: ' 한 줄 ', strengths: strengths.map(explain), weaknesses: weaknesses.map(explain), caveats: ['c'] },
            habits: [habits, lanes, hands, timing, context, preferred].flat().map(explain),
            practice_focus: weaknesses.map(({ key }) => ({ key, action: ' 연습 ' })),
        }),
    ],
    [
        'You coach a rhythm game',
        ({ problems = [] }) => ({
            ...{ summary: ' 요약 ', next_try: ' 다음 ' },
            segments: problems.map(({ segment_id }) => ({ segment_id, diagnosis: ' 진단 ', advice: ' 조언 ' })),
        }),
    ],
    [
        'You explain where one play',
        ({ gaps = [] }) => ({
            ...{ summary: ' 요약 ', takeaway: ' 연습 ' },
            gaps: gaps.map(({ segment_id }) => ({ segment_id, explanation: ' 설명 ' })),
        }),
    ],
    [
        'You explain the timing habits',
        ({ tag_timing = [], hand_timing = [], trace_timing }) => ({
            ...{ summary: ' 요약 ', offset_direction: 'keep', offset_reasoning: ' 이유 ', green_direction: 'keep', green_reasoning: ' 녹색 ' },
            notes: [tag_timing, hand_timing, trace_timing.lanes].flat().map(explain),
        }),
    ],
    [
        'You advise a rhythm game',
        () => ({
            summary: ' 요약 ',
            gauge_advice: GAUGES.map((gauge) => ({ gauge, reasoning: ' 이유 ' })),
            option_advice: OPTIONS.map((option) => ({ option, reasoning: ' 이유 ' })),
        }),
    ],
]
const answerTo = (request: string) => {
    const { system, messages } = JSON.parse(request) as { system: string; messages: { content: string }[] }
    const [, create] = ANSWERS.find(([beginning]) => JSON.stringify(system).includes(beginning)) ?? []
    return JSON.stringify({
        content: [{ type: 'text', text: JSON.stringify(create?.(JSON.parse(messages[0]?.content ?? '{}'))) }],
        ...{ stop_reason: 'end_turn', usage: { input_tokens: 100, output_tokens: 40, cache_read_input_tokens: 20 } },
    })
}
const UPSTREAM: UpstreamFixture[] = [{ match: /\/v1\/messages/, body: answerTo }]

const createSuite = (name: string, cases: Case[]): CompareSuite<string> => ({
    name,
    upstream: UPSTREAM,
    cases: cases.map((entry) => ({ ...entry, normalize: PROFILE_VALUES })),
    /** Written when the suite begins, because the plays are counted back from that moment. */
    get seeds() {
        return writeRichSeeds()
    },
})

const patternCases = RICH_CHARTS.map((trace, index): Case => ({
    name: `곡의 패턴 ${index}`,
    request: {
        ...{ method: 'PUT', path: `/api/admin/chart-patterns/${trace.chart.md5}`, actor: 'script' },
        json: patternOf(trace as Trace),
    },
    ignoredTables: ['rbms_api_token'],
    extraStatements: { count: 1, reason: '관리자에게 이어진 게임 계정을 찾는다' },
}))
const coach = (id: string, options = {}, note = '') => call(`${id} 코치${note}`, `/plays/${id}/coach`, options)
/** The hub reads summaries ten at a time, so that it can stop when they get too large. */
const inParts = (count: number, entry: Case): Case => ({ ...entry, extraStatements: { count, reason: '판의 요약을 열 개씩 나눠 읽는다' } })
const compare = (id: string, options = {}, note = '') => inParts(2, call(`${id} 비교${note}`, `/plays/${id}/compare`, options))
const against = (id: string, rival: string, note = '', actor = 'owner') =>
    inParts(2, call(`${id} 와 ${rival} 의 비교${note}`, `/plays/${id}/compare?against=rival&rival=${rival}`, { actor }))
const explainAgainst = (id: string, rival: string, note = '') => compare(id, { ...POST, json: { against: 'rival', rival } }, ` 해석, ${rival}${note}`)

/** What the original has to find in the plays, by the path that says it. */
const FOUND: Record<string, [what: string, isFound: (data: Row) => boolean]> = {
    '/report': [
        '약점인 태그와 자주 고르는 패턴',
        ({ tags, preferred }) => (tags as Row[]).some(({ leaning }) => leaning === 'weakness') && hasSome(preferred),
    ],
    '/judge-habit': ['태그와 손의 타이밍', ({ tag_timing, hand_timing }) => hasSome(tag_timing) && hasSome(hand_timing)],
    '/gauge-advice': ['급락한 자리의 태그', ({ drop_contexts }) => hasSome((drop_contexts as Row | null)?.tags)],
    '/profile': ['약점과 강점', ({ weaknesses, strengths }) => hasSome(weaknesses) && hasSome(strengths)],
}
const view = (path: string, note: string) => {
    const entry = inParts(9, call(`${note} ${path}`, path))
    const [what, isFound] = FOUND[path] ?? []
    return what && isFound ? requireFrom(entry, what, isFound) : entry
}

const richSuite = createSuite('ai-play-rich', [
    ...patternCases,
    // The profile is made for the first one, from a list of its own.
    ...VIEWS.map((path, index) => inParts(index === 0 ? 19 : 9, view(path, '처음의'))),
    ...VIEWS.map((path) => view(path, '다시 읽은')),
    ...OF_PLAYER.map((path) => inParts(9, call(`${path} 해석`, path, POST))),
    ...OF_PLAYER.map((path) => inParts(9, call(`저장된 ${path} 해석`, path, POST))),
    ...OF_PLAYER.map((path) => view(path, '해석이 있는')),
    ...Array.from({ length: 12 }, (_, index) => coach(`sc_e${index}`)),
    ...['sc_o0', 'sc_o1', 'sc_o7', 'sc_o13', 'sc_o25'].map((id) =>
        requireFrom(coach(id), '판에 나온 약점', ({ analysis }) => hasSome((analysis as Row | null)?.profile_keys)),
    ),
    ...['sc_failed', 'sc_failedold', 'sc_broken', 'sc_unread', 'sc_old', 'sc_autoplay', 'sc_rival_p1'].map((id) => coach(id)),
    ...['sc_o1', 'sc_o7', 'sc_e3', 'sc_e7', 'sc_failed', 'SC_O1'].map((id) => coach(id, POST, ' 해석')),
    coach('sc_O1', {}, '(대소문자가 다른 주소)'),
    ...['sc_o0', 'sc_o1', 'sc_o44', 'sc_b0', 'sc_b1', 'sc_c0', 'sc_c1', 'sc_d0', 'sc_d1', 'sc_d2', 'sc_failed', 'sc_old', 'sc_autoplay'].map((id) =>
        compare(id),
    ),
    ...['sc_x0', 'sc_e2', 'sc_e5'].map((id) => compare(id)),
    requireFrom(compare('sc_g0'), '차이가 나는 구간', ({ gap_segments }) => hasSome(gap_segments)),
    ...['sc_g0', 'sc_o1', 'sc_b0'].map((id) => compare(id, { ...POST, json: {} }, ' 해석')),
    compare('sc_g0', {}, ', 해석한 뒤'),
])

const share = (isOn: boolean): Case => ({
    name: `라이벌의 공유 ${isOn ? '켜기' : '끄기'}`,
    request: {
        ...{ method: 'PUT', path: '/api/fe/me/traces/sharing', json: { rival_segments: isOn }, actor: 'admin' },
        headers: { origin: 'https://rbms.example.test' },
    },
})
const rivalSuite = createSuite('ai-play-rivals', [
    ...['p1', 'p2', 'p3', 'p4', 'p5', 'p6', 'admin', 'P1', 'owner'].map((rival) => against('sc_r0', rival)),
    ...['sc_x0', 'sc_r1', 'sc_r2', 'sc_r3'].map((id) => against(id, 'p1')),
    ...['p1', 'p2', 'p3', 'p4', 'p5', 'p6', 'admin'].map((rival) => explainAgainst('sc_r0', rival)),
    share(true),
    requireFrom(against('sc_r0', 'admin', ', 켠 뒤'), '차이가 나는 구간', ({ gap_segments }) => hasSome(gap_segments)),
    explainAgainst('sc_r0', 'admin', ', 켠 뒤'),
    requireFrom(against('sc_r0', 'admin', ', 해석한 뒤'), '저장된 해석', ({ ai }) => ai !== null),
    share(false),
    requireFrom(against('sc_r0', 'admin', ', 끈 뒤'), '공유하지 않는 라이벌', ({ reason, ai }) => reason === 'rival_not_sharing' && ai === null),
    explainAgainst('sc_r0', 'admin', ', 끈 뒤'),
    against('sc_rival_admin', 'owner', '', 'admin'),
])

const old = (path: string, turn: number) => inParts(3, call(`옛 버전의 ${path} ${turn}`, path, { actor: 'admin' }))
const isLeftOver = ({ plays }: Row) => (plays as { stale: number }).stale > 0 && (plays as { failed: number }).failed > 0
const oldSuite = createSuite('ai-play-old', [
    requireFrom(old('/report', 1), '옛 버전과 실패한 판', isLeftOver),
    ...VIEWS.slice(1).map((path) => old(path, 1)),
    ...[2, 3].flatMap((turn) => VIEWS.map((path) => old(path, turn))),
    ...['sc_a4', 'sc_a25'].map((id) => coach(id, { actor: 'admin' })),
])
/** A profile that is read first brings the plays up to date by itself. */
const oldProfileSuite = createSuite('ai-play-old-profile', [...[1, 2, 3, 4].map((turn) => old('/profile', turn)), old('/report', 5)])

export const RBMS_AI_PLAY_RICH_SUITES = [richSuite, rivalSuite, oldSuite, oldProfileSuite]
