import type { Actor } from '../session'
import type { CapturedResponse, CompareCase, CompareSuite, Normalizer, RequestSpec, Saved, UpstreamFixture } from '../types'

const AI = '/api/ai'
const PROVIDERS = `${AI}/providers`
const PROMPTS = `${AI}/prompts`
const SESSIONS = `${AI}/sessions`
const ATTACHMENTS = `${AI}/attachments`
const LIMIT = 30
const ATTACHMENT_KEY = 'attachmentId'
const GUARD_FIRST = { status: 401, reason: '가드가 본문 검증보다 먼저' }
const RENEWAL_RECHECK = { count: 1, reason: '토큰을 갱신하기 전에 다른 요청이 갱신했는지 다시 읽음' }
const COUNTED_BEFORE_VALIDATION = ['header x-ratelimit-limit', 'header x-ratelimit-remaining']
const COUNTED = { additions: COUNTED_BEFORE_VALIDATION }
const STORES_MODELS = { status: 200, reason: '연결하면서 받은 모델을 함께 저장하고 modelsFetchedAt 을 채운다' }
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64')

const RANDOM: Normalizer[] = [
    { pattern: /[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}/g, label: 'uuid' },
    { pattern: /v2:[A-Za-z0-9+/=]+/g, label: 'encrypted' },
    { pattern: /(?<=127\.0\.0\.1:)\d+/g, label: 'port' },
]

const json = (value: unknown) => JSON.stringify(value)
const createJwt = (claims: Record<string, unknown>) => ['h', Buffer.from(json(claims)).toString('base64url'), 's'].join('.')
const ACCOUNT_CLAIMS = { 'https://api.openai.com/auth': { chatgpt_account_id: 'account-1' } }
const RENEWED_TOKEN = createJwt({ exp: 2_082_758_400, name: 'renewed' })
const NEW_TOKEN = createJwt({ exp: 2_082_758_400, name: 'new', ...ACCOUNT_CLAIMS })
const REJECTED_TOKEN = createJwt({ exp: 2_082_758_400, name: 'rejected', ...ACCOUNT_CLAIMS })
const sse = (...events: [string, unknown][]) =>
    events.map(([event, data]) => `event: ${event}\ndata: ${typeof data === 'string' ? data : json(data)}\n\n`).join('')
const EVENT_STREAM = { 'content-type': 'text/event-stream' }

export const AI_UPSTREAM: UpstreamFixture[] = [
    { match: /api\.anthropic\.com\/v1\/messages .*fail-now/, status: 529, body: json({ type: 'error', error: { message: 'overloaded' } }) },
    {
        match: /api\.anthropic\.com\/v1\/messages .*fail-later.*"stream":true/,
        headers: EVENT_STREAM,
        body: sse(
            ['content_block_delta', { type: 'content_block_delta', delta: { type: 'text_delta', text: '처음' } }],
            ['error', { type: 'error', error: { message: 'overloaded' } }],
        ),
    },
    {
        match: /api\.anthropic\.com\/v1\/messages .*"stream":true/,
        headers: EVENT_STREAM,
        body: sse(
            ['message_start', { type: 'message_start', message: { model: 'claude-real', usage: { input_tokens: 11 } } }],
            ['ping', { type: 'ping' }],
            ['content_block_delta', { type: 'content_block_delta', delta: { type: 'text_delta', text: '안녕' } }],
            ['content_block_delta', { type: 'content_block_delta', delta: { type: 'text_delta', text: '하세요 "따옴표"\n줄바꿈' } }],
            ['message_delta', { type: 'message_delta', usage: { output_tokens: 7 } }],
            ['message_stop', { type: 'message_stop' }],
        ),
    },
    {
        match: /api\.anthropic\.com\/v1\/messages /,
        body: json({
            content: [{ type: 'text', text: '답 하나' }, { type: 'tool_use' }, { type: 'text', text: ' 둘' }],
            model: 'claude-real',
            usage: { input_tokens: 5, output_tokens: 6 },
        }),
    },
    {
        match: /api\.anthropic\.com\/v1\/models\?.*after_id=claude-1/,
        body: json({ data: [{ id: 'claude-2', display_name: '클로드 2', created_at: '2026-01-02T00:00:00Z' }], has_more: false }),
    },
    { match: /api\.anthropic\.com\/v1\/models/, body: json({ data: [{ id: 'claude-1' }], has_more: true, last_id: 'claude-1' }) },
    { match: /ollama\.com\/api\/tags#bad-key$/, status: 401, body: 'unauthorized' },
    {
        match: /ollama\.com\/api\/tags/,
        body: json({ models: [{ name: 'llama:8b', model: 'llama', details: { family: 'llama' } }, { name: 'gemma' }] }),
    },
    {
        match: /ollama\.com\/api\/chat .*"stream":true/,
        body: [
            { message: { content: '하나' } },
            { message: { content: ' 둘' } },
            { model: 'llama-real', done: true, prompt_eval_count: 3, eval_count: 4 },
        ]
            .map(json)
            .join('\n'),
    },
    { match: /ollama\.com\/api\/chat/, body: json({ message: { content: '올라마 답' }, model: 'llama-real', prompt_eval_count: 1 }) },
    { match: /auth\.openai\.com\/oauth\/token .*codex-refresh/, body: json({ access_token: RENEWED_TOKEN, refresh_token: 'codex-refresh-2' }) },
    { match: /auth\.openai\.com\/oauth\/token .*codex-revoked/, status: 400, body: json({ error: 'invalid_grant' }) },
    { match: /whoami#at-known$/, body: json({ chatgpt_account_id: 'account-9' }) },
    { match: /whoami#at-unknown$/, status: 401, body: '' },
    { match: new RegExp(`codex/models\\?.*#${REJECTED_TOKEN}$`), status: 401, body: '' },
    {
        match: /codex\/models\?/,
        body: json({ models: [{ slug: 'gpt-a', display_name: 'GPT A', description: '빠름', context_window: 1000 }, { slug: 'gpt-b' }] }),
    },
    {
        match: /codex\/responses .*fail-now/,
        headers: EVENT_STREAM,
        body: sse(['response.failed', { type: 'response.failed', response: { error: { message: 'no capacity' } } }]),
    },
    {
        match: /codex\/responses /,
        headers: EVENT_STREAM,
        body: sse(
            ['response.created', { type: 'response.created' }],
            ['response.output_text.delta', { type: 'response.output_text.delta', delta: '코덱' }],
            ['response.output_text.delta', { type: 'response.output_text.delta', delta: '스' }],
            ['response.completed', { type: 'response.completed', response: { usage: { input_tokens: 8, output_tokens: 9 } } }],
        ),
    },
]

const send = (
    name: string,
    method: string,
    path: string,
    body?: unknown,
    actor: Actor | undefined = 'user',
    extra: Partial<RequestSpec> = {},
): CompareCase => ({
    name,
    request: { method, path, ...(body === undefined ? {} : { json: body }), ...(actor ? { actor } : {}), ...extra },
    normalize: RANDOM,
})
const get = (name: string, path: string, actor: Actor | undefined = 'user') => send(name, 'GET', path, undefined, actor)
const anonymous = (method: string, path: string, body?: unknown): CompareCase => ({
    name: `${method} ${path} 비로그인`,
    request: { method, path, ...(body === undefined ? {} : { json: body }) },
})
const uploadImage = (name: string, file: File | null, actor: Actor = 'user'): CompareCase => ({
    ...send(name, 'POST', ATTACHMENTS, undefined, actor, {
        createForm: () => {
            const form = new FormData()
            if (file) form.append('file', file)
            else form.append('other', 'value')
            return form
        },
    }),
    save: ({ body }: CapturedResponse) => {
        const { data } = JSON.parse(body) as { data?: { id?: number } }
        return data?.id === undefined ? ({} as Saved) : { [ATTACHMENT_KEY]: String(data.id) }
    },
})
const ask = (name: string, session: string, body: Record<string, unknown>, actor: Actor = 'user', isStreamed = false): CompareCase =>
    send(name, 'POST', `${SESSIONS}/${session}/messages${isStreamed ? '/stream' : ''}`, body, actor)
const refresh = (name: string, provider: string, actor: Actor = 'user'): CompareCase => ({
    ...send(name, 'POST', `${AI}/${provider}/models/refresh`, undefined, actor),
    ...COUNTED,
})
const connect = (name: string, body: Record<string, unknown>, actor: Actor = 'user'): CompareCase => ({
    ...send(name, 'POST', PROVIDERS, body, actor),
    intended: STORES_MODELS,
})
const failToConnect = (name: string, body: Record<string, unknown>): CompareCase => ({ ...send(name, 'POST', PROVIDERS, body), ...COUNTED })
const askWithAttachment = (name: string, isStreamed: boolean): CompareCase => ({
    name,
    request: (saved) => ({
        method: 'POST',
        path: `${SESSIONS}/compare-ai-anthropic/messages${isStreamed ? '/stream' : ''}`,
        actor: 'user',
        json: { content: '그림 설명', attachmentIds: [Number(saved[ATTACHMENT_KEY])] },
    }),
    normalize: RANDOM,
})
const complete = (name: string, body: Record<string, unknown>, actor: Actor = 'user', isStreamed = false) =>
    send(name, 'POST', `${AI}/completions${isStreamed ? '/stream' : ''}`, body, actor)
const QUESTION = { provider: 'anthropic', modelId: 'claude-a', messages: [{ role: 'user', content: '질문' }] }
const CONVERSATION = {
    ...QUESTION,
    messages: [
        { role: 'system', content: '첫 지시' },
        { role: 'user', content: '질문' },
        { role: 'assistant', content: '답' },
        { role: 'system', content: '둘째 지시' },
        { role: 'user', content: '다시 질문' },
    ],
    promptIds: [1, 3],
    featureKey: 'calendar',
    maxTokens: 100,
    temperature: 1.5,
}

export const aiSuite: CompareSuite = {
    name: 'ai',
    upstream: AI_UPSTREAM,
    cases: [
        ...(
            [
                ['GET', PROVIDERS],
                ['POST', PROVIDERS, { provider: 'ollama', credentials: { apiKey: 'a' } }],
                ['PATCH', `${PROVIDERS}/1`, {}],
                ['DELETE', `${PROVIDERS}/1`],
                ['GET', `${AI}/anthropic/models`],
                ['POST', `${AI}/anthropic/models/refresh`],
                ['GET', PROMPTS],
                ['POST', PROMPTS, { name: 'a', content: 'b' }],
                ['PATCH', `${PROMPTS}/1`, {}],
                ['DELETE', `${PROMPTS}/1`],
                ['GET', SESSIONS],
                ['POST', SESSIONS, { provider: 'anthropic', modelId: 'a' }],
                ['PATCH', `${SESSIONS}/compare-ai-anthropic`, {}],
                ['DELETE', `${SESSIONS}/compare-ai-anthropic`],
                ['GET', `${SESSIONS}/compare-ai-anthropic/messages`],
                ['POST', `${SESSIONS}/compare-ai-anthropic/messages`, { content: 'a' }],
                ['POST', `${SESSIONS}/compare-ai-anthropic/messages/stream`, { content: 'a' }],
                ['POST', `${AI}/completions`, QUESTION],
                ['POST', `${AI}/completions/stream`, QUESTION],
                ['DELETE', `${ATTACHMENTS}/1`],
            ] as const
        ).map(([method, path, body]) => anonymous(method, path, body)),
        { ...anonymous('POST', PROMPTS, { name: 1 }), name: '프롬프트 만들기 비로그인 잘못된 본문', intended: GUARD_FIRST },
        get('연결 목록', PROVIDERS),
        get('연결 목록 관리자', PROVIDERS, 'admin'),
        get('모델 목록', `${AI}/anthropic/models`),
        get('모델 목록 비어 있음', `${AI}/ollama/models`),
        get('모델 목록 없는 연결', `${AI}/anthropic/models`, 'other'),
        get('모델 목록 재인증 필요', `${AI}/anthropic/models`, 'admin'),
        get('모델 목록 꺼진 연결', `${AI}/ollama/models`, 'admin'),
        get('모델 목록 모르는 제공자', `${AI}/openai/models`),
        refresh('모델 새로고침', 'anthropic'),
        refresh('모델 새로고침 올라마', 'ollama'),
        { ...refresh('모델 새로고침 토큰 갱신', 'codex'), extraStatements: RENEWAL_RECHECK },
        refresh('모델 새로고침 갱신된 토큰', 'codex'),
        refresh('모델 새로고침 토큰만', 'codex', 'admin'),
        ...['', '?featureKey=mail', '?stage=system', '?featureKey=mail&stage=user', '?stage=other'].map((query) =>
            get(`프롬프트 목록 ${query}`, `${PROMPTS}${query}`),
        ),
        send('프롬프트 만들기', 'POST', PROMPTS, { name: '새 프롬프트', content: '내용' }),
        send('프롬프트 만들기 전부', 'POST', PROMPTS, {
            name: '전부',
            description: '설명',
            stage: 'user',
            content: '내용',
            featureKey: 'mail',
            sortOrder: 9,
            isActive: false,
        }),
        send('프롬프트 만들기 빈 내용', 'POST', PROMPTS, { name: 'a', content: '' }),
        send('프롬프트 만들기 모르는 단계', 'POST', PROMPTS, { name: 'a', content: 'b', stage: 'other' }),
        send('프롬프트 바꾸기', 'PATCH', `${PROMPTS}/1`, { name: '바꾼 이름', isActive: true, sortOrder: 2 }),
        send('프롬프트 바꾸기 없음', 'PATCH', `${PROMPTS}/6`, { name: 'a' }),
        send('프롬프트 지우기 남의 것', 'DELETE', `${PROMPTS}/6`),
        ...['', '?featureKey=mail', '?limit=1&page=2', '?limit=0'].map((query) => get(`세션 목록 ${query}`, `${SESSIONS}${query}`)),
        get('메시지 목록', `${SESSIONS}/compare-ai-anthropic/messages`),
        get('메시지 목록 쪽', `${SESSIONS}/compare-ai-anthropic/messages?limit=1&page=2`),
        get('메시지 목록 남의 세션', `${SESSIONS}/compare-ai-admin/messages`),
        send('세션 만들기', 'POST', SESSIONS, {
            provider: 'anthropic',
            modelId: 'claude-a',
            title: '새 대화',
            featureKey: 'mail',
            promptIds: [1, 2],
        }),
        send('세션 만들기 최소', 'POST', SESSIONS, { provider: 'ollama', modelId: 'llama' }),
        send('세션 만들기 남의 프롬프트', 'POST', SESSIONS, { provider: 'anthropic', modelId: 'claude-a', promptIds: [1, 6] }),
        send('세션 만들기 없는 연결', 'POST', SESSIONS, { provider: 'anthropic', modelId: 'claude-a' }, 'other'),
        send('세션 만들기 모르는 제공자', 'POST', SESSIONS, { provider: 'openai', modelId: 'a' }),
        send('세션 바꾸기', 'PATCH', `${SESSIONS}/compare-ai-ollama`, { title: '제목', modelId: 'gemma', promptIds: [3] }),
        send('세션 바꾸기 남의 것', 'PATCH', `${SESSIONS}/compare-ai-admin`, { title: 'a' }),
        uploadImage('첨부', new File([PNG], '그림 1.png', { type: 'image/png' })),
        uploadImage('첨부 가짜 그림', new File(['text'], 'a.png', { type: 'image/png' })),
        uploadImage('첨부 다른 형식', new File(['text'], 'a.txt', { type: 'text/plain' })),
        uploadImage('첨부 없음', null),
        ask('질문', 'compare-ai-anthropic', { content: '새 질문', context: '이번만의 지시', maxTokens: 50, temperature: 0.5 }),
        askWithAttachment('그림 질문', false),
        askWithAttachment('그림 질문 스트림', true),
        ask('질문 모델 바꿔서', 'compare-ai-anthropic', { content: '질문', modelId: 'claude-b' }, 'user', true),
        ask('질문 실패', 'compare-ai-anthropic', { content: 'fail-now' }),
        ask('질문 스트림 실패', 'compare-ai-anthropic', { content: 'fail-now' }, 'user', true),
        ask('질문 스트림 중간 실패', 'compare-ai-anthropic', { content: 'fail-later' }, 'user', true),
        ask('질문 올라마', 'compare-ai-ollama', { content: '질문', maxTokens: 10, temperature: 1 }),
        ask('질문 올라마 스트림', 'compare-ai-ollama', { content: '질문' }, 'user', true),
        ask('질문 코덱스', 'compare-ai-codex', { content: '질문' }),
        ask('질문 코덱스 스트림', 'compare-ai-codex', { content: '질문' }, 'user', true),
        ask('질문 코덱스 실패', 'compare-ai-codex', { content: 'fail-now' }),
        ask('질문 코덱스 토큰만', 'compare-ai-admin', { content: '질문' }, 'admin'),
        ask('질문 재인증 필요', 'compare-ai-reauth', { content: '질문' }, 'admin'),
        ask('질문 꺼진 연결', 'compare-ai-disabled', { content: '질문' }, 'admin'),
        ask('질문 갱신 거절', 'compare-ai-revoked', { content: '질문' }, 'other'),
        get('갱신 거절 뒤 연결', PROVIDERS, 'other'),
        ask('질문 갱신 거절 다시', 'compare-ai-revoked', { content: '질문' }, 'other', true),
        ask('질문 남의 세션', 'compare-ai-admin', { content: '질문' }),
        ask('질문 없는 첨부', 'compare-ai-anthropic', { content: '질문', attachmentIds: [1] }),
        ask('질문 남의 첨부', 'compare-ai-anthropic', { content: '질문', attachmentIds: [2] }),
        get('질문 뒤 메시지 목록', `${SESSIONS}/compare-ai-anthropic/messages`),
        complete('완성', QUESTION),
        complete('완성 전부', CONVERSATION),
        complete('완성 스트림', CONVERSATION, 'user', true),
        complete('완성 코덱스', { ...CONVERSATION, provider: 'codex' }),
        complete('완성 올라마', { ...CONVERSATION, provider: 'ollama' }, 'user', true),
        complete('완성 실패', { ...QUESTION, messages: [{ role: 'user', content: 'fail-now' }] }),
        ...Array.from({ length: LIMIT + 1 }, (_, index) => complete(`완성 ${index + 1}번째`, QUESTION, 'other', index % 2 === 0)),
        { ...ask('질문 빈 내용', 'compare-ai-anthropic', { content: '' }), additions: COUNTED_BEFORE_VALIDATION },
        { ...complete('완성 메시지 없음', { ...QUESTION, messages: [] }), additions: COUNTED_BEFORE_VALIDATION },
        { ...complete('완성 모르는 역할', { ...QUESTION, messages: [{ role: 'tool', content: 'a' }] }), additions: COUNTED_BEFORE_VALIDATION },
        connect('연결 만들기', { provider: 'anthropic', credentials: { apiKey: 'new-key' } }, 'other'),
        connect('연결 바꾸기', { provider: 'ollama', displayName: '새 이름', credentials: { apiKey: 'new-key' } }),
        connect('연결 다시 만들기 이름 유지', { provider: 'anthropic', credentials: { apiKey: 'new-key' } }),
        failToConnect('연결 잘못된 키', { provider: 'ollama', credentials: { apiKey: 'bad-key' } }),
        connect('연결 코덱스', {
            provider: 'codex',
            credentials: { idToken: NEW_TOKEN, accessToken: NEW_TOKEN, refreshToken: 'r', lastRefresh: '2026-01-01T00:00:00Z' },
        }),
        connect('연결 코덱스 토큰만', { provider: 'codex', credentials: { accessToken: 'at-known' } }),
        failToConnect('연결 코덱스 모르는 토큰', { provider: 'codex', credentials: { accessToken: 'at-unknown' } }),
        failToConnect('연결 코덱스 계정 없음', { provider: 'codex', credentials: { accessToken: 'opaque' } }),
        failToConnect('연결 코덱스 거절된 토큰', { provider: 'codex', credentials: { accessToken: REJECTED_TOKEN } }),
        failToConnect('연결 빈 키', { provider: 'ollama', credentials: { apiKey: '' } }),
        failToConnect('연결 모르는 제공자', { provider: 'openai', credentials: { apiKey: 'a' } }),
        send('연결 끄기', 'PATCH', `${PROVIDERS}/1`, { status: 'disabled', displayName: '꺼 둔 것' }),
        send('연결 다시 켜기', 'PATCH', `${PROVIDERS}/5`, { status: 'active' }, 'admin'),
        send('연결 잘못된 상태', 'PATCH', `${PROVIDERS}/1`, { status: 'reauth_required' }),
        send('연결 바꾸기 남의 것', 'PATCH', `${PROVIDERS}/5`, { displayName: 'a' }),
        { ...send('연결 지우기', 'DELETE', `${PROVIDERS}/2`), ignoredTables: ['ai_models'] },
        send('연결 지우기 남의 것', 'DELETE', `${PROVIDERS}/5`),
        get('연결 지운 뒤 세션 목록', `${SESSIONS}?featureKey=mail`),
        send('첨부 지우기', 'DELETE', `${ATTACHMENTS}/1`),
        send('첨부 지우기 남의 것', 'DELETE', `${ATTACHMENTS}/2`),
        send('프롬프트 지우기', 'DELETE', `${PROMPTS}/1`),
        send('세션 지우기', 'DELETE', `${SESSIONS}/compare-ai-anthropic`),
        send('세션 지우기 남의 것', 'DELETE', `${SESSIONS}/compare-ai-admin`),
    ],
}
