import { defineGolden } from '../../golden/types'

type Provider = 'openai' | 'anthropic' | 'ollama'
type Answer = { status: number; body: string }
type Question = { provider: Provider; model: string; reasoningEffort: string | null; prompt: string; answer: Answer }
type Listing = { provider: Provider; answers: Answer[] }
type Schema = { safeParse: (value: unknown) => { success: boolean; data?: unknown } }

const PROVIDER_FILE = 'src/entities/trip/ai/ai.provider.ts'
const KEY = 'compare-api-key'
/** The headers that the providers look at. */
const SENT_HEADERS = ['authorization', 'x-api-key', 'anthropic-version', 'anthropic-beta', 'content-type']
const ID = '3f1a2b6c-4d5e-4f70-8a9b-0c1d2e3f4a5b'
const EMOJI = String.fromCodePoint(0x1f600)
const [NEXT_LINE = '', BYTE_ORDER_MARK = ''] = [0x85, 0xfeff].map((code) => String.fromCodePoint(code))

/** The original reads its settings once. These only have to be there. */
const setUp = () =>
    Object.assign(process.env, {
        TRIP_BETTER_AUTH_SECRET: 'secret',
        TRIP_BETTER_AUTH_URL: 'https://trip.example.test',
        TRIP_APP_ENCRYPTION_KEY: Buffer.alloc(32, 7).toString('base64'),
    })

/** Answers in place of the providers and notes what they were asked. */
const withAnswers = async (answers: Answer[], run: () => Promise<unknown>) => {
    setUp()
    const requests: unknown[] = []
    const waiting = answers.values()
    const original = { fetch: globalThis.fetch, error: console.error }
    const answer = async (input: string | URL | Request, init?: RequestInit) => {
        const request = input instanceof Request ? new Request(input, init) : new Request(String(input), init)
        const headers = Object.fromEntries([...request.headers].filter(([name]) => SENT_HEADERS.includes(name)))
        const body = await request.text()
        requests.push({ method: request.method, url: request.url, headers, ...(body && { body }) })
        const { status, body: text } = waiting.next().value ?? { status: 599, body: '' }
        return new Response(text, { status, headers: { 'content-type': 'application/json' } })
    }
    globalThis.fetch = Object.assign(answer, { preconnect: original.fetch.preconnect })
    console.error = () => undefined
    try {
        const outcome = await run().then(
            (value) => ({ value }),
            (error) => ({ code: error.code, message: error.message, status: error.status }),
        )
        return { requests, ...outcome }
    } finally {
        Object.assign(globalThis, { fetch: original.fetch })
        console.error = original.error
    }
}

const json = (value: unknown, status = 200): Answer => ({ status, body: JSON.stringify(value) })

const TEXT = { type: 'output_text', text: ' 답 ', annotations: [] }
const MESSAGE = { type: 'message', role: 'assistant', id: 'm', content: [TEXT] }
const USAGE = { input_tokens: 3, output_tokens: 4 }
const GOOD: Record<Provider, unknown> = {
    openai: { output: [MESSAGE], usage: USAGE },
    anthropic: { type: 'message', content: [{ type: 'text', text: ' 답 ' }], usage: USAGE },
    ollama: {
        choices: [{ message: { role: 'assistant', content: ' 답 ' }, finish_reason: 'stop' }],
        usage: { prompt_tokens: 3, completion_tokens: 4 },
    },
}
const MODEL: Record<Provider, string> = { openai: 'gpt-4o', anthropic: 'claude-opus-4-5', ollama: 'gpt-oss:20b' }
const PROVIDERS: Provider[] = ['openai', 'anthropic', 'ollama']
const FAILED_STATUSES = [400, 401, 402, 403, 404, 408, 409, 413, 422, 429, 500, 503, 529]
/** The models for which the site offers to choose how much they think, and some others. */
const OPENAI_MODELS = [
    'o1',
    'o1-mini',
    'o3',
    'o3-mini-2025-01-31',
    'o4-mini',
    'O3',
    'o3x',
    'o1.5',
    'gpt-5',
    'gpt-5-2025-08-07',
    'gpt-5-mini',
    'gpt-5-pro',
    'gpt-5-codex',
    'gpt-5-chat-latest',
    'gpt-5-chat-latest-2025-08-07',
    'gpt-5-chat',
    'gpt-5.1',
    'gpt-5.1-chat-latest',
    'gpt-5.2-chat-latest',
    'gpt-5.9-chat',
    'gpt-5.5',
    'gpt-5-search-api',
    'gpt-50',
    'gpt-5o',
    'gpt-5.x',
    'GPT-5',
    'gpt-5-',
    'gpt-4o',
    'gpt-6-sol',
]

const openai = (output: unknown, more = {}) => ({ provider: 'openai' as const, body: { output, usage: USAGE, ...more } })
const anthropic = (content: unknown, more = {}) => ({ provider: 'anthropic' as const, body: { type: 'message', content, usage: USAGE, ...more } })
const ollama = (message: unknown, more = {}) => ({ provider: 'ollama' as const, body: { choices: [{ message }], ...more } })

const ANSWERS: { provider: Provider; body: unknown }[] = [
    openai([
        { type: 'reasoning', id: 'r', summary: [{ type: 'summary_text', text: '생각' }] },
        MESSAGE,
        { ...MESSAGE, content: [{ ...TEXT, text: '둘' }] },
    ]),
    openai([{ ...MESSAGE, content: [{ type: 'refusal', refusal: '거절' }] }]),
    openai([{ ...MESSAGE, content: [] }]),
    openai([]),
    openai(null),
    openai([MESSAGE], { usage: null }),
    openai([MESSAGE], { usage: undefined }),
    openai([MESSAGE], { usage: { input_tokens: '3', output_tokens: 4 } }),
    openai([MESSAGE], { usage: { ...USAGE, input_tokens_details: { cached_tokens: 2 }, output_tokens_details: { reasoning_tokens: 1 } } }),
    openai([MESSAGE], { error: { message: 'm', type: 't', code: 'c' } }),
    openai([MESSAGE], { error: { message: 'm' } }),
    openai([MESSAGE], { error: null, incomplete_details: { reason: 'max_output_tokens' } }),
    openai([{ ...MESSAGE, role: 'user' }]),
    openai([{ ...MESSAGE, id: undefined }]),
    openai([{ ...MESSAGE, content: [{ type: 'output_text', text: '답' }] }]),
    openai([{ ...MESSAGE, content: [{ type: 'other' }] }]),
    openai([{ ...MESSAGE, content: [{ ...TEXT, text: null }] }]),
    { provider: 'openai', body: {} },
    anthropic([
        { type: 'thinking', thinking: '생각', signature: 's' },
        { type: 'text', text: '하나' },
        { type: 'text', text: '둘' },
    ]),
    anthropic([]),
    anthropic([{ type: 'text', text: '답' }], { stop_reason: 'max_tokens' }),
    anthropic([{ type: 'text', text: '답' }], { stop_reason: 'refusal' }),
    anthropic([{ type: 'text', text: '답' }], { usage: { ...USAGE, cache_creation_input_tokens: 10, cache_read_input_tokens: 20 } }),
    anthropic([{ type: 'text', text: '답' }], { usage: { ...USAGE, cache_creation_input_tokens: null, cache_read_input_tokens: null } }),
    anthropic([{ type: 'text', text: '답' }], { usage: undefined }),
    anthropic([{ type: 'text', text: null }]),
    anthropic([{ type: 'text', text: '답' }], { type: 'error' }),
    anthropic(null),
    { provider: 'anthropic', body: { type: 'error', error: { type: 'overloaded_error', message: 'm' } } },
    ollama({ content: [{ type: 'text', text: '하나' }, { type: 'other' }, { type: 'text', text: '둘' }] }),
    ollama({ content: '답', reasoning: '생각', role: 'assistant' }),
    ollama({ content: '답', refusal: '거절' }),
    ollama({ content: '답', refusal: 1 }),
    ollama({ content: null }),
    ollama({}),
    ollama({ content: 1 }),
    ollama({ content: '답', role: 'user' }),
    ollama({ content: '답' }, { usage: null }),
    ollama({ content: '답' }, { usage: { prompt_tokens: 7 } }),
    ollama({ content: '답' }, { usage: { prompt_tokens: null, completion_tokens: 2 } }),
    ollama({ content: '답' }, { usage: { prompt_tokens: 'x' } }),
    { provider: 'ollama', body: { choices: [] } },
    { provider: 'ollama', body: { choices: [{ message: { content: '하나' } }, { message: { content: '둘' } }] } },
    { provider: 'ollama', body: { error: 'm' } },
]

const ask = (provider: Provider, more: Partial<Question> = {}): Question => ({
    provider,
    model: MODEL[provider],
    reasoningEffort: null,
    prompt: 'hello "한글"\n줄 ' + EMOJI,
    answer: json(GOOD[provider]),
    ...more,
})

const listQuestions = () => [
    ...PROVIDERS.flatMap((provider) => [
        ask(provider),
        ask(provider, { reasoningEffort: 'high' }),
        ...FAILED_STATUSES.map((status) => ask(provider, { answer: json({ error: { message: 'm', type: 't', code: 'c' } }, status) })),
        ...['', 'no json', '[]', 'null', '"text"'].map((body) => ask(provider, { answer: { status: 200, body } })),
        ask(provider, { answer: json(GOOD[provider], 201) }),
    ]),
    ...OPENAI_MODELS.map((model) => ask('openai', { model, reasoningEffort: 'low' })),
    ...ANSWERS.map(({ provider, body }) => ask(provider, { answer: json(body) })),
]

const support = (supported: unknown) => ({ supported })
const effort = (supported: unknown, low: unknown, medium: unknown, high: unknown) => ({
    effort: { supported, low: support(low), medium: support(medium), high: support(high) },
})
const CLAUDE_MODELS = [
    'claude-3-5-sonnet',
    'claude-3-7-sonnet',
    'claude-4-opus',
    'claude-opus-4-5',
    'claude-sonnet-3-5',
    'CLAUDE-HAIKU-9',
    'claude-instant',
]

const LISTINGS: Listing[] = [
    {
        provider: 'openai',
        answers: [
            json({
                data: [...OPENAI_MODELS, 'x'.repeat(160), 'x'.repeat(161), EMOJI.repeat(80), EMOJI.repeat(81), ''].map((id) => ({
                    id,
                    object: 'model',
                })),
            }),
        ],
    },
    { provider: 'openai', answers: [json({ data: [{ id: 1 }] })] },
    { provider: 'openai', answers: [json({ error: 'nope' })] },
    { provider: 'anthropic', answers: [json({ data: CLAUDE_MODELS.map((id) => ({ id })) })] },
    { provider: 'anthropic', answers: [json({ data: [{ id: 'a', display_name: null }] })] },
    { provider: 'anthropic', answers: [json({ data: [{ id: 'a', display_name: '' }], has_more: null })] },
    { provider: 'anthropic', answers: [json({ data: [], last_id: 1 })] },
    {
        provider: 'anthropic',
        answers: [
            json({
                data: [
                    { id: 'claude-opus-4-1', display_name: 'Opus', capabilities: effort(true, true, false, true) },
                    { id: 'claude-opus-4-2', display_name: 'Opus', capabilities: effort(false, true, true, true) },
                    { id: 'claude-opus-4-3', display_name: 'Opus', capabilities: effort(true, true, true, 'yes') },
                    { id: 'claude-opus-4-4', display_name: 'Opus', capabilities: {} },
                    { id: 'claude-opus-4-5', display_name: 'Opus', capabilities: null },
                    { id: 'claude-3-haiku', display_name: 'Haiku', capabilities: 'none' },
                ],
                has_more: true,
                last_id: 'claude 3&haiku',
            }),
            json({ data: [{ id: 'claude-3-opus', display_name: 'Opus 3' }], has_more: true, last_id: 'claude 3&haiku' }),
        ],
    },
    { provider: 'anthropic', answers: [json({ data: [{ id: 'a' }], has_more: true, last_id: 'a' }), json({}, 500)] },
    { provider: 'anthropic', answers: [json({ data: [{ id: 'a' }], has_more: true, last_id: '' })] },
    { provider: 'anthropic', answers: [json({ data: [{ id: 'a' }], has_more: true })] },
    { provider: 'ollama', answers: [json({ models: [{ name: 'gpt-oss:20b', model: 'x' }, { name: '' }] })] },
    { provider: 'ollama', answers: [json({ models: [{ model: 'x' }] })] },
    ...PROVIDERS.flatMap((provider) => [
        ...FAILED_STATUSES.map((status) => ({ provider, answers: [json({ error: 'nope' }, status)] })),
        { provider, answers: [{ status: 200, body: 'no json' }] },
    ]),
]

const CHANGE = { operation: 'add', dayIndex: 0, timeLabel: '10:00', title: '제목', note: null, kindId: ID }
const changed = (values: Record<string, unknown>) => JSON.stringify({ changes: [{ ...CHANGE, ...values }] })
const PROPOSALS = [
    JSON.stringify({ changes: [CHANGE] }),
    `Here:\n${JSON.stringify({ changes: [CHANGE] })}\nDone`,
    '```json\n' + JSON.stringify({ changes: [CHANGE], more: 1 }) + '\n```',
    '',
    ' \n ',
    'no json',
    '5}',
    '} {',
    '{"changes": [',
    '{}',
    '{"changes":[]}',
    '{"changes":null}',
    '{"changes":{}}',
    '[{"changes":[]}]',
    '{"a":1} {"changes":[]}',
    JSON.stringify({ changes: Array.from({ length: 100 }, () => CHANGE) }),
    JSON.stringify({ changes: Array.from({ length: 101 }, () => CHANGE) }),
    changed({ title: 'x'.repeat(300), timeLabel: '시'.repeat(41), note: 'n'.repeat(301) }),
    changed({ title: `  ${'x'.repeat(199)} y`, timeLabel: `${BYTE_ORDER_MARK}1 `, note: '  n  ' }),
    changed({ title: `${NEXT_LINE}a` }),
    ...['title', 'timeLabel', 'kindId', 'note', 'itemId'].flatMap((name) => [null, 1, '', '  ', {}].map((value) => changed({ [name]: value }))),
    ...['update', 'delete', 'move', null].flatMap((operation) => [
        JSON.stringify({ changes: [{ operation, dayIndex: 0 }] }),
        JSON.stringify({ changes: [{ operation, dayIndex: 0, itemId: 'item' }] }),
        JSON.stringify({ changes: [{ operation, dayIndex: 0, itemId: null }] }),
    ]),
    ...[-1, 1.5, '0', null, 1e21, 9007199254740991, 9007199254740992].map((dayIndex) => changed({ dayIndex })),
    '{"changes":[{"operation":"delete","dayIndex":2.0,"itemId":""}]}',
    '{"changes":[{"operation":"delete","itemId":"a"}]}',
    '{"changes":["delete"]}',
]

const JOB = { tripId: ID, provider: 'openai', model: 'gpt-5', prompt: '질문' }
const FORMS: { schema: string; value: unknown }[] = [
    ...[
        JOB,
        { ...JOB, conversationId: ID, reasoningEffort: 'low', kind: 'proposal' },
        { ...JOB, conversationId: null },
        { ...JOB, conversationId: 'a' },
        { ...JOB, reasoningEffort: null },
        { ...JOB, reasoningEffort: 'xhigh' },
        { ...JOB, kind: null },
        { ...JOB, kind: 'answer' },
        { ...JOB, provider: 'codex' },
        { ...JOB, tripId: ID.replaceAll('-', '') },
        { ...JOB, model: '  gpt-5 ', prompt: ' 질문\n ' },
        { ...JOB, model: '' },
        { ...JOB, model: 'm'.repeat(160) },
        { ...JOB, model: 'm'.repeat(161) },
        { ...JOB, prompt: '  ' },
        { ...JOB, prompt: 'x'.repeat(8000) },
        { ...JOB, prompt: 'x'.repeat(8001) },
        { ...JOB, more: 1 },
        {},
        null,
        [],
    ].map((value) => ({ schema: 'aiJobInputSchema', value })),
    ...['  sk-test-key-1234  ', '  short  ', '12345678', '1234567', 'k'.repeat(500), 'k'.repeat(501), 1, null].map((key) => ({
        schema: 'aiKeyInputSchema',
        value: { provider: 'ollama', key },
    })),
    ...['approve', 'reject', 'applied', null].map((decision) => ({ schema: 'aiProposalDecisionSchema', value: { proposalId: ID, decision } })),
]

const KEY_TEXTS = [
    Buffer.alloc(32, 7).toString('base64'),
    Buffer.alloc(32, 255).toString('base64'),
    Buffer.alloc(32, 255).toString('base64url'),
    Buffer.alloc(32, 7).toString('base64').replace('=', ''),
    `${Buffer.alloc(32, 7).toString('base64').slice(0, 20)}\n${Buffer.alloc(32, 7).toString('base64').slice(20)}`,
    Buffer.alloc(31, 7).toString('base64'),
    Buffer.alloc(33, 7).toString('base64'),
    Buffer.alloc(32, 7).toString('hex'),
    '',
    'key',
]

export const TRIP_AI_GOLDEN = [
    defineGolden<Question>({
        name: 'ai-answer',
        file: PROVIDER_FILE,
        inputs: listQuestions,
        call: ({ generateProviderText }, { answer, ...question }) =>
            withAnswers([answer], async () => generateProviderText?.({ ...question, apiKey: KEY })),
    }),
    defineGolden<Listing>({
        name: 'ai-models',
        file: PROVIDER_FILE,
        inputs: () => LISTINGS,
        call: ({ listProviderModels }, { provider, answers }) => withAnswers(answers, async () => listProviderModels?.(provider, KEY)),
    }),
    defineGolden<string>({
        name: 'ai-proposal',
        file: 'src/entities/trip/ai/ai-proposal.repository.ts',
        inputs: () => PROPOSALS,
        call: ({ parseAiAnswer }, text) => {
            setUp()
            return parseAiAnswer?.('proposal', text)
        },
    }),
    defineGolden<{ schema: string; value: unknown }>({
        name: 'ai-forms',
        file: 'src/entities/trip/ai/ai.validate.ts',
        inputs: () => FORMS,
        call: (schemas, { schema, value }) => {
            const { success, data } = (schemas[schema] as unknown as Schema).safeParse(value)
            return success ? { value: data } : { issue: 'error.invalidInput' }
        },
    }),
    defineGolden<string>({
        name: 'ai-encryption-key',
        file: 'src/shared/trip/server/is-ai-encryption-key-valid.ts',
        inputs: () => KEY_TEXTS,
        call: ({ isAiEncryptionKeyValid }, text) => isAiEncryptionKeyValid?.(text),
    }),
]
