import type { CapturedResponse, CompareCase, CompareSuite, Normalizer, RequestSpec, Saved, UpstreamFixture } from '../../../types'

const AI_ACTIONS = 'src/entities/trip/ai/ai.action.ts'
const TRIP_ACTIONS = 'src/entities/trip/trip/trip.action.ts'
const UNKNOWN_ID = '3f1a2b6c-4d5e-4f70-8a9b-0c1d2e3f4a5b'
const PROVIDERS = ['openai', 'anthropic', 'ollama'] as const
type Provider = (typeof PROVIDERS)[number]
const MODELS: Record<Provider, string> = { openai: 'gpt-5', anthropic: 'claude-opus-4-5', ollama: 'gpt-oss:20b' }

/** Every key is encrypted with random bytes. That both can read what the other stored is tested elsewhere. */
const KEY_VALUES: Normalizer = { pattern: /(?<="(?:ciphertext|iv|tag)":")[^"]+/g, label: 'encrypted' }
/** A function of the original names only the code. The new hub is always an address, and those also add the key of the sentence. */
const FORBIDDEN = { status: 403, reason: '함수의 실패에는 문구의 키가 없다' }
/** The new hub says when it makes sense to try again. */
const ADDITIONS = ['header retry-after']

/** The new hub reads each table of a trip with a query of its own, all of them in one snapshot. */
const RUN_STATEMENTS = { count: 24, reason: '여행의 표마다 따로 읽고, 읽을 때마다 스냅숏을 연다' }
const APPLY_STATEMENTS = { count: 14, reason: '여행의 표마다 따로 읽는다' }
const READ_STATEMENTS = { count: 2, reason: '스냅숏을 연다' }
const ROW_STATEMENTS = { count: 6, reason: '행마다 따로 넣는다' }

type Case = CompareCase<string>
type Call = { action: string; args: unknown[]; method: string; path: string; json?: unknown; actor?: string }

const readData = ({ body }: CapturedResponse) => JSON.parse(body).data ?? {}

const call = (name: string, toCall: (saved: Saved) => Call, more: Partial<Case> = {}): Case => ({
    name,
    extraStatements: ROW_STATEMENTS,
    ...more,
    normalize: [KEY_VALUES],
    request: (saved): RequestSpec<string> => {
        const { action, args, method, path, json, actor = 'owner' } = toCall(saved)
        return { action: { file: AI_ACTIONS, name: action, args }, path, actor: actor || undefined, rust: { method, json } }
    },
})
const get = (name: string, toPath: (saved: Saved) => string, actor = 'owner', save?: Case['save']): Case => ({
    name,
    save,
    additions: ADDITIONS,
    extraStatements: { count: 14, reason: '표마다 따로 읽는다' },
    request: (saved) => ({ path: toPath(saved), actor: actor || undefined }),
})

const saveKey = (name: string, provider: string, key: unknown, actor?: string) =>
    call(`키 저장 ${name}`, () => ({
        action: 'saveAiKeyAction',
        args: [{ provider, key }],
        method: 'PUT',
        path: `/api/ai/keys/${provider}`,
        json: { key },
        actor,
    }))
const removeKey = (name: string, provider: string, actor?: string) =>
    call(`키 삭제 ${name}`, () => ({ action: 'deleteAiKeyAction', args: [provider], method: 'DELETE', path: `/api/ai/keys/${provider}`, actor }))
const listModels = (name: string, query: string, actor?: string) => get(`모델 ${name}`, () => `/api/ai/models${query}`, actor)

/** Runs right after the answer, and the comparison waits until nothing changes in the database anymore. */
const ask = (
    name: string,
    toInput: (saved: Saved) => Record<string, unknown>,
    { save, actor, ...more }: Partial<Case> & { save?: Case['save']; actor?: string } = {},
) =>
    call(
        `질문 ${name}`,
        (saved) => {
            const input = { tripId: saved.trip, provider: 'openai', model: MODELS.openai, prompt: name, ...toInput(saved) }
            return { action: 'createAiJobAction', args: [input], method: 'POST', path: '/api/ai/jobs', json: input, actor }
        },
        { extraStatements: RUN_STATEMENTS, save, ...more },
    )
const saveJob = (name: string) => (response: CapturedResponse) => {
    const { jobId, conversationId } = readData(response)
    return { [`${name}.job`]: String(jobId), [`${name}.conversation`]: String(conversationId) }
}
const showConversation = (name: string, actor?: string) =>
    get(
        `대화 ${name}`,
        (saved) => `/api/ai/conversations/${saved[`${name}.conversation`] ?? name}`,
        actor,
        (response) => {
            const [proposal] = readData(response).proposals ?? []
            return proposal ? { [`${name}.proposal`]: proposal.id } : {}
        },
    )
const retry = (name: string, job: string, more: Partial<Case> = {}, actor?: string) =>
    call(
        `다시 보내기 ${name}`,
        (saved) => {
            const id = saved[`${job}.job`] ?? job
            return { action: 'retryAiJobAction', args: [id], method: 'POST', path: `/api/ai/jobs/${id}/retry`, actor }
        },
        { extraStatements: RUN_STATEMENTS, ...more },
    )
const decide = (name: string, proposal: string, decision: unknown, actor?: string) =>
    call(`결정 ${name}`, (saved) => {
        const proposalId = saved[`${proposal}.proposal`] ?? proposal
        const path = `/api/ai/proposals/${proposalId}/decision`
        return { action: 'decideAiProposalAction', args: [{ proposalId, decision }], method: 'POST', path, json: { decision }, actor }
    })
const apply = (name: string, proposal: string, more: Partial<Case> = {}, actor?: string) =>
    call(
        `적용 ${name}`,
        (saved) => {
            const id = saved[`${proposal}.proposal`] ?? proposal
            return { action: 'applyAiProposalAction', args: [id], method: 'POST', path: `/api/ai/proposals/${id}/apply`, actor }
        },
        { extraStatements: APPLY_STATEMENTS, ...more },
    )
const showTrip = (name: string): Case => get(`${name} 뒤의 여행`, ({ trip }) => `/api/trips/${trip}`)

const TEMPLATE = {
    title: '도쿄 "여행"',
    destination: 'Tokyo, Japan',
    startDate: '2026-04-01',
    endDate: '2026-04-03',
    destinations: [{ countryCode: 'JP', city: '도쿄' }],
    scheduleKinds: [
        { key: 'planned', label: '계획', legendLabel: '계획 일정' },
        { key: 'target', label: '목표', legendLabel: '목표', colorToken: 'warning' },
    ],
    days: [
        {
            date: '2026-04-01',
            shortLabel: '1일차',
            title: '도착\n첫날',
            facts: [{ label: 'a', value: 'b' }],
            routes: [{ origin: 'a', destination: 'b', minutes: 5 }],
            scheduleItems: [
                { timeLabel: '9', title: '공항', kind: 'target', note: '메모', bufferNote: '여유', mapQuery: '나리타' },
                { timeLabel: '10', title: '기차', kind: 'planned' },
            ],
            notes: [{ leading: 'd', linkUrl: 'https://example.test' }],
        },
        { date: '2026-04-02', shortLabel: '2일차', title: '둘째 날' },
    ],
    bookings: [{ title: '예매', whenLabel: '3월', planStatus: '대기' }, { title: '입장권' }],
}
const createTrip: Case = {
    name: '여행 만들기',
    extraStatements: { count: 40, reason: '행마다 따로 넣는다' },
    request: () => ({
        action: { file: TRIP_ACTIONS, name: 'createTripFromTemplateAction', args: [TEMPLATE] },
        path: '/api/trips/from-template',
        actor: 'owner',
        rust: { method: 'POST', json: TEMPLATE },
    }),
    save: (response) => ({ trip: String(readData(response).id) }),
}
const editTrip: Case = {
    name: '여행 고치기',
    extraStatements: ROW_STATEMENTS,
    request: ({ trip = UNKNOWN_ID }) => {
        const json = { sidebarNote: '바뀜', links: [] }
        return {
            action: { file: TRIP_ACTIONS, name: 'saveSidebarAction', args: [trip, json] },
            path: `/api/trips/${trip}/sidebar`,
            actor: 'owner',
            rust: { method: 'PUT', json },
        }
    },
}

type TripContext = { kinds: { id: string }[]; days: { items: { id: string }[] }[] }

/** Proposes changes to the rows that the prompt names, because each server gives them identifiers of its own. */
const propose = (request: string) => {
    const [, context = '{}'] = /Trip context:\n(.*)\nConversation:/.exec(JSON.parse(request).input[0].content[0].text) ?? []
    const { kinds, days }: TripContext = JSON.parse(context)
    const [first, second] = days[0]?.items ?? []
    return {
        changes: [
            { operation: 'add', dayIndex: 1, timeLabel: '12:00', title: '점심', note: null, kindId: kinds[0]?.id, more: 1 },
            {
                operation: 'update',
                dayIndex: 0,
                itemId: first?.id,
                title: `  ${'새 제목'.repeat(60)}`,
                note: null,
                kindId: kinds[0]?.id,
                timeLabel: '',
            },
            { operation: 'delete', dayIndex: 0, itemId: second?.id, title: 1 },
            { operation: 'add', dayIndex: 0, timeLabel: '18:00', title: '저녁', note: ' 예약 ', kindId: kinds[1]?.id },
        ],
    }
}

const openAiAnswer = (text: string) =>
    JSON.stringify({
        output: [
            { type: 'reasoning', id: 'r', summary: [] },
            { type: 'message', role: 'assistant', id: 'm', content: [{ type: 'output_text', text, annotations: [] }] },
        ],
        usage: { input_tokens: 11, output_tokens: 7 },
    })
const OPENAI = '^POST /api\\.openai\\.com/v1/responses .*User request: '
const whenAsked = (question: string, fixture: Omit<UpstreamFixture, 'match'>): UpstreamFixture => ({
    ...fixture,
    match: new RegExp(`${OPENAI}${question}"`),
})

const UPSTREAM: UpstreamFixture[] = [
    { match: /#refused-key/, status: 401, body: '{"error":{"message":"Incorrect API key: refused-key"}}' },
    { match: /#broken-key/, body: 'no json' },
    { match: /^GET \/api\.openai\.com\/v1\/models/, body: JSON.stringify({ data: ['gpt-5', 'gpt-4o', 'o3', ''].map((id) => ({ id })) }) },
    {
        match: /^GET \/api\.anthropic\.com\/v1\/models\?limit=1000&after_id=/,
        body: JSON.stringify({ data: [{ id: 'claude-3-haiku', display_name: 'Haiku' }], has_more: false }),
    },
    {
        match: /^GET \/api\.anthropic\.com\/v1\/models/,
        body: JSON.stringify({ data: [{ id: MODELS.anthropic, display_name: 'Opus' }], has_more: true, last_id: MODELS.anthropic }),
    },
    { match: /^GET \/ollama\.com\/api\/tags/, body: JSON.stringify({ models: [{ name: MODELS.ollama }] }) },
    ...[400, 401, 404, 429].map((status) => whenAsked(String(status), { status, body: '{"error":{"message":"secret"}}' })),
    whenAsked('빈 답', { body: openAiAnswer('') }),
    whenAsked('읽을 수 없는 제안', { body: openAiAnswer('{"changes":[{"operation":"add","dayIndex":0}]}') }),
    whenAsked('(?:제안|늦은 제안)', { body: (request) => openAiAnswer(`제안입니다.\n${JSON.stringify(propose(request))}`) }),
    { match: /^POST \/api\.openai\.com\/v1\/responses/, body: openAiAnswer('여행은 사흘입니다.\n"끝"') },
    {
        match: /^POST \/api\.anthropic\.com\/v1\/messages/,
        body: JSON.stringify({
            type: 'message',
            content: [{ type: 'text', text: '답' }],
            usage: { input_tokens: 5, output_tokens: 2, cache_read_input_tokens: 3 },
        }),
    },
    { match: /^POST \/ollama\.com\/v1\/chat\/completions/, body: JSON.stringify({ choices: [{ message: { content: '답' } }] }) },
]

const next =
    (conversation: string, more: Record<string, unknown> = {}) =>
    (saved: Saved) => ({ conversationId: saved[`${conversation}.conversation`], ...more })
const nothing = () => ({})

export const tripAiSuite: CompareSuite<string> = {
    name: 'trip-ai',
    upstream: UPSTREAM,
    unfinished: { table: 'trip_ai_dispatch', pattern: /"status":"(?:queued|sending)"/ },
    cases: [
        createTrip,
        listModels('키 없이', '?provider=openai'),
        ask('키 없이', nothing),
        saveKey('비로그인', 'openai', 'sk-compare-1234', ''),
        saveKey('앞뒤 공백', 'openai', '  sk-compare-1234  '),
        saveKey('짧은 키', 'openai', '  short  '),
        saveKey('긴 키', 'openai', 'k'.repeat(501)),
        saveKey('글자가 아닌 키', 'openai', 12345678),
        saveKey('모르는 제공자', 'codex', 'sk-compare-1234'),
        saveKey('Anthropic', 'anthropic', 'sk-ant-compare-5678'),
        saveKey('Ollama', 'ollama', 'ollama-compare-90ab'),
        ...PROVIDERS.map((provider) => listModels(provider, `?provider=${provider}`)),
        listModels('다시 (기억한 것)', '?provider=openai'),
        listModels('새로', '?provider=openai&refresh=1'),
        listModels('없는 제공자', '?provider=codex'),
        listModels('제공자 없이', ''),
        listModels('제공자 둘', '?provider=openai&provider=codex'),
        listModels('비로그인', '?provider=openai', ''),
        listModels('남의 키', '?provider=openai', 'other'),

        ask('여행은 며칠인가요?', () => ({ reasoningEffort: 'low' }), { save: saveJob('first') }),
        showConversation('first'),
        ask('이어서 "묻기"\n둘째 줄', next('first', { model: 'gpt-4o', reasoningEffort: null })),
        ask('다른 제공자', next('first', { provider: 'anthropic', model: MODELS.anthropic, reasoningEffort: 'high' })),
        ask('세 번째 제공자', next('first', { provider: 'ollama', model: MODELS.ollama })),
        showConversation('first'),
        { ...showConversation('first', 'other'), name: '대화 남의 것' },
        { ...showConversation('first', ''), name: '대화 비로그인' },
        showConversation(UNKNOWN_ID),
        showConversation('a'),

        ask('없는 모델', () => ({ model: 'gpt-6' })),
        ask('지원하지 않는 강도', () => ({ model: 'gpt-4o', reasoningEffort: 'low' })),
        ask('틀린 강도', () => ({ reasoningEffort: 'xhigh' })),
        ask('틀린 종류', () => ({ kind: 'answer' })),
        ask('빈 질문', () => ({ prompt: ' ' })),
        ask('긴 질문', () => ({ prompt: 'x'.repeat(8001) })),
        ask('없는 여행', () => ({ tripId: UNKNOWN_ID })),
        ask('없는 대화', () => ({ conversationId: UNKNOWN_ID })),
        ask('남의 여행', nothing, { actor: 'other' }),
        ask('비로그인', nothing, { actor: '' }),

        ...[400, 401, 404, 429].flatMap((status) => [
            ask(String(status), nothing, { save: saveJob(String(status)) }),
            showConversation(String(status)),
        ]),
        ask('빈 답', nothing, { save: saveJob('empty') }),
        showConversation('empty'),
        retry('실패한 것', '401'),
        retry('기다리는 것', '429'),
        retry('끝난 것', 'first'),
        retry('없는 것', UNKNOWN_ID),
        retry('틀린 id', 'a'),
        retry('남의 것', '401', {}, 'other'),
        retry('비로그인', '401', {}, ''),

        ask('읽을 수 없는 제안', () => ({ kind: 'proposal' }), { save: saveJob('unreadable') }),
        ask('제안', () => ({ kind: 'proposal' }), { save: saveJob('proposal') }),
        showConversation('proposal'),
        apply('승인 전', 'proposal'),
        decide('틀린 값', 'proposal', 'applied'),
        decide('남의 것', 'proposal', 'approve', 'other'),
        decide('비로그인', 'proposal', 'approve', ''),
        decide('없는 것', UNKNOWN_ID, 'approve'),
        decide('틀린 id', 'a', 'approve'),
        decide('승인', 'proposal', 'approve'),
        decide('다시', 'proposal', 'reject'),
        apply('남의 것', 'proposal', {}, 'other'),
        apply('비로그인', 'proposal', {}, ''),
        apply('없는 것', UNKNOWN_ID),
        apply('승인한 것', 'proposal'),
        showTrip('적용'),
        apply('다시', 'proposal'),
        showConversation('proposal'),

        ask('늦은 제안', () => ({ kind: 'proposal' }), { save: saveJob('late') }),
        showConversation('late'),
        editTrip,
        decide('늦은 것', 'late', 'approve'),
        apply('여행이 바뀐 뒤', 'late'),
        ask('거절할 제안', () => ({ kind: 'proposal', prompt: '제안' }), { save: saveJob('declined') }),
        showConversation('declined'),
        decide('거절', 'declined', 'reject'),
        apply('거절한 것', 'declined'),

        saveKey('거절될 키', 'openai', 'refused-key'),
        listModels('거절된 키', '?provider=openai'),
        saveKey('읽을 수 없는 답', 'openai', 'broken-key'),
        listModels('읽을 수 없는 답', '?provider=openai'),
        ask('목록을 읽지 못할 때', nothing),
        removeKey('비로그인', 'openai', ''),
        removeKey('모르는 제공자', 'codex'),
        removeKey('있는 것', 'openai'),
        removeKey('없는 것', 'openai'),
        listModels('지운 뒤', '?provider=openai'),
    ],
}
