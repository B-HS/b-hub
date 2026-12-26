import type { CapturedResponse, CompareCase, CompareSuite, UpstreamFixture } from '../../../types'
import { TRAINING_IDS } from '../training-seeds'

type Case = CompareCase<string>
type Section = { focus_key: string }

const SITE = 'https://rbms.example.test'
const CHARTS = '/api/fe/me/ai/training-charts'
const CREDENTIAL = '/api/fe/me/ai/credentials/anthropic'
const UNKNOWN = 'tc_' + 'f'.repeat(32)
const REQUEST_LIMIT_BYTES = 1024
const REQUESTS_PER_MINUTE = 30

const NORMALIZERS = [
    // The original takes it from the request, and the new hub from its settings.
    { pattern: /https?:[/][/][^/"]+(?=[/]api[/]training[/])/g, label: 'site' },
    // A profile ends at the moment when it was made.
    { pattern: /(?<="to":)1[789][0-9]{11}/g, label: 'now' },
]
/** The moment of its creation decides which notes a chart gets. The golden files compare those. */
const LAID = /[.](?:sha256|note_count|play_level|length_ms|(?:target|actual)_nps|actual_rps|from_ms|to_ms)(?: |$)/
const MADE_NOW = [
    ...NORMALIZERS,
    { pattern: /tc_[0-9a-f]{32}/g, label: 'chart' },
    { pattern: /(?<=")(?:[0-9a-f]{64}|[0-9a-f]{32})(?=")/g, label: 'hash' },
    { pattern: /(?<=created_at[\\]*":)1[789][0-9]{11}/g, label: 'now' },
    { pattern: /(?<="updated_at":"?)[-0-9TZ:.]+/g, label: 'now' },
]
/** The summaries of runs are read in parts, after the runs. */
const SUMMARIES_APART = { count: 3, reason: '판의 요약을 나눠 읽는다' }
const LAID_TABLES = ['rbms_training_chart', 'rbms_chart_pattern']

const call = (name: string, path: string, options: Partial<Case> & { method?: string; json?: unknown; actor?: string } = {}): Case => {
    const { method, json, actor = 'owner', ...more } = options
    return { name, request: { path, method, json, actor, headers: { origin: SITE } }, normalize: NORMALIZERS, ...more }
}
const at = (id: string, rest = '') => `${CHARTS}/${id}${rest}`
const zip = (id: string) => `/api/training/${id}/chart.zip`
const create = (name: string, json: unknown, more: Partial<Case> = {}) => call(name, CHARTS, { method: 'POST', json, ...more })
const want = (focus_key: string, intensity = 'push') => ({ focus_key, intensity })
const saveMade = ({ body }: CapturedResponse) => ({ made: (JSON.parse(body) as { data: { id: string } }).data.id })
const withMade = (name: string, method: string, rest = ''): Case => ({
    name,
    request: ({ made = '' }) => ({ path: at(made, rest), method, actor: 'owner', headers: { origin: SITE } }),
    ignoredFields: LAID,
    normalize: MADE_NOW,
    ignoredTables: LAID_TABLES,
})

/** Answers with a plan about the first weakness that the request allows. */
const writePlan = (request: string) => {
    const { messages } = JSON.parse(request) as { messages: { content: string }[] }
    const { allowed } = JSON.parse(messages[0]?.content ?? '{}') as { allowed: { keys: string[]; kinds: string[] } }
    const [focus = '', ...others] = allowed.keys
    const section = (focus_key: string, more = {}): Section => ({
        ...{ focus_key, kind: 'stream', weight: 2, lane_hint: 'all', chord_size: 2, scratch_ratio: 0, ln_ratio: 0, bpm_ratio: 1, intent: ' 연습\t' },
        ...more,
    })
    const sections = [
        section('warmup', { weight: 1 }),
        section(focus),
        section('tag:unknown'),
        section(others[0] ?? focus, { weight: 20 }),
        section(focus),
    ]
    const plan = { description: '설명\n', base_bpm: 150.5, level: 1.4, shape: 'front_dip', sections, advice: '조언' }
    return JSON.stringify({
        content: [{ type: 'text', text: JSON.stringify(plan) }],
        stop_reason: 'end_turn',
        usage: { input_tokens: 100, output_tokens: 50 },
    })
}
const UPSTREAM: UpstreamFixture[] = [
    { match: /api\.anthropic\.com\/v1\/messages/, body: writePlan },
    { match: /api\.anthropic\.com\/v1\/models/, body: JSON.stringify({ data: [{ id: 'claude-test' }] }) },
]

const readCases: Case[] = [
    ...[CHARTS, at(TRAINING_IDS.full), at(TRAINING_IDS.full, '/removal')].flatMap((path) => [
        { name: `비로그인 ${path}`, request: { path } },
        call(`게임 토큰 ${path}`, path, { actor: 'game' }),
    ]),
    { name: '비로그인 만들기', request: { path: CHARTS, method: 'POST', json: want('auto'), headers: { origin: SITE } } },
    { name: '비로그인 지우기', request: { path: at(TRAINING_IDS.full), method: 'DELETE', headers: { origin: SITE } } },
    call('목록', CHARTS),
    call('남의 목록', CHARTS, { actor: 'admin' }),
    call('판이 있는 곡', at(TRAINING_IDS.full), { extraStatements: SUMMARIES_APART }),
    call('첫 버전의 곡', at(TRAINING_IDS.old)),
    call('지우면 없어질 것', at(TRAINING_IDS.full, '/removal')),
    call('첫 버전의 곡을 지우면 없어질 것', at(TRAINING_IDS.old, '/removal')),
    ...[TRAINING_IDS.foreign, UNKNOWN, 'nope', TRAINING_IDS.full.toUpperCase()].flatMap((id) => [
        call(`볼 수 없는 곡 ${id}`, at(id)),
        call(`볼 수 없는 곡의 개수 ${id}`, at(id, '/removal')),
        call(`지울 수 없는 곡 ${id}`, at(id), { method: 'DELETE' }),
    ]),
]

const downloadCases: Case[] = [
    call('내려받기', zip(TRAINING_IDS.full)),
    { name: '비로그인 내려받기', request: { path: zip(TRAINING_IDS.old) } },
    ...['tc_ABC', UNKNOWN, UNKNOWN + '0', '..%2Fetc'].map((id) => ({ name: `없는 내려받기 ${id}`, request: { path: zip(id) } })),
    call('곡 지우기', at(TRAINING_IDS.full), { method: 'DELETE' }),
    call('지운 곡 지우기', at(TRAINING_IDS.full), { method: 'DELETE' }),
    { name: '지운 곡 내려받기', request: { path: zip(TRAINING_IDS.full) } },
    ...Array.from({ length: REQUESTS_PER_MINUTE + 1 }, (_, index) => ({
        name: `한 주소에서 내려받기 ${index}`,
        request: { path: zip(UNKNOWN), headers: { 'x-forwarded-for': '203.0.113.9' } },
    })),
]

const createCases: Case[] = [
    create('키 없이 만들기', want('auto')),
    ...[want('weird:trill'), want('tag:nope'), want('auto', 'max'), { ...want('auto'), extra: 1 }, {}, [], null, want(`tag:${'a'.repeat(61)}`)].map(
        (json) => create(`틀린 본문 ${JSON.stringify(json).slice(0, 60)}`, json),
    ),
    create('너무 큰 본문', { ...want('auto'), extra: 'x'.repeat(REQUEST_LIMIT_BYTES) }),
    call('키 등록', CREDENTIAL, { method: 'PUT', json: { api_key: 'made-up-key-0123456789' } }),
    create('모델을 고르지 않고 만들기', want('auto')),
    call('모델 고르기', CREDENTIAL, { method: 'PATCH', json: { model: 'claude-test' } }),
    create('프로필에 없는 약점', want('tag:mine_near')),
    create('만들기', want('auto'), { ignoredFields: LAID, normalize: MADE_NOW, ignoredTables: LAID_TABLES, save: saveMade }),
    withMade('만든 곡', 'GET'),
    withMade('만든 곡을 지우면 없어질 것', 'GET', '/removal'),
    create('약점을 골라 만들기', want('hand:scratch', 'over'), { ignoredFields: LAID, normalize: MADE_NOW, ignoredTables: LAID_TABLES }),
    call('만든 뒤의 목록', CHARTS, { ignoredFields: LAID, normalize: MADE_NOW }),
    call('만든 뒤의 폴더', '/api/fe/me/folders', { ignoredFields: LAID, normalize: MADE_NOW }),
    withMade('만든 곡 지우기', 'DELETE'),
    call('다른 사람은 키가 없다', CHARTS, { method: 'POST', json: want('auto'), actor: 'admin' }),
]

const quotaCases: Case[] = [
    ...Array.from({ length: REQUESTS_PER_MINUTE }, (_, index) =>
        index % 2 === 0 ? call(`함께 세는 요청 ${index}`, at('nope')) : create(`함께 세는 요청 ${index}`, {}),
    ),
    call('한도를 넘은 목록', CHARTS),
]

export const RBMS_TRAINING_SUITES: CompareSuite<string>[] = [
    { name: 'training', cases: readCases },
    { name: 'training-download', cases: downloadCases },
    { name: 'training-create', cases: createCases, upstream: UPSTREAM },
    { name: 'training-quota', cases: quotaCases },
]
