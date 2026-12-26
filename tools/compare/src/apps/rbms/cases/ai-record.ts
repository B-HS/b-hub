import type { CapturedResponse, CompareCase, CompareSuite, Normalizer, RequestSpec, Saved, UpstreamFixture } from '../../../types'

const ORIGIN = 'https://rbms.example.test'
const AI = '/api/fe/me/ai'
const KEY = 'made-up-key-0123456789'
const RECOMMEND = `${AI}/recommend`
const FOLDER = `${AI}/practice-folder`
const GOALS = `${AI}/goals`
const WEEKLY = `${AI}/weekly`
const QUESTION = `${AI}/record-query`
const SEARCH = `${QUESTION}/run`
const goalId = (number: number) => `aig_${String(number).padStart(30, '0')}`
const WEEK = '2026-12-14'
/** A chart of the table that comes with both servers, which is easy for the player. */
const KNOWN = '0183b55c5829e698fdaff5ba2f2b97f0'
/** Others that the player has not cleared, so the answers of the AI may choose them. */
export const UNCLEARED = ['093a8d66b89944db9e42aa2321b4f637', '10420967a85371e65db57967e6c696cd']
const [FIRST = '', SECOND = ''] = UNCLEARED

type Case = CompareCase<string>
type Request = RequestSpec<string> | ((saved: Saved) => RequestSpec<string>)

/**
 * What a stored key looks like is never the same twice, and sometimes a part of it looks like an identifier. So the app has to leave it out
 * before identifiers are numbered, which is too late for a rule of a case.
 */
export const RBMS_AI_SECRET_VALUES: Normalizer = {
    pattern: /(?<="(?:ciphertext|iv|auth_tag|wrapped_dek|dek_iv|dek_tag)":")[^"]+/g,
    label: 'secret',
}
const NORMALIZERS = [{ pattern: /(?<="(?:created_at|updated_at|to)":)1[789]\d{11}/g, label: 'now' }]
const describe = (name: string, request: Request, more: Partial<Case> = {}): Case => ({ name, request, normalize: NORMALIZERS, ...more })
const get = (name: string, path: string, more: Partial<RequestSpec<string>> = {}) => describe(name, { path, actor: 'owner', ...more })
const post = (name: string, path: string, json: unknown, more: Partial<Case> = {}, actor = 'owner') =>
    describe(name, { method: 'POST', path, json, actor, headers: { origin: ORIGIN } }, more)
/** A body that only the original accepts, which reads JSON in another way. */
const raw = (name: string, body: string) =>
    describe(
        name,
        { method: 'POST', path: SEARCH, body, actor: 'owner', headers: { origin: ORIGIN, 'content-type': 'application/json' } },
        { intended: { status: 400, reason: 'JSON 을 읽는 도구가 다르다' } },
    )
/** The first request also makes the new hub look at the switch of the application. */
const withSwitch = ([first, ...others]: Case[]): Case[] =>
    first ? [{ extraStatements: { count: 1, reason: '앱의 스위치를 읽는다' }, ...first }, ...others] : []
const saveId = ({ body }: CapturedResponse) => ({ id: (JSON.parse(body) as { data: { id: string } }).data.id })

const answer = (match: RegExp, output: unknown): UpstreamFixture => ({
    match,
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({
        content: [{ type: 'text', text: JSON.stringify(output) }],
        stop_reason: 'end_turn',
        usage: { input_tokens: 100, output_tokens: 40, cache_read_input_tokens: 20 },
    }),
})
const MODELS: UpstreamFixture = {
    match: /api\.anthropic\.com\/v1\/models/,
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ data: [{ id: 'claude-a' }] }),
}
/** Every feature gets an answer in its own form, by the first words of its prompt. */
const answersWith = (output: unknown) => [MODELS, answer(/api\.anthropic\.com\/v1\/messages/, output)]
const REGISTER = [
    describe('키 등록', {
        ...{ method: 'PUT', path: `${AI}/credentials/anthropic`, actor: 'owner', headers: { origin: ORIGIN } },
        json: { api_key: KEY },
    }),
    describe('모델 고르기', {
        ...{ method: 'PATCH', path: `${AI}/credentials/anthropic`, actor: 'owner', headers: { origin: ORIGIN } },
        json: { model: 'claude-a' },
    }),
]
const anonymous = (name: string, path: string, method = 'GET', json?: unknown) =>
    describe(`비로그인 ${name}`, { path, method, json, headers: { origin: ORIGIN } })

const recommendCases = [
    get('추천', RECOMMEND),
    get('표를 골라 추천', `${RECOMMEND}?table=insane1`),
    get('없는 표', `${RECOMMEND}?table=satellite`),
    get('틀린 표', `${RECOMMEND}?table=A`),
    get('다른 사람의 추천', RECOMMEND, { actor: 'admin' }),
    anonymous('추천', RECOMMEND),
    post('키 없이 해석', RECOMMEND, {}),
    ...REGISTER,
    post('해석', RECOMMEND, {}),
    post('같은 해석', RECOMMEND, { table: 'insane1' }),
    get('해석이 있는 추천', RECOMMEND),
    post('틀린 표로 해석', RECOMMEND, { table: 1 }),
    post('없는 표로 해석', RECOMMEND, { table: 'satellite' }),
]

const folder = (name_suffix: string, md5s: string[], more: Record<string, unknown> = {}) => ({
    ...{ source: 'recommend', name_suffix, description: ' 설명 ', items: md5s.map((md5) => ({ md5, memo: ' 메모 ' })) },
    ...more,
})
const FOLDER_LOCKS = { extraStatements: { count: 4, reason: '폴더를 고칠 때마다 계정의 행을 잠그고 한도를 다시 센다' } }
const SOURCES = [
    ...['recommend', 'tag&tag=trill', 'tag&tag=dense&table=insane1', 'tag&tag=stair', 'weakness&focus_key=tag:trill', `goal&goal_id=${goalId(1)}`],
    ...['weakness&focus_key=combo:jack%2Btrill', 'weakness&focus_key=density:limit', `goal&goal_id=${goalId(2)}`, `goal&goal_id=${goalId(5)}`],
    ...['tag', 'tag&tag=nope', 'goal', `goal&goal_id=${goalId(6)}`, `goal&goal_id=${goalId(7)}`, 'weakness', 'weakness&focus_key=lane:3'],
    ...['weakness&focus_key=tag:stair', 'weakness&focus_key=x', 'tag&tag=trill&table=satellite', 'other', ''],
]
const practiceCases = [
    ...SOURCES.map((source) => get(`폴더의 출처 ${source}`, `${FOLDER}?source=${source}`)),
    anonymous('폴더의 출처', `${FOLDER}?source=recommend`),
    ...REGISTER,
    post('추천으로 미리보기', `${FOLDER}/preview`, { source: 'recommend' }),
    post('약점으로 미리보기', `${FOLDER}/preview`, { source: 'weakness', focus_key: 'tag:trill' }),
    post('목표로 미리보기', `${FOLDER}/preview`, { source: 'goal', goal_id: goalId(1) }),
    post('고를 곡이 없는 미리보기', `${FOLDER}/preview`, { source: 'goal', goal_id: goalId(5) }),
    get('미리보기가 있는 출처', `${FOLDER}?source=recommend`),
    post('만들기', FOLDER, folder(' 이름 ', [FIRST, 'f'.repeat(32), SECOND, FIRST]), FOLDER_LOCKS),
    post('같은 것 다시 만들기', FOLDER, folder('이름', [FIRST, SECOND]), FOLDER_LOCKS),
    post('겹친 이름으로 만들기', FOLDER, folder('겹친 이름', [SECOND]), FOLDER_LOCKS),
    post('남은 곡이 없는 만들기', FOLDER, folder('이름', [KNOWN])),
    post('남의 목표로 만들기', FOLDER, folder('이름', [FIRST], { source: 'goal', goal_id: goalId(7) })),
    post('이름 없이 만들기', FOLDER, folder(' ', [FIRST])),
    post('곡 없이 만들기', FOLDER, folder('이름', [])),
    get('만든 폴더', '/api/fe/me/folders'),
]

const add = (name: string, goal: Record<string, unknown>, more: Partial<Case> = {}) =>
    post(
        `목표 더하기 ${name}`,
        GOALS,
        { table: 'insane1', ...goal },
        { extraStatements: { count: 3, reason: '동시에 와도 열 개를 넘지 않게 계정의 행을 잠근다' }, ...more },
    )
const planOf = (number: number) => `${GOALS}/${goalId(number)}/plan`
const goalCases = [
    get('목표', GOALS),
    get('다른 사람의 목표', GOALS, { actor: 'admin' }),
    anonymous('목표', GOALS),
    ...[1, 2, 3, 4, 5, 6, 7, 8, 9].map((number) => get(`목표 ${number} 의 계획`, planOf(number))),
    get('틀린 목표의 계획', `${GOALS}/x/plan`),
    add('램프', { kind: 'lamp_count_at_level', level: '23', lamp: 'Hard', count: 3 }, { save: saveId }),
    add('약점', { kind: 'weakness_residual', key: 'combo:jack+trill', target_residual: -0.01 }),
    add('밀도', { kind: 'density_limit', target_nps: 13 }),
    add('곡', { kind: 'ex_rate_on_chart', md5: FIRST.toUpperCase(), ex_rate: 90.5 }),
    add('재지 못하는 약점', { kind: 'weakness_residual', key: 'timing:trill', target_residual: 0 }),
    add('없는 약점', { kind: 'weakness_residual', key: 'tag:stair', target_residual: 0 }),
    add('없는 레벨', { kind: 'clear_all_level', level: '99' }),
    add('낮은 램프', { kind: 'lamp_count_at_level', level: '23', lamp: 'Failed', count: 3 }),
    add('너무 많은 곡', { kind: 'lamp_count_at_level', level: '23', lamp: 'Hard', count: 99 }),
    add('없는 표', { kind: 'clear_all_level', level: '1', table: 'satellite' }),
    add('모르는 종류', { kind: 'x' }),
    add('열째', { kind: 'clear_all_level', level: '24' }),
    get('더한 목표', GOALS),
    ...REGISTER,
    post('계획', planOf(1), {}),
    post('약점의 계획', planOf(2), {}),
    get('계획이 있는 목표', planOf(1)),
    post('다른 표의 계획', planOf(5), {}),
    post('남의 목표의 계획', planOf(7), {}),
    describe('목표 지우기', ({ id = '' }) => ({ method: 'DELETE', path: `${GOALS}/${id}`, actor: 'owner', headers: { origin: ORIGIN } })),
    describe('지운 목표 지우기', ({ id = '' }) => ({ method: 'DELETE', path: `${GOALS}/${id}`, actor: 'owner', headers: { origin: ORIGIN } })),
    describe('남의 목표 지우기', { method: 'DELETE', path: `${GOALS}/${goalId(7)}`, actor: 'owner', headers: { origin: ORIGIN } }),
    describe('비로그인 목표 지우기', { method: 'DELETE', path: `${GOALS}/${goalId(1)}`, headers: { origin: ORIGIN } }),
]

const SUMMARIES = { extraStatements: { count: 2, reason: '노트별 판의 요약을 열 개씩 따로 읽는다' } }
const readWeek = (name: string, path: string, actor = 'owner') => describe(name, { path, actor }, SUMMARIES)
const weeklyCases = [
    readWeek('이번 주', WEEKLY),
    ...['2026-12-14', '2026-12-07', '2026-11-30', '2026-11-09', '2026-12-15', '2999-12-30', '2026-02-30', 'x'].map((week) =>
        readWeek(`${week} 의 주`, `${WEEKLY}?week=${week}`),
    ),
    readWeek('다른 사람의 주', `${WEEKLY}?week=${WEEK}`, 'admin'),
    anonymous('주', WEEKLY),
    ...REGISTER,
    post('판이 없는 주의 요약', WEEKLY, {}),
    post('요약', WEEKLY, { week: WEEK }, SUMMARIES),
    readWeek('요약이 있는 주', `${WEEKLY}?week=${WEEK}`),
    post('월요일이 아닌 요약', WEEKLY, { week: '2026-12-15' }),
]

const filter = (field: string, op: string, value: string) => ({ field, op, value })
const search = (filters: unknown[], sort_field = 'played_at', sort_dir = 'desc', limit = 20) => ({ filters, sort_field, sort_dir, limit })
const TABLE = filter('table', 'eq', 'insane1')
const FILTERS = [
    ...['eq', 'ne', 'gte', 'lte'].map((op) => filter('lamp', op, 'LightAssistEasy')),
    ...[filter('lamp', 'in', 'Easy,Failed,Max'), filter('gauge', 'eq', 'Hard'), filter('gauge', 'ne', 'Hard'), filter('gauge', 'in', 'Easy,Class')],
    ...[filter('random', 'eq', 'Mirror'), filter('random', 'ne', 'Off'), filter('random', 'in', 'Off,SRandom')],
    ...[filter('ex_rate', 'gte', '66.67'), filter('ex_rate', 'lte', '55.5%'), filter('bp', 'eq', '12'), filter('bp', 'lte', '40')],
    ...[filter('played_at', 'gte', WEEK), filter('played_at', 'lte', '2026-12-09'), filter('played_at', 'gte', '2026-12-14T09:00:00+09:00')],
    ...[
        filter('scratch_auto', 'eq', 'true'),
        filter('title', 'contains', '%_\\'),
        filter('title', 'contains', 'full'),
        filter('title', 'contains', 'の'),
    ],
    ...[filter('tag', 'eq', 'trill'), filter('tag', 'in', 'dense,jack'), filter('training', 'eq', 'true'), filter('training', 'eq', 'false')],
]
const questionCases = [
    ...['played_at', 'ex_rate', 'bp', 'level', 'lamp'].flatMap((field) =>
        ['asc', 'desc'].flatMap((direction) => [
            post(`모든 판 ${field} ${direction}`, SEARCH, search([], field, direction, 100)),
            post(`표의 곡 ${field} ${direction}`, SEARCH, search([filter('level', 'gte', '23')], field, direction, 100)),
        ]),
    ),
    post('틀린 필터', SEARCH, search([filter('bp', 'in', '1'), filter('level', 'eq', '99'), filter('level', 'eq', '★23')])),
    post('모르는 항목', SEARCH, search([filter('user_id', 'eq', '1')])),
    post('빠진 정렬', SEARCH, { filters: [], limit: 1 }),
    raw('같은 이름의 칸이 두 번 있는 본문', JSON.stringify(search([])).replace('{', '{"limit":1,')),
    raw('짝 없는 서로게이트가 있는 본문', JSON.stringify(search([filter('title', 'contains', String.fromCharCode(0xd83d))]))),
    post('비로그인 검색', SEARCH, search([]), {}, ''),
]
const filterCases = FILTERS.map((entry, index) =>
    post(`판의 조건 ${index} ${entry.field} ${entry.op} ${entry.value}`, SEARCH, search([entry], 'bp', 'asc', 100)),
)
const tableFilterCases = FILTERS.map((entry, index) =>
    post(`표의 조건 ${index} ${entry.field} ${entry.op} ${entry.value}`, SEARCH, search([TABLE, entry], 'bp', 'asc', 100)),
)
const askCases = [
    post('키 없이 묻기', QUESTION, { question: '깬 곡' }),
    ...REGISTER,
    post('묻기', QUESTION, { question: '  표에서　깬\t곡 ' }),
    post('같은 질문', QUESTION, { question: '표에서 깬 곡' }),
    post('빈 질문', QUESTION, { question: ' ' }),
    anonymous('질문', QUESTION, 'POST', { question: 'a' }),
]

/**
 * The features that read the records of a player. Each of them can be asked 30 times in a minute, so every kind has a suite of its own.
 * The original only answers in Korean here, because the tool leaves out where Next.js reads the language.
 */
export const RBMS_AI_RECORD_SUITES: CompareSuite<string>[] = [
    {
        name: 'ai-recommend',
        upstream: answersWith({
            summary: ' 요약 ',
            picks: [
                { md5: FIRST, reason: ' 이유 ', focus_key: `chart.${FIRST}` },
                { md5: SECOND, reason: '경계', focus_key: 'frontier' },
                { md5: SECOND, reason: '두 번', focus_key: 'frontier' },
                { md5: 'f'.repeat(32), reason: '후보가 아님', focus_key: 'frontier' },
            ],
        }),
        cases: withSwitch(recommendCases),
    },
    {
        name: 'ai-practice',
        upstream: answersWith({
            name_suffix: 'x'.repeat(41),
            description: '설명',
            items: [FIRST, SECOND, 'f'.repeat(32)].map((md5) => ({ md5, memo: ' 메모 ' })),
        }),
        cases: withSwitch(practiceCases),
    },
    {
        name: 'ai-goal',
        upstream: answersWith({
            summary: '요약',
            steps: [
                { week_index: 2, focus: '둘', chart_md5s: [FIRST, SECOND, 'f'.repeat(32)], check_key: 'goal' },
                { week_index: 1, focus: '하나', chart_md5s: [], check_key: 'pace' },
                { week_index: 3, focus: '셋', chart_md5s: [], check_key: 'nowhere' },
            ],
        }),
        cases: withSwitch(goalCases),
    },
    {
        name: 'ai-weekly',
        upstream: answersWith({
            headline: '한 주',
            highlights: [
                { key: 'week.plays', title: '판', body: '많이 쳤습니다.', tone: 'strength' },
                { key: 'tag:trill', title: '트릴', body: '약점입니다.', tone: 'weakness' },
                { key: 'nowhere', title: '없음', body: '없습니다.', tone: 'neutral' },
            ],
            next_week: '다음 주',
        }),
        cases: withSwitch(weeklyCases),
    },
    { name: 'ai-question', cases: withSwitch(questionCases) },
    { name: 'ai-question-plays', cases: withSwitch(filterCases) },
    { name: 'ai-question-table', cases: withSwitch(tableFilterCases) },
    {
        name: 'ai-question-asked',
        upstream: answersWith({ ...search([TABLE, filter('lamp', 'gte', 'Easy')], 'lamp', 'desc', 500), explanation: '가'.repeat(301) }),
        cases: withSwitch(askCases),
    },
]
