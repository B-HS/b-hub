import { resolve } from 'node:path'
import type { CapturedResponse, CompareCase, CompareSuite } from '../../../types'

/** Copies of what the game sends, which lie beside the tool in the repository of the hub. */
const CONTRACT_DIR = process.env.RBMS_CONTRACT_DIR ?? resolve(import.meta.dir, '../../../../../../contract/rbms')
const PLAYED_AT = Date.UTC(2026, 0, 10)
const DAY_MS = 86_400_000
const HOUR_MS = 3_600_000
const INT_MAX = 2_147_483_647
const KEY_BYTES_MAX = 65_535
const JSON_DEPTH_MAX = 100
const BACKSLASH = String.fromCharCode(92)
const FACE = String.fromCodePoint(0x1f600)

type Body = Record<string, unknown>
type Case = CompareCase<string>
type Suite = CompareSuite<string>

const get = (name: string, path: string, actor?: string): Case => ({ name, request: { path, actor } })
const send = (method: string, name: string, path: string, json: unknown, actor?: string): Case => ({ name, request: { method, path, json, actor } })
const sendText = (name: string, path: string, body: string, actor?: string): Case => ({
    name,
    request: { method: 'POST', path, body, headers: { 'content-type': 'application/json' }, actor },
})

const hashOf = (digit: string) => ({ md5: digit.repeat(32), sha256: digit.repeat(64) })
const CHART = { ...hashOf('a'), title: ' 첫 곡 ', artist: '작곡가', level: 12 }
const ZERO_JUDGE = { pgreat: 0, great: 0, good: 0, bad: 0, poor: 0, miss: 0, fast: 0, slow: 0, combobreak: 0 }
const OPTIONS = { gauge: 'Hard', random: 'Random', scratch_auto: false, lntype: 0, input_device: 'keyboard', assist: [], judge_rate: 100 }

const createScore = (player: string, changes: Body = {}, playedAt = PLAYED_AT) => ({
    chart: CHART,
    player: { id: player },
    mode: 'BEAT_7K',
    clear: 'Hard',
    ex_score: 0,
    judge: { ...ZERO_JUDGE, pgreat: 80, great: 20 },
    total_notes: 100,
    options: OPTIONS,
    played_at: playedAt,
    ...changes,
})

const submit = (name: string, player: string, changes: Body = {}, playedAt = PLAYED_AT) =>
    send('POST', name, '/api/scores', createScore(player, changes, playedAt), player)

const readScoreId = ({ body }: CapturedResponse) => ({ score: (JSON.parse(body) as { score_id?: string }).score_id ?? '' })
const readReplayId = ({ body }: CapturedResponse) => ({ replay: (JSON.parse(body) as { id?: string }).id ?? '' })

const readContract = async (name: string): Promise<Body> => Bun.file(resolve(CONTRACT_DIR, 'client-requests', `${name}.json`)).json()

const SCORE_FILES = [
    ...['14k-2p', 'abandoned', 'autoplay', 'bad', 'charge-note', 'empty-poor-exceeds-poor', 'failed', 'hell-charge-note', 'long-note'],
    ...['max-with-empty-poor', 'normal', 'popn-9k', 'scratch-auto', 'scratch-auto-hard', 'sync-resend', 'trace-normal', 'widened-judge'],
]
const contractScores = await Promise.all(
    SCORE_FILES.map(async (name, index) => {
        const body = await readContract(`score-${name}`)
        // Most of these say that they were played at the same time, which would make them the same run.
        return { name, body: { ...body, player: { id: 'p1' }, played_at: Number(body.played_at) + index * 1000 } as Body }
    }),
)
const replayFiles = await Promise.all(['long', 'random'].map(async (name) => ({ name, body: await readContract(`replay-${name}`) })))
const settingFile = await readContract('settings-blob')
const chartOf = (body: Body) => (body.chart as { md5: string }).md5
const NOW_FIELD = [{ pattern: /(?<="(?:updated|overtaken)_at":)\d{13}/g, label: 'now' }]

/** What the game sends, and what it reads afterwards. */
const contractSuite: Suite = {
    name: 'play-contract',
    cases: [
        ...contractScores.map(({ name, body }) => send('POST', `score-${name}`, '/api/scores', body, 'p1')),
        ...contractScores.map(({ name, body }) => send('POST', `다시 보낸 score-${name}`, '/api/scores', body, 'p1')),
        ...contractScores.map(({ name, body }) => get(`순위 ${name}`, `/api/charts/${chartOf(body)}/ranking?limit=100&page=1`)),
        get('기록', '/api/players/p1/scores?limit=100'),
        ...replayFiles.map(({ name, body }, index) => submit(`replay-${name} 의 곡`, 'p2', { chart: body.chart }, PLAYED_AT + index)),
        ...replayFiles.map(({ name, body }) =>
            send('POST', `replay-${name}`, `/api/charts/${chartOf(body)}/replays`, { ...body, score_id: null }, 'p1'),
        ),
        ...replayFiles.map(({ name, body }) => get(`리플레이 목록 ${name}`, `/api/charts/${chartOf(body)}/replays`)),
        { ...send('PUT', 'settings-blob', '/api/players/p1/settings/player', settingFile, 'p1'), normalize: NOW_FIELD },
        { ...get('저장한 설정', '/api/players/p1/settings/player', 'p1'), normalize: NOW_FIELD },
    ],
}

const withOptions = (changes: Body) => ({ options: { ...OPTIONS, ...changes } })
const withJudge = (changes: Body, others: Body = {}) => ({ judge: { ...ZERO_JUDGE, ...changes }, ...others })
const nest = (depth: number): unknown => (depth <= 1 ? [] : [nest(depth - 1)])
const at = (seconds: number) => PLAYED_AT + seconds * 1000
/** Writes a body in which one text is replaced, for what no JavaScript value can say. */
const rewrite = (body: unknown, from: string, to: string) => JSON.stringify(body).replace(from, () => to)

const scoreSuite: Suite = {
    name: 'play-scores',
    cases: [
        send('POST', '토큰 없이', '/api/scores', createScore('p1')),
        {
            name: '모르는 토큰',
            request: { method: 'POST', path: '/api/scores', json: createScore('p1'), headers: { authorization: 'Bearer rbms_unknown' } },
        },
        send('POST', '쿠키로 보낸 점수', '/api/scores', createScore('owner'), 'owner'),
        submit('첫 점수', 'p1'),
        submit('같은 초의 점수', 'p1', { clear: 'ExHard' }, PLAYED_AT + 999),
        submit('다음 초의 점수', 'p1', withJudge({ pgreat: 90, great: 10 }), at(1)),
        submit('낮은 램프', 'p1', { ...withJudge({ pgreat: 100 }), clear: 'Easy' }, at(2)),
        submit('높은 램프', 'p1', { ...withJudge({ pgreat: 10 }), clear: 'ExHard' }, at(3)),
        submit('빈칸이 없는 곡', 'p2', { chart: { ...CHART, title: '다른 제목' } }),
        submit('제목이 없는 곡', 'p1', { chart: { ...hashOf('b'), md5: '', title: null, artist: '  ', level: 12.5 } }, at(30)),
        submit('제목을 아는 점수', 'p2', { chart: { ...hashOf('b'), title: '나중에 안 제목', artist: '나중', level: 1000 } }),
        submit('레벨이 너무 높은 곡', 'p1', { chart: { ...hashOf('c'), level: 1001 } }, at(31)),
        submit('긴 제목', 'p1', { chart: { ...hashOf('d'), title: FACE.repeat(300), artist: 'a'.repeat(300) } }, at(32)),
        submit('BATTLE', 'p1', { chart: hashOf('e'), mode: 'BEAT_14K', ...withOptions({ assist: ['BATTLE'] }), total_notes: 201 }, at(33)),
        submit(
            'BATTLE 이 아닌 14K',
            'p1',
            {
                chart: { ...hashOf('f'), md5: '' },
                mode: 'BEAT_14K',
                ...withOptions({ assist: ['OTHER'] }),
                total_notes: 201,
            },
            at(34),
        ),
        submit('자동 스크래치', 'p1', withOptions({ scratch_auto: true }), at(10)),
        submit('자동 스크래치 표시', 'p1', { ...withOptions({ assist: ['AUTO_SCRATCH'] }), clear: 'LightAssistEasy' }, at(11)),
        submit('약한 보조', 'p1', { ...withOptions({ assist: ['AUTO_SCRATCH'], gauge: 'ExHard' }), clear: 'LightAssistEasy' }, at(12)),
        submit('다른 보조', 'p1', withOptions({ assist: ['CUSTOM_JUDGE'], judge_rate: 120, total_override: 300, autoplay: true }), at(13)),
        submit('다른 규칙', 'p1', { rule: 'LR2' }, at(14)),
        submit('소문자 규칙', 'p1', { rule: 'beatoraja' }, at(15)),
        submit('다시 보낸 다른 규칙', 'p1', { rule: 'beatoraja' }, at(14)),
        submit('나눈 판정', 'p1', withJudge({ epg: 8, egr: 1, epr: 1, pgreat: 10 }, { total_notes: 10 }), at(16)),
        submit('맞지 않는 EX', 'p1', { ex_score: 199 }, at(20)),
        submit('노트보다 많은 판정', 'p1', { total_notes: 99 }, at(20)),
        submit('노트 수가 없는 점수', 'p1', { total_notes: undefined }, at(20)),
        submit('너무 큰 최고 EX', 'p1', { max_ex_score: 201 }, at(20)),
        submit('너무 작은 BP', 'p1', withJudge({ pgreat: 80, bad: 5, miss: 2 }, { minbp: 6 }), at(20)),
        submit('닿을 수 없는 램프', 'p1', withJudge({ pgreat: 80, poor: 1 }, { clear: 'FullCombo' }), at(20)),
        submit('빈 POOR 가 있는 MAX', 'p1', withJudge({ pgreat: 100, miss: 3 }, { clear: 'Max' }), at(21)),
        submit('POPN 의 BAD', 'p1', withJudge({ pgreat: 100, bad: 9 }, { clear: 'FullCombo', mode: 'popn-9k' }), at(22)),
        submit('INT 를 넘는 BP', 'p1', withJudge({ bad: INT_MAX, miss: INT_MAX }, { mode: 'POPN_9K' }), at(23)),
        submit('미래의 점수', 'p1', {}, Date.now() + DAY_MS),
        submit('남의 이름', 'p1', { player: { id: 'p2' } }),
        submit('손님의 이름', 'p1', { player: { id: 'guest' } }),
        submit('대문자 이름', 'p1', { player: { id: 'P1' } }),
        submit('모르는 규격', 'p1', { api_version: 2 }),
        submit('짧은 해시', 'p1', { chart: { md5: 'a'.repeat(32), sha256: '' } }),
        submit('끝까지 찬 수', 'p3', {
            ...{ chart: hashOf('1'), mode: `BEAT_7K${'X'.repeat(70)}` },
            ...{ total_notes: INT_MAX, max_ex_score: INT_MAX, max_combo: INT_MAX, passnotes: INT_MAX, gauge_value: 3.402823466e38 },
            ...withJudge({
                pgreat: 1_073_741_823,
                great: 1,
                fast: INT_MAX,
                slow: INT_MAX,
                combobreak: INT_MAX,
                empty_poor: INT_MAX,
                avgjudge: -Number.MAX_SAFE_INTEGER,
            }),
            ...{
                judge_algorithm: 'X'.repeat(70),
                rule: 'X'.repeat(70),
                skin: 'X'.repeat(70),
                client: 'X'.repeat(70),
                client_platform: 'X'.repeat(70),
            },
            seed: -5,
            extra: { deep: nest(JSON_DEPTH_MAX - 1), whole: 5, part: 1.5, large: 1e21, text: `한글 "${FACE}"` },
            ...withOptions({
                ...{ lntype: INT_MAX, option: Number.MAX_SAFE_INTEGER, judge_rate: INT_MAX, offset_ms: -INT_MAX - 1, hispeed: 1e300 },
                ...{ lift: 3.402823466e38, lane_cover: -3.402823466e38, green_number: 1e12, input_device: 'X'.repeat(70), random_p2: 'AllScratch' },
            }),
        }),
        submit(
            '반올림하는 초록 숫자',
            'p3',
            { ...withOptions({ green_number: 309.5, hispeed: 0.1, lift: 0.1 }), extra: { ['k'.repeat(KEY_BYTES_MAX)]: 1 } },
            at(1),
        ),
        submit('음수인 초록 숫자', 'p3', withOptions({ green_number: -2.5 }), at(2)),
        submit('너무 깊은 extra', 'p3', { extra: { deep: nest(JSON_DEPTH_MAX) } }, at(3)),
        submit('너무 긴 이름의 extra', 'p3', { extra: { ['가'.repeat(KEY_BYTES_MAX / 3 + 1)]: 1 } }, at(3)),
        sendText('소수점이 있는 정수', '/api/scores', rewrite(createScore('p3', {}, at(4)), '"total_notes":100', '"total_notes":100.0'), 'p3'),
        sendText('u64 의 끝인 seed', '/api/scores', rewrite(createScore('p3', { seed: 7 }, at(5)), '"seed":7', '"seed":18446744073709551615'), 'p3'),
        sendText(
            '짝 없는 서로게이트',
            '/api/scores',
            rewrite(createScore('p3', { extra: { note: 'X' } }, at(6)), '"X"', `"${BACKSLASH}ud800"`),
            'p3',
        ),
        sendText('깨진 본문', '/api/scores', '{', 'p3'),
        sendText('빈 본문', '/api/scores', '', 'p3'),
        send('POST', '너무 큰 본문', '/api/scores', createScore('p3', { extra: { text: 'a'.repeat(256 * 1024) } }), 'p3'),
        get('순위', `/api/charts/${CHART.md5}/ranking`),
        get('자동 스크래치를 넣은 순위', `/api/charts/${CHART.sha256}/ranking?include_scratch_auto=TRUE`),
        get('p1 의 기록', '/api/players/p1/scores?limit=100'),
    ],
}

const RANKED: [string, string, number, number, Body?][] = [
    ['p1', 'Hard', 90, 5],
    ['p2', 'Hard', 90, 9],
    ['p3', 'Hard', 90, 9],
    ['p4', 'Easy', 100, 0],
    ['p5', 'Hard', 80, 20, { lntype: 1 }],
    ['p6', 'LightAssistEasy', 70, 3, { scratch_auto: true, gauge: 'Hard' }],
    ['p7', 'LightAssistEasy', 90, 3, { scratch_auto: true, gauge: 'Easy' }],
    ['p1', 'LightAssistEasy', 90, 3, { scratch_auto: true, gauge: 'Easy' }],
    ['p4', 'Easy', 100, 0, { scratch_auto: true }],
    ['p5', 'ExHard', 80, 20, { scratch_auto: true, lntype: 1 }],
]
const RANKING = `/api/charts/${CHART.sha256}/ranking`
const BEST = `/api/charts/${CHART.md5}/best`
const RANKING_QUERIES = [
    ...['', '?limit=2', '?limit=2&page=2', '?limit=2&page=9', '?limit=5.0', '?limit=0', '?limit=501', '?limit=a', '?limit=', '?page=0'],
    ...['?page=9007199254740991', '?limit=1&limit=3', '?lnmode=0', '?lnmode=1', '?lnmode=2', '?lnmode=3', '?lnmode='],
    ...['?include_scratch_auto=true', '?include_scratch_auto=false', '?include_scratch_auto=1', '?include_scratch_auto=true&lnmode=1'],
]

const rankingSuite: Suite = {
    name: 'play-rankings',
    cases: [
        ...RANKED.map(([player, clear, pgreat, minbp, options = {}], index) =>
            submit(`점수 ${index}`, player, { clear, minbp, ...withJudge({ pgreat, great: 100 - pgreat }), ...withOptions(options) }, at(index)),
        ),
        ...RANKING_QUERIES.map((query) => get(`순위${query}`, `${RANKING}${query}`)),
        send('PUT', '라이벌', '/api/players/p1/rivals', { rivals: ['p2', 'P5', 'p1', 'nobody', 'p2'] }, 'p1'),
        ...['p1', 'P1', 'p2', 'nobody', ''].map((id) => get(`${id} 의 라이벌 순위`, `${RANKING}?rival_of=${id}`)),
        get('라이벌 순위의 둘째 쪽', `${RANKING}?rival_of=p1&limit=1&page=2&include_scratch_auto=true`),
        ...['p1', 'P2', 'p3', 'p4', 'p5', 'p6', 'owner', 'nobody'].map((id) => get(`${id} 의 최고`, `${BEST}?player=${id}`)),
        ...['p1', 'p4', 'p5', 'p6', 'p7'].map((id) => get(`${id} 의 자동 스크래치 최고`, `${BEST}?player=${id}&include_scratch_auto=true`)),
        get('LN 의 최고', `${BEST}?player=p5&lnmode=1`),
        get('다른 LN 의 최고', `${BEST}?player=p5&lnmode=0`),
        get('이름 없는 최고', BEST),
        get('빈 이름의 최고', `${BEST}?player=`),
        ...['ranking', 'best?player=p1', 'replays'].flatMap((part) => [
            get(`모르는 곡의 ${part}`, `/api/charts/${'0'.repeat(64)}/${part}`),
            get(`모르는 md5 의 ${part}`, `/api/charts/${'0'.repeat(32)}/${part}`),
            get(`해시가 아닌 ${part}`, `/api/charts/${'A'.repeat(32)}/${part}`),
        ]),
        get('해시도 쿼리도 틀림', '/api/charts/x/ranking?limit=0'),
    ],
}

const EVENTS = [
    { t_us: 0, lane: 1, press: true },
    { t_us: 120_000, lane: 1, press: false, unknown: 1 },
    { t_us: -1_000, lane: 0, press: true },
]
const REPLAYS = `/api/charts/${CHART.md5}/replays`
const REPLAY = { format: 'rbms-us-v1', events: EVENTS }
const FULL_REPLAY = {
    ...REPLAY,
    ...{ api_version: 1, id: null, chart: hashOf('a'), mode: 'BEAT_7K', random: 'SRandom', random_p2: 'Mirror', seed: 42 },
    ...{ lntype: 1, offset_ms: -3, judge_rate: 100, scratch_auto: true, constant: true, gauge: 'Hard', extra: { a: 1 } },
    ...{ client_build_sha256: 'Z'.repeat(64), event_count: 9, duration_us: 5, size: 4096 },
}
const EMPTY_FIELDS = {
    ...{ chart: null, score_id: null, random: null, random_p2: null, seed: null, gauge: null },
    ...{ client_build_sha256: null, event_count: null, duration_us: null, size: null },
}
const upload = (name: string, body: unknown, actor: string, path = REPLAYS) => send('POST', name, path, body, actor)

const replaySuite: Suite = {
    name: 'play-replays',
    cases: [
        { ...submit('점수', 'p1'), save: readScoreId },
        send('POST', '토큰 없는 리플레이', REPLAYS, REPLAY),
        {
            name: '점수의 리플레이',
            request: ({ score }) => ({ method: 'POST', path: REPLAYS, json: { ...FULL_REPLAY, score_id: score }, actor: 'p1' }),
            save: readReplayId,
        },
        {
            name: '같은 점수의 리플레이',
            request: ({ score }) => ({ method: 'POST', path: REPLAYS, json: { ...REPLAY, score_id: score }, actor: 'p1' }),
        },
        {
            name: '남의 점수의 리플레이',
            request: ({ score }) => ({ method: 'POST', path: REPLAYS, json: { ...REPLAY, score_id: score }, actor: 'p2' }),
        },
        { name: '리플레이', request: ({ replay }) => ({ path: `/api/replays/${replay}` }) },
        upload('가장 짧은 리플레이', { events: [] }, 'p2'),
        upload('빈 점수의 리플레이', { ...REPLAY, score_id: '' }, 'p2'),
        upload('널이 많은 리플레이', { ...REPLAY, ...EMPTY_FIELDS }, 'p2'),
        upload('sha256 만 아는 곡', REPLAY, 'p2', `/api/charts/${'9'.repeat(64)}/replays`),
        upload('본문이 아는 곡', { ...REPLAY, chart: { sha256: CHART.sha256 } }, 'p2', `/api/charts/${'9'.repeat(32)}/replays`),
        upload('해시가 아닌 곡', { ...REPLAY, chart: { sha256: CHART.sha256 } }, 'p2', '/api/charts/x/replays'),
        upload('모르는 곡', REPLAY, 'p2', `/api/charts/${'9'.repeat(32)}/replays`),
        upload('사건이 없는 본문', {}, 'p3'),
        upload('틀린 사건', { events: [...EVENTS, { t_us: 1.5, lane: 0, press: true }] }, 'p3'),
        upload('음수인 레인', { events: [{ t_us: 1, lane: -1, press: true }] }, 'p3'),
        upload('짧은 빌드', { ...REPLAY, client_build_sha256: 'a'.repeat(63) }, 'p3'),
        upload('음수인 길이', { ...REPLAY, duration_us: -1 }, 'p3'),
        upload('긴 점수 id', { ...REPLAY, score_id: 'a'.repeat(37) }, 'p3'),
        upload('너무 큰 리플레이', { ...REPLAY, extra: { text: 'a'.repeat(4 * 1024 * 1024) } }, 'p3'),
        get('없는 리플레이', '/api/replays/rp_none'),
        ...['?limit=1&player=p1', '?limit=201', '?player=nobody', '?player=', '?player=P1'].map((query) => get(`목록${query}`, `${REPLAYS}${query}`)),
        get('리플레이가 있는 순위', RANKING),
        get('리플레이가 있는 최고', `${BEST}?player=p1`),
        get('리플레이가 있는 기록', '/api/players/p1/scores'),
        ...Array.from({ length: 11 }, (_, index) => upload(`리플레이 ${index}`, { events: [] }, 'p4')),
    ],
}

const overtaking = (player: string, digit: string, pgreat: number, hours: number, options: Body = {}) =>
    submit(
        `${player} ${digit} ${hours}시간 전`,
        player,
        { chart: { ...hashOf(digit), title: '', artist: '' }, ...withJudge({ pgreat, great: 100 - pgreat }), ...withOptions(options) },
        Date.now() - hours * HOUR_MS,
    )
const HISTORY_QUERIES = [
    ...['since=0', `since=${PLAYED_AT}`, 'since=-1', 'since=', 'mode=BEAT_7K', 'mode=', 'mode=beat_7k'],
    ...[`mode=${'a'.repeat(17)}`, 'limit=101', 'limit=2&page=2'],
]

const playerSuite: Suite = {
    name: 'play-players',
    cases: [
        overtaking('p1', 'a', 80, 20),
        overtaking('p2', 'a', 70, 30),
        overtaking('p2', 'a', 85, 10),
        overtaking('p2', 'a', 90, 5),
        overtaking('p1', 'b', 80, 2),
        overtaking('p2', 'b', 85, 9),
        overtaking('p1', 'c', 80, 40, { scratch_auto: true }),
        overtaking('p3', 'c', 85, 30),
        overtaking('p3', 'c', 95, 25, { scratch_auto: true }),
        overtaking('p1', 'd', 80, 900),
        overtaking('p3', 'd', 85, 800),
        overtaking('p3', 'd', 95, 1),
        get('라이벌이 없는 추월', '/api/players/p1/rival-overtakes', 'p1'),
        send('PUT', '라이벌', '/api/players/p1/rivals', { rivals: ['p2', 'p3'] }, 'p1'),
        { ...get('추월', '/api/players/p1/rival-overtakes', 'p1'), normalize: NOW_FIELD },
        get('남의 추월', '/api/players/p2/rival-overtakes', 'p1'),
        get('비로그인의 추월', '/api/players/p1/rival-overtakes'),
        get('웹의 추월', '/api/players/owner/rival-overtakes', 'owner'),
        ...['p1', 'P1', 'owner', 'nobody', encodeURIComponent(FACE)].flatMap((id) => [
            get(`플레이어 ${id}`, `/api/players/${id}`),
            get(`라이벌 ${id}`, `/api/players/${id}/rivals`),
            get(`기록 ${id}`, `/api/players/${id}/scores?limit=3`),
        ]),
        ...HISTORY_QUERIES.map((query) => get(`기록 ${query}`, `/api/players/p1/scores?${query}`)),
        send('PUT', '웹의 라이벌', '/api/players/owner/rivals', { rivals: ['p1'] }, 'owner'),
        send('PUT', '남의 라이벌', '/api/players/p2/rivals', { rivals: ['p1'] }, 'p1'),
        send('PUT', '비로그인의 라이벌', '/api/players/p1/rivals', { rivals: ['p1'] }),
        send('PUT', '틀린 라이벌', '/api/players/p1/rivals', { rivals: ['p2', ''] }, 'p1'),
        send('PUT', '많은 라이벌', '/api/players/p1/rivals', { rivals: Array.from({ length: 101 }, () => 'p2') }, 'p1'),
        send('PUT', '라이벌 비우기', '/api/players/p1/rivals', { rivals: [] }, 'p1'),
    ],
}

const SETTING = '/api/players/p1/settings/player'
const readUpdatedAt = ({ body }: CapturedResponse) => ({ updatedAt: String((JSON.parse(body) as { updated_at?: number }).updated_at ?? '') })
const store = (name: string, path: string, json: unknown, actor?: string): Case => ({ ...send('PUT', name, path, json, actor), normalize: NOW_FIELD })
const load = (name: string, path: string, actor?: string): Case => ({ ...get(name, path, actor), normalize: NOW_FIELD })

const settingSuite: Suite = {
    name: 'play-settings',
    cases: [
        load('없는 설정', SETTING, 'p1'),
        store('없는데 옛 시각', SETTING, { content: '(1)', base_updated_at: 5 }, 'p1'),
        { ...store('첫 설정', SETTING, { content: `(1) ${FACE}`, base_updated_at: 0, format: 'ron' }, 'p1'), save: readUpdatedAt },
        store('있는데 처음', SETTING, { content: '(2)', base_updated_at: 0 }, 'p1'),
        store('옛 시각', SETTING, { content: '(2)', base_updated_at: 1 }, 'p1'),
        {
            name: '맞는 시각',
            request: ({ updatedAt }) => ({ method: 'PUT', path: SETTING, json: { content: '(3)', base_updated_at: Number(updatedAt) }, actor: 'p1' }),
            normalize: NOW_FIELD,
        },
        store('시각 없이', SETTING, { content: '(4)', format: 'json', name: 'other', updated_at: 3, extra: { a: 1 }, api_version: 2 }, 'p1'),
        load('설정', SETTING, 'p1'),
        load('대문자 이름의 설정', '/api/players/p1/settings/PLAYER', 'p1'),
        load('남의 설정', '/api/players/p2/settings/player', 'p1'),
        load('비로그인의 설정', SETTING),
        store('남의 설정 저장', '/api/players/p2/settings/player', { content: '' }, 'p1'),
        store('비로그인의 설정 저장', SETTING, { content: '' }),
        store('틀린 이름', '/api/players/p1/settings/a%20b', { content: '' }, 'p1'),
        store('긴 이름', `/api/players/p1/settings/${'a'.repeat(65)}`, { content: '' }, 'p1'),
        store('내용 없는 설정', SETTING, {}, 'p1'),
        store('빈 이름이 든 본문', SETTING, { content: '', name: '' }, 'p1'),
        store('긴 형식', SETTING, { content: '', format: 'a'.repeat(17) }, 'p1'),
        store('너무 큰 설정', SETTING, { content: 'a'.repeat(256 * 1024) }, 'p1'),
        store('웹의 설정', '/api/players/owner/settings/player', { content: '(웹)' }, 'owner'),
        load('웹의 설정 목록', '/api/fe/me/settings', 'owner'),
        load('비로그인의 설정 목록', '/api/fe/me/settings'),
        ...Array.from({ length: 17 }, (_, index) => store(`이름 ${index}`, `/api/players/p2/settings/n${index}`, { content: '()' }, 'p2')),
        store('이름이 다 찬 뒤의 저장', '/api/players/p2/settings/n0', { content: '(1)' }, 'p2'),
    ],
}

const BLOCKLIST = '/api/admin/chart-blocklist'
const BUILDS = '/api/admin/builds'
const PACK = { id: 'pack-1', label: ' 묶음 ' }
const block = (digits: string[], source = PACK) => ({ source, charts: digits.map((digit) => ({ ...hashOf(digit), path: `/곡/${digit}.bms` })) })
const BUILD = {
    sha256: 'c'.repeat(64),
    version: '1.0.6',
    platform: 'macos',
    channel: 'beta',
    released_at: 1_790_000_000_000,
    trusted: true,
    note: '메모',
}
const WRONG_LISTS = [
    block([]),
    block(['a'], { id: 'Pack', label: 'a' }),
    block(['a'], { id: 'a--b', label: 'a' }),
    block(['a'], { id: 'a', label: '  ' }),
    { source: PACK, charts: [{ ...hashOf('a'), path: '' }] },
    { source: PACK, charts: [{ md5: 'A'.repeat(32), sha256: 'a'.repeat(64), path: 'a' }] },
]

const NO_TOKEN_OF_HUB = { status: 401, reason: '관리자의 스크립트는 hub 의 토큰을 보낸다. 게임의 토큰은 모르는 토큰이다' }
/** The token of a script is another one in the new hub, so the original also writes down when that of the game was used. */
const withoutTokens = (cases: Case[]) => cases.map((entry): Case => ({ ...entry, ignoredTables: ['rbms_api_token'] }))

const adminSuite: Suite = {
    name: 'play-admin',
    cases: withoutTokens([
        ...['p1', 'owner', undefined].flatMap((actor) => [
            get(`${actor} 의 빌드`, BUILDS, actor),
            send('POST', `${actor} 의 빌드 저장`, BUILDS, BUILD, actor),
            { ...get(`${actor} 의 차단 목록`, BLOCKLIST, actor), intended: NO_TOKEN_OF_HUB },
            { ...send('PUT', `${actor} 의 차단`, BLOCKLIST, block(['a']), actor), intended: NO_TOKEN_OF_HUB },
        ]),
        get('관리자 세션의 차단 목록', BLOCKLIST, 'admin'),
        get('빈 빌드', BUILDS, 'admin'),
        send('POST', '빌드', BUILDS, BUILD, 'admin'),
        send('POST', '짧은 빌드', BUILDS, { sha256: 'd'.repeat(64) }, 'admin'),
        send('POST', '고친 빌드', BUILDS, { ...BUILD, trusted: false, note: '' }, 'admin'),
        send('POST', '틀린 빌드', BUILDS, { ...BUILD, sha256: 'c'.repeat(63) }, 'admin'),
        send('POST', '긴 판', BUILDS, { ...BUILD, version: 'a'.repeat(33) }, 'admin'),
        get('빌드 목록', BUILDS, 'admin'),
        submit('믿지 않는 빌드', 'p1', { client_build_sha256: 'c'.repeat(64) }),
        submit('믿는 빌드', 'p1', { client_build_sha256: 'd'.repeat(64) }, at(1)),
        submit('모르는 빌드', 'p1', { client_build_sha256: 'e'.repeat(64) }, at(2)),
        submit('빈 빌드로 친 점수', 'p1', { client_build_sha256: '' }, at(3)),
        send('PUT', '차단', BLOCKLIST, block(['a', 'b', 'b']), 'script'),
        send('PUT', '다시 차단', BLOCKLIST, block(['a', 'c'], { id: 'pack-2', label: '둘째' }), 'script'),
        ...WRONG_LISTS.map((body, index) => send('PUT', `틀린 차단 ${index}`, BLOCKLIST, body, 'script')),
        get('차단 목록', BLOCKLIST, 'script'),
        submit('차단된 곡', 'p1', {}, at(4)),
        submit('md5 가 차단된 곡', 'p1', { chart: { md5: 'b'.repeat(32), sha256: '7'.repeat(64) } }, at(4)),
        upload('차단된 곡의 리플레이', REPLAY, 'p1'),
        upload('본문의 md5 가 차단된 리플레이', { ...REPLAY, chart: { md5: 'c'.repeat(32) } }, 'p1', `/api/charts/${'7'.repeat(64)}/replays`),
        get('차단된 곡의 순위', RANKING),
    ]),
}

export const RBMS_PLAY_SUITES = [contractSuite, scoreSuite, rankingSuite, replaySuite, playerSuite, settingSuite, adminSuite]
