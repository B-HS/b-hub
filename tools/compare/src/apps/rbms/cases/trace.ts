import { resolve } from 'node:path'
import type { CapturedResponse, CompareCase, CompareSuite } from '../../../types'

/** Copies of what the game sends, which lie beside the tool in the repository of the hub. */
const CONTRACT_DIR = process.env.RBMS_CONTRACT_DIR ?? resolve(import.meta.dir, '../../../../../../contract/rbms')
const SECOND_MS = 1000
const TRACE_MAX_BYTES = 2 * 1024 * 1024
const PATTERN_MAX_BYTES = 4 * 1024 * 1024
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

type Row = Record<string, unknown>
type Case = CompareCase<string>
type Suite = CompareSuite<string>
type Trace = Row & { chart: { md5: string; sha256: string }; notes: Record<string, number[]> }
type Run = { name: string; trace: Trace; score: Row }

const readContract = async <Body>(path: string): Promise<Body> => Bun.file(resolve(CONTRACT_DIR, `${path}.json`)).json()
const runs = await Promise.all(
    Object.entries(RUNS).map(async ([name, score]): Promise<Run> => ({
        name,
        trace: await readContract(`client-requests/trace-${name}`),
        score: await readContract(`client-requests/score-${score}`),
    })),
)
const charts = await Promise.all(
    ['basic-160', 'scratch-mix', 'soflan-ln'].map(async (name) => ({ name, body: await readContract<Row>(`training-chart/${name}.pattern`) })),
)
const findRun = (name: string) => {
    const run = runs.find((candidate) => candidate.name === name)
    if (!run) throw new Error(`계약에 없는 추적입니다: ${name}`)
    return run
}
const NORMAL = findRun('normal')

const readScoreId = ({ body }: CapturedResponse) => ({ score: (JSON.parse(body) as { score_id?: string }).score_id ?? '' })
const send = (method: string, name: string, path: string, json?: unknown, actor?: string): Case => ({ name, request: { method, path, json, actor } })
const tracesOf = (hash: string) => `/api/charts/${hash}/traces`

/** Several of these say that they were played at the same time, which would make them the same run. */
const submit = ({ name, score }: Run, player: string, seconds: number): Case => ({
    ...send(
        'POST',
        `${name} 의 점수 ${seconds}`,
        '/api/scores',
        { ...score, player: { id: player }, played_at: Number(score.played_at) + seconds * SECOND_MS },
        player,
    ),
    save: readScoreId,
})
/** Sends a trace for the run that was stored last. */
const upload = (name: string, { trace }: Run, changes: Row = {}, actor = 'p1', hash = trace.chart.md5): Case => ({
    name,
    request: ({ score }) => ({ method: 'POST', path: tracesOf(hash), json: { ...trace, score_id: score, ...changes }, actor }),
})

const patternOf = ({ trace: { chart, notes, tempo } }: Run, changes: Row = {}) => ({
    ...{ format: 'rbms-chart-pattern', version: 1, parser_version: 5, ...chart, mode: 'BEAT_7K', declared_ln: null, has_undefined_ln: false },
    ...{ uses_control_flow: false, init_bpm: 150, total: 260.5, rank: 2, play_level: null, playable_notes: notes.lane?.length },
    notes: {
        time_us: notes.time_us,
        lane: notes.lane,
        kind: notes.kind?.map((kind) => (kind === 3 ? 2 : kind)),
        section: notes.time_us?.map((time) => time / 1_600_000),
    },
    tempo,
    ...changes,
})
const putPattern = (name: string, pattern: Row, actor: string | null = 'script', md5 = String(pattern.md5)) => ({
    ...send('PUT', name, `/api/admin/chart-patterns/${md5}`, pattern, actor ?? undefined),
    extraStatements: { count: 1, reason: '관리자에게 이어진 게임 계정을 찾는다' },
})

/** The token of a script is another one in the new hub, so the original also writes down when that of the game was used. */
const withoutTokens = (cases: Case[]) => cases.map((entry): Case => ({ ...entry, ignoredTables: ['rbms_api_token'] }))
const NO_TOKEN_OF_HUB = { status: 401, reason: '관리자의 스크립트는 hub 의 토큰을 보낸다. 게임의 토큰은 모르는 토큰이다' }

const USAGE = '/api/admin/traces/usage'
const COVERAGE = '/api/admin/chart-patterns/coverage'
const REPEAT_TRACES = '/api/admin/traces/recompute'
const REPEAT_PATTERNS = '/api/admin/chart-patterns/recompute'
const SHARING = '/api/fe/me/traces/sharing'

const contractSuite: Suite = {
    name: 'trace-contract',
    cases: withoutTokens([
        ...runs.flatMap((run, index) => [
            submit(run, 'p1', index),
            upload(`${run.name} 의 추적`, run),
            upload(`다시 보낸 ${run.name} 의 추적`, run, { lntype: 2 }),
        ]),
        putPattern('곡의 패턴', patternOf(NORMAL)),
        // One less, so that nobody has as much as somebody else.
        ...runs
            .slice(1)
            .flatMap((run, index) => [submit(run, 'p2', index), upload(`패턴이 있는 ${run.name} 의 추적`, run, {}, 'p2', run.trace.chart.sha256)]),
        send('GET', '사용량', USAGE, undefined, 'script'),
    ]),
}

const [firstTime = 0, ...otherTimes] = NORMAL.trace.notes.time_us ?? []
const withNotes = (columns: Record<string, number[]>) => ({ notes: { ...NORMAL.trace.notes, ...columns } })
const withState = (state: number) => withNotes({ state: [state, ...(NORMAL.trace.notes.state ?? []).slice(1)] })

const refusalSuite: Suite = {
    name: 'trace-refusals',
    cases: withoutTokens([
        submit(NORMAL, 'p1', 0),
        send('POST', '토큰 없는 추적', tracesOf(NORMAL.trace.chart.md5), NORMAL.trace),
        upload('쿠키로 보낸 추적', NORMAL, {}, 'owner'),
        upload('남의 점수의 추적', NORMAL, {}, 'p2'),
        upload('없는 점수의 추적', NORMAL, { score_id: 'sc_none' }),
        upload('해시가 아닌 곡', NORMAL, {}, 'p1', 'x'),
        upload('다른 곡의 주소', NORMAL, {}, 'p1', 'a'.repeat(32)),
        upload('다른 곡의 본문', NORMAL, { chart: { md5: '', sha256: 'a'.repeat(64) } }),
        upload('다른 모드', NORMAL, { mode: 'BEAT_14K' }),
        upload('다른 LN', NORMAL, { lntype: 1 }),
        upload('다른 배치', NORMAL, { random: 'Mirror' }),
        upload('자동 스크래치', NORMAL, { auto_lanes: [false, true] }),
        ...[0, 1, 2, 3, 4, 5].map((state) => upload(`다른 판정 ${state}`, NORMAL, withState(state))),
        upload('빈 POOR 가 많은 추적', NORMAL, { empty_poors: { time_us: [1], lane: [1] } }),
        upload('짧은 열', NORMAL, withNotes({ lane: [] })),
        upload('너무 이른 노트', NORMAL, withNotes({ time_us: [-1, ...otherTimes] })),
        upload('소수인 시각', NORMAL, withNotes({ time_us: [firstTime + 0.5, ...otherTimes] })),
        upload('빈 추적', NORMAL, { notes: null }),
        send('POST', '빈 본문', tracesOf(NORMAL.trace.chart.md5), {}, 'p1'),
        // The original does not count this one, so another player sends it.
        upload('너무 큰 추적', NORMAL, { extra: 'a'.repeat(TRACE_MAX_BYTES) }, 'p3'),
        send(
            'PUT',
            '차단',
            '/api/admin/chart-blocklist',
            { source: { id: 'a', label: 'a' }, charts: [{ md5: 'e'.repeat(32), sha256: 'e'.repeat(64), path: 'a' }] },
            'script',
        ),
        upload('차단된 곡의 추적', NORMAL, { chart: { md5: 'e'.repeat(32), sha256: NORMAL.trace.chart.sha256 } }),
        upload('md5 를 모르는 추적', NORMAL, { chart: { ...NORMAL.trace.chart, md5: '' }, extra: 1 }),
        ...Array.from({ length: 12 }, (_, index) => send('POST', `한도 ${index}`, tracesOf(NORMAL.trace.chart.md5), {}, 'p1')),
    ]),
}

const layout = patternOf(NORMAL)

const patternSuite: Suite = {
    name: 'trace-patterns',
    cases: withoutTokens([
        ...['p1', 'admin', undefined].flatMap((actor) =>
            [
                putPattern(`${actor} 의 패턴`, layout, actor ?? null),
                send('GET', `${actor} 의 범위`, COVERAGE, undefined, actor),
                send('POST', `${actor} 의 다시 계산`, REPEAT_PATTERNS, {}, actor),
                send('GET', `${actor} 의 사용량`, USAGE, undefined, actor),
                send('POST', `${actor} 의 추적 다시 계산`, REPEAT_TRACES, {}, actor),
            ].map((entry): Case => ({ ...entry, intended: NO_TOKEN_OF_HUB })),
        ),
        putPattern('첫 패턴', layout),
        putPattern('순서가 다른 같은 패턴', Object.fromEntries(Object.entries({ ...layout, extra: 1 }).toReversed())),
        putPattern('새 파서의 패턴', { ...layout, parser_version: 6 }),
        putPattern('다른 내용의 패턴', { ...layout, parser_version: 6, declared_ln: 'cn', init_bpm: 1e21 }),
        ...charts.map(({ name, body }) => putPattern(`${name} 의 패턴`, body)),
        putPattern('빈 패턴', { ...layout, md5: 'b'.repeat(32), notes: { time_us: [], lane: [], kind: [], section: [] }, tempo: [] }),
        putPattern('다른 주소', layout, 'script', 'c'.repeat(32)),
        putPattern('해시가 아닌 주소', layout, 'script', 'NOT-A-MD5'),
        putPattern('틀린 패턴', { ...layout, mode: 'BEAT_14K' }),
        putPattern('너무 큰 패턴', { ...layout, extra: 'a'.repeat(PATTERN_MAX_BYTES) }),
        send('GET', '범위', COVERAGE, undefined, 'script'),
        ...[{ limit: 0 }, { limit: 201 }, { limit: 1.5 }, { after: 'x' }, []].map((body, index) =>
            send('POST', `틀린 다시 계산 ${index}`, REPEAT_PATTERNS, body, 'script'),
        ),
        send('POST', '한 곡씩 다시 계산', REPEAT_PATTERNS, { limit: 1 }, 'script'),
        send('POST', '이어서 다시 계산', REPEAT_PATTERNS, { limit: 1, after: '00000000000000000000000000000001' }, 'script'),
        send('POST', '남은 곡의 다시 계산', REPEAT_PATTERNS, {}, 'script'),
    ]),
}

const repeatSuite: Suite = {
    name: 'trace-repeat',
    cases: withoutTokens([
        send('GET', '뒤처진 분석의 수', USAGE, undefined, 'script'),
        ...[{ limit: 0 }, { limit: 201 }, { after: '' }, { after: 'a'.repeat(37) }].map((body, index) =>
            send('POST', `틀린 다시 계산 ${index}`, REPEAT_TRACES, body, 'script'),
        ),
        send('POST', '둘만 다시 계산', REPEAT_TRACES, { limit: 2 }, 'script'),
        send('POST', '이어서 다시 계산', REPEAT_TRACES, { limit: 2, after: 'tr_seed-2' }, 'script'),
        send('POST', '남은 것이 없는 다시 계산', REPEAT_TRACES, { after: null }, 'script'),
        send('GET', '다시 계산한 뒤의 사용량', USAGE, undefined, 'script'),
    ]),
}

const NOW_FIELD = [{ pattern: /(?<="updated_at":)\d{13}/g, label: 'now' }]
const change = (name: string, json: unknown, actor?: string): Case => ({ ...send('PUT', name, SHARING, json, actor), normalize: NOW_FIELD })
const show = (name: string, actor?: string): Case => ({ ...send('GET', name, SHARING, undefined, actor), normalize: NOW_FIELD })

const sharingSuite: Suite = {
    name: 'trace-sharing',
    cases: [
        { ...show('처음의 공유', 'owner'), extraStatements: { count: 1, reason: '앱의 스위치를 읽는다' } },
        show('비로그인의 공유'),
        show('게임의 공유', 'p1'),
        change('공유 켜기', { rival_segments: true, extra: 1 }, 'owner'),
        show('켠 공유', 'owner'),
        change('공유 끄기', { rival_segments: false }, 'owner'),
        show('끈 공유', 'owner'),
        change('비로그인의 바꾸기', { rival_segments: true }),
        change('게임의 바꾸기', { rival_segments: true }, 'p1'),
        ...[{}, { rival_segments: 1 }, { rival_segments: null }].map((body, index) => change(`틀린 공유 ${index}`, body, 'owner')),
        ...Array.from({ length: 6 }, (_, index) => change(`한도 ${index}`, { rival_segments: true }, 'owner')),
    ],
}

export const RBMS_TRACE_SUITES = [contractSuite, refusalSuite, patternSuite, repeatSuite, sharingSuite]
