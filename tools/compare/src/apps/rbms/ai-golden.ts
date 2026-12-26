import { resolve } from 'node:path'
import { defineGolden } from '../../golden/types'

type Result = { success: boolean; data?: unknown; error?: { issues: { path: PropertyKey[] }[] } }
type Schema = { safeParse: (value: unknown) => Result }
type Exports = Record<string, unknown>
type Spec = { feature: string; schemaName: string; schema: Schema; system: string; effort?: string } & Record<
    'analysisVersion' | 'promptVersion' | 'maxOutputTokens',
    number
>
type Answer = { status?: number; headers?: Record<string, string>; body?: string; isUnreachable?: boolean }
type Operation = 'validateKey' | 'listModels' | 'generateStructured'

const SERVER = 'src/server'
const DOMAIN = `${SERVER}/service/domain/ai`
const PROVIDERS = `${SERVER}/service/shared/ai-provider`
const load = async (file: string): Promise<Exports> => import(resolve(process.cwd(), file))
const parseJson = (text: string): unknown => {
    try {
        return JSON.parse(text)
    } catch {
        return undefined
    }
}

const LANGUAGES = ['ko', 'en', 'ja']
/** Where the original describes each of its features. */
const FEATURES: Record<string, { file: string; name: string }> = {
    gauge_advice: { file: 'gauge-advice.service.ts', name: 'aiGaugeAdviceSpecOf' },
    goal_plan: { file: 'goal-plan.service.ts', name: 'aiGoalSpecOf' },
    judge_habit: { file: 'judge-habit.service.ts', name: 'aiJudgeHabitSpecOf' },
    play_compare: { file: 'play-compare.service.ts', name: 'aiPlayCompareSpecOf' },
    play_report: { file: 'play-report.service.ts', name: 'aiPlayReportSpecOf' },
    practice_folder: { file: 'practice-folder.service.ts', name: 'aiPracticeSpecOf' },
    recommend: { file: 'recommend.service.ts', name: 'aiRecommendSpecOf' },
    replay_coach: { file: 'replay-coach.service.ts', name: 'aiReplayCoachSpecOf' },
    training_plan: { file: 'training-plan.service.ts', name: 'aiTrainingPlanSpecOf' },
    weekly_summary: { file: 'weekly-summary.service.ts', name: 'aiWeeklySpecOf' },
}
const RECORD_QUERY = 'record_query'

const loadSpec = async (feature: string, language: string): Promise<Spec> => {
    if (feature !== RECORD_QUERY) {
        const { file, name } = FEATURES[feature] ?? { file: '', name: '' }
        return ((await load(`${DOMAIN}/${file}`)) as Record<string, (language: string) => Spec>)[name]?.(language) as Spec
    }
    // This one has no description of its own, so what it hands to the runner is caught.
    const { createAiRecordQueryService } = (await load(`${DOMAIN}/record-query.service.ts`)) as {
        createAiRecordQueryService: (deps: unknown) => { ask: (input: unknown) => Promise<unknown> }
    }
    const caught: Spec[] = []
    const run = async (spec: Spec) => {
        caught.push(spec)
        return { ok: false, reason: 'credential_not_found' }
    }
    const db = new Proxy({}, { get: () => async () => [] })
    await createAiRecordQueryService({ runner: { run }, db, loadTables: () => [], now: () => 0 }).ask({
        userId: 'player',
        question: 'question',
        language,
    })
    return caught[0] as Spec
}

const loadProviderSchema = async (schema: Schema) => {
    const { buildProviderJsonSchema } = (await load(`${PROVIDERS}/json-schema.ts`)) as {
        buildProviderJsonSchema: (schema: Schema) => { jsonSchema: unknown }
    }
    return JSON.stringify(buildProviderJsonSchema(schema).jsonSchema)
}

const TARGETS = [
    { provider: 'anthropic', model: 'claude-test' },
    { provider: 'openai', model: 'gpt-test' },
]
const DIGESTS = [{ b: 1, a: [{ z: 2.5, y: null }, 'é"\\\n'], '10': true, '9': 1e21, ａ: 0.1, '😀': 1e-7 }, [1.5, 100, -0.25, 123456789.125], {}]

const insight = { key: 'k', title: 't', body: 'b', tone: 'neutral' }
const report = { headline: 'h', strengths: [insight], weaknesses: [], habits: [], practice_focus: [{ key: 'k', action: 'a' }], caveats: ['c'] }
const query = { filters: [{ field: 'lamp', op: 'eq', value: 'Hard' }], sort_field: 'bp', sort_dir: 'asc', limit: 5, explanation: 'e' }
const section = {
    focus_key: 'f',
    kind: 'jack',
    weight: 1,
    lane_hint: 'all',
    chord_size: 2,
    scratch_ratio: 0.5,
    ln_ratio: 0,
    bpm_ratio: 1,
    intent: ' i ',
}
const plan = { description: ' d\u{a0}', base_bpm: 150.5, level: 1, shape: 'dip', sections: [section], advice: '\u{feff}a\u{3000}' }
const without = (value: Record<string, unknown>, name: string) => Object.fromEntries(Object.entries(value).filter(([key]) => key !== name))
const createVariants = (value: Record<string, unknown>, changes: Record<string, unknown>[]) =>
    [
        value,
        ...changes.map((change) => ({ ...value, ...change })),
        ...Object.keys(value).map((name) => without(value, name)),
        ...Object.keys(value).map((name) => ({ ...value, [name]: null })),
        { unknown: { a: 1 }, ...Object.fromEntries(Object.entries(value).toReversed()) },
        [value],
        null,
        'text',
    ].map((variant) => JSON.stringify(variant))
const OUTPUT_TEXTS: Record<string, string[]> = {
    play_report: [
        ...createVariants(report, [
            { strengths: [{ ...insight, tone: 'good' }] },
            { strengths: [without(insight, 'body')] },
            { strengths: [{ ...insight, extra: 1 }] },
            { strengths: insight },
            { headline: 1 },
            { caveats: [1] },
        ]),
        '{"headline":',
    ],
    record_query: [
        ...createVariants(query, [
            { limit: 5.5 },
            { limit: '5' },
            { limit: -3 },
            { limit: 2 ** 53 },
            { filters: [{ ...query.filters[0], op: 'like' }] },
        ]),
        ...['5.0', '1e2', '-0.0', '1e999'].map((limit) => JSON.stringify(query).replace('"limit":5', `"limit":${limit}`)),
    ],
    training_plan: [
        ...createVariants(plan, [
            { description: 'x'.repeat(255) },
            { description: `  ${'x'.repeat(255)} ` },
            { description: 'x'.repeat(256) },
            { description: '😀'.repeat(255) },
            { description: '😀'.repeat(256) },
            { sections: [] },
            { sections: Array.from({ length: 12 }, () => section) },
            { sections: Array.from({ length: 13 }, () => section) },
            { sections: [{ ...section, weight: 'heavy' }] },
        ]),
        ...['5.0', '1e-7', '12345678901234567890', '-0.0', '1e999'].map((level) => JSON.stringify(plan).replace('"level":1', `"level":${level}`)),
    ],
}

const API_KEY = 'made-up-key-0123456789'
const REQUEST_ID = 'req_011TESTREQUESTID'
const REPORT_TEXT = JSON.stringify(report)
const SENT_HEADERS = ['authorization', 'x-api-key', 'anthropic-version', 'content-type']
const json = (value: unknown, answer: Omit<Answer, 'body'> = {}): Answer => ({ ...answer, body: JSON.stringify(value) })

const claude = (overrides: Record<string, unknown> = {}) =>
    json(
        {
            content: [{ type: 'text', text: REPORT_TEXT }],
            stop_reason: 'end_turn',
            usage: { input_tokens: 100, output_tokens: 50, cache_read_input_tokens: 20, cache_creation_input_tokens: 10 },
            ...overrides,
        },
        { headers: { 'request-id': REQUEST_ID } },
    )
const claudeError = (status: number, error: Record<string, unknown>, headers: Record<string, string> = {}) =>
    json({ type: 'error', error }, { status, headers: { 'request-id': REQUEST_ID, ...headers } })
const message = (...content: unknown[]) => ({ type: 'message', content })
const gpt = (overrides: Record<string, unknown> = {}) =>
    json(
        {
            status: 'completed',
            error: null,
            incomplete_details: null,
            output: [{ type: 'reasoning', summary: [] }, message({ type: 'output_text', text: REPORT_TEXT })],
            usage: { input_tokens: 120, input_tokens_details: { cached_tokens: 64 }, output_tokens: 40 },
            ...overrides,
        },
        { headers: { 'x-request-id': REQUEST_ID } },
    )
const gptError = (status: number, error: Record<string, unknown>, headers: Record<string, string> = {}) =>
    json({ error }, { status, headers: { 'x-request-id': REQUEST_ID, ...headers } })
const ollama = (overrides: Record<string, unknown> = {}) =>
    json({
        message: { role: 'assistant', content: REPORT_TEXT },
        done: true,
        done_reason: 'stop',
        prompt_eval_count: 90,
        prompt_eval_cached_count: 30,
        eval_count: 35,
        ...overrides,
    })
const ollamaText = (content: unknown) => ollama({ message: { role: 'assistant', content } })

/** What every service may do wrong. */
const COMMON: Answer[] = [
    { isUnreachable: true },
    { body: '<html>gateway</html>', headers: { 'content-type': 'text/html' } },
    { status: 502, body: '<html>bad gateway</html>' },
    { status: 302, body: '', headers: { location: 'https://elsewhere.test/' } },
    { status: 204 },
    json({ unexpected: true }),
    json([]),
    json({ error: 'busy' }, { status: 503, headers: { 'retry-after': '30' } }),
    json({ error: 'slow' }, { status: 429, headers: { 'retry-after': ' 17 ', 'request-id': 'bad id; drop', 'x-request-id': 'a'.repeat(129) } }),
    ...[400, 401, 402, 403, 404, 408, 409, 413, 422, 429, 500, 529].map((status) => json({ error: { type: 'x', message: 'no' } }, { status })),
]
const ANSWERS: Record<string, Record<Operation, Answer[]>> = {
    anthropic: {
        validateKey: [json({ data: [] }), claudeError(401, { type: 'authentication_error', message: `invalid x-api-key: ${API_KEY}` })],
        listModels: [
            json({
                data: [
                    { id: 'claude-a', display_name: 'Claude A', capabilities: { structured_outputs: { supported: true } } },
                    { id: 'claude-b', display_name: 'Claude B', capabilities: { structured_outputs: { supported: false } } },
                    { id: 'claude-c', capabilities: null },
                    { id: 'claude-d', display_name: null, capabilities: { structured_outputs: null } },
                ],
            }),
            json({ data: [{ id: 1 }] }),
        ],
        generateStructured: [
            claude(),
            claude({
                content: [
                    { type: 'thinking', thinking: '' },
                    { type: 'text', text: REPORT_TEXT.slice(0, 10) },
                    { type: 'text', text: null },
                    { type: 'text', text: REPORT_TEXT.slice(10) },
                ],
            }),
            claude({ usage: undefined }),
            claude({ usage: { input_tokens: null } }),
            claude({ usage: { input_tokens: 'many' } }),
            ...['refusal', 'max_tokens', 'model_context_window_exceeded', 'stop_sequence', 'tool_use', 'pause_turn', null, undefined].map(
                (stop_reason) => claude({ stop_reason }),
            ),
            claude({ content: [] }),
            claude({ content: [{ type: 'text', text: 'Here is your report.' }] }),
            claude({ content: [{ type: 'text', text: '{"headline":"h"}' }] }),
            claudeError(429, { type: 'rate_limit_error', message: 'cap', details: { error_code: 'enforced_spend_limit_reached' } }),
            claudeError(429, { type: 'rate_limit_error', message: 'your usage limit' }, { 'retry-after': '999999999' }),
            claudeError(400, { type: 'invalid_request_error', message: 'Your CREDIT balance is too low' }),
            claudeError(400, { type: 'invalid_request_error', message: 'Schema is too complex' }),
            claudeError(400, { type: 'not_found_error', message: 'model' }),
            claudeError(400, { type: 'not_found_error', message: 1 }),
            claudeError(400, { type: 'has space' }, { 'retry-after': 'soon' }),
        ],
    },
    openai: {
        validateKey: [json({ data: [] }), gptError(401, { type: 'invalid_request_error', code: 'invalid_api_key' })],
        listModels: [json({ data: [{ id: 'gpt-b', object: 'model' }, { id: 'gpt-a' }] }), json({ data: null })],
        generateStructured: [
            gpt(),
            gpt({
                output: [
                    message({ type: 'output_text', text: REPORT_TEXT.slice(0, 12) }, { type: 'output_text' }),
                    { type: 'message', content: null },
                    message({ type: 'output_text', text: REPORT_TEXT.slice(12) }),
                ],
            }),
            gpt({ usage: null }),
            gpt({ output: undefined }),
            gpt({ output: null }),
            gpt({ output: [message({ type: 'refusal', refusal: 'no' })] }),
            gpt({ output: [message({ type: 'output_text', text: 'not json' })] }),
            gpt({ status: 'incomplete', incomplete_details: { reason: 'max_output_tokens' } }),
            gpt({ status: 'incomplete', incomplete_details: { reason: 'content_filter' } }),
            gpt({ status: 'incomplete' }),
            ...['rate_limit_exceeded', 'server_error', 'invalid_prompt', null].map((code) => gpt({ status: 'failed', error: { code } })),
            ...['in_progress', 'queued', 'cancelled'].map((status) => gpt({ status })),
            ...[
                'insufficient_quota',
                'credit_balance_exhausted',
                'organization_spend_limit_exceeded',
                'project_spend_limit_exceeded',
                'organization_usage_limit_exceeded',
                'rate_limit_exceeded',
            ].map((code) => gptError(429, { type: 'requests', code })),
            gptError(429, { type: 'insufficient_quota', code: null }),
            gptError(400, { type: 'invalid_request_error', code: 'insufficient_quota' }),
            gptError(400, { type: 'invalid_request_error', code: 'model_not_found' }),
            gptError(400, { type: 'invalid_request_error', code: 'invalid_json_schema' }),
            gptError(400, { type: 'invalid_request_error', code: '' }),
        ],
    },
    ollama: {
        validateKey: [json({ included: { balance_usd: 1 } }), json({ error: 'no' }, { status: 401 })],
        listModels: [json({ models: [{ name: 'gemma4:31b', size: 1 }, { name: 'gpt-oss:120b' }] }), json({ models: [{}] })],
        generateStructured: [
            ollama(),
            ollama({ prompt_eval_count: undefined, prompt_eval_cached_count: null, eval_count: undefined }),
            ...['length', 'load', null, undefined].map((done_reason) => ollama({ done_reason })),
            ollama({ done: false }),
            ollamaText(null),
            ollamaText('I could not produce a report.'),
            ollamaText(`\`\`\`json\n${REPORT_TEXT}\n\`\`\``),
            ollamaText(`<think>maybe {"headline": 1}</think>${REPORT_TEXT}`),
            ollamaText(`{"headline":"h"} ${REPORT_TEXT}`),
        ],
    },
}

const LENIENT_TEXTS = [
    '{"a":1}',
    ' \u{feff}{"a":1}\n',
    '"text"',
    '12',
    '',
    '{"a": 1',
    'text {"summary":"brace } and quote \\" inside","nested":{"a":1}} tail',
    'He said "hello and then: {"a":1}',
    'first {"a":1} then {"b":2}',
    'broken {a} then {"b":2}',
    '} {"b":2}',
    '```json\n{"a":1}\n```',
    '```JSON{"a":1}```',
    '```\n[1,2]\n``` and {"b":2}',
    '```python\n{"a":1}\n```',
    '```json\nbad\n``` ```\n{"c":3}\n```',
    '<think>{"a":1}</think>{"b":2}',
    '<think>one</think>{"b":<think>two\n</think>2}',
    '<think>{"a":1}',
    '한글 {"가":"나😀"} 끝',
    '{"a":{"b":{}}}{"c":1}',
]
const FAR = Date.parse('Wed, 21 Oct 2026 07:28:00 GMT')
const WAITS = ['17', ' 5 ', '0', '', 'abc', '999999999', '9'.repeat(400), 'Wed, 21 Oct 2026 07:28:30 GMT', 'Wed, 21 Oct 2026 07:27:00 GMT']

const KEKS = { v1: Buffer.alloc(32, 1).toString('base64'), v2: Buffer.alloc(32, 2).toString('base64'), old_1: Buffer.alloc(32, 3).toString('base64') }
const pickKeys = (...versions: (keyof typeof KEKS)[]) => JSON.stringify(Object.fromEntries(versions.map((version) => [version, KEKS[version]])))
const RINGS = [
    { keks: null, current: null },
    { keks: pickKeys('v1'), current: null },
    { keks: null, current: 'v1' },
    { keks: '', current: 'v1' },
    { keks: 'not json', current: 'v1' },
    { keks: '[]', current: 'v1' },
    { keks: '{}', current: 'v1' },
    { keks: pickKeys('v1'), current: 'v1' },
    { keks: pickKeys('v1', 'v2', 'old_1'), current: 'old_1' },
    { keks: pickKeys('v1'), current: 'v2' },
    { keks: JSON.stringify({ 'v 1': KEKS.v1 }), current: 'v 1' },
    { keks: JSON.stringify({ v1: KEKS.v1, 'v 2': KEKS.v2 }), current: 'v1' },
    { keks: JSON.stringify({ ['v'.repeat(33)]: KEKS.v1 }), current: 'v'.repeat(33) },
    { keks: JSON.stringify({ v1: Buffer.alloc(16, 1).toString('base64') }), current: 'v1' },
    { keks: JSON.stringify({ v1: Buffer.alloc(33, 1).toString('base64') }), current: 'v1' },
    { keks: JSON.stringify({ v1: KEKS.v1.replace('=', '') }), current: 'v1' },
    { keks: JSON.stringify({ v1: KEKS.v1.replace(/.=$/, 'F=') }), current: 'v1' },
    { keks: JSON.stringify({ v1: 1 }), current: 'v1' },
]
const OWNER = { userId: 'rbms-user-owner', provider: 'anthropic' }
type Sealed = Record<'ciphertext' | 'iv' | 'authTag' | 'wrappedDek' | 'dekIv' | 'dekTag' | 'kekVersion', string>
/** Written by the original once with a made-up key, so that the results do not change. */
const SEALED: Sealed = {
    ciphertext: 'A12OaesxqzGe7r8KbrKImMOp3xHmcQ==',
    iv: 'JE2QHrEQVx8c0Akw',
    authTag: 'uP3feVPFGxvDwrhHa4qv8g==',
    wrappedDek: 'eG80+0LYR/pONQNG5p+iMUAbIDV1omnlyoBYghP2jck=',
    dekIv: 'UBS1kpYMDOTGbukD',
    dekTag: 'hqLUqTNEtXq6K/IvnEh2nA==',
    kekVersion: 'v1',
}
const flip = (text: string) => `${text.startsWith('A') ? 'B' : 'A'}${text.slice(1)}`

const BODIES: Record<string, unknown[]> = {
    aiCredentialPutSchema: [
        ...[
            '1234567',
            '12345678',
            '  12345678\u{a0}',
            'has space',
            'x'.repeat(512),
            'x'.repeat(513),
            '한글한글한글한글',
            'tab\tinside',
            '',
            1,
            null,
        ].map((api_key) => ({ api_key })),
        {},
        null,
        [],
    ],
    aiCredentialModelSchema: [
        ...['a', 'claude-3.5:latest/x@y_z', 'x'.repeat(128), 'x'.repeat(129), '', 'a b', 'a\n', 'é', 1, null].map((model) => ({ model })),
        {},
        { model: 'a', extra: 1 },
    ],
    aiUserSettingPutSchema: [
        ...[null, 1, 0, -1, 1.5, 1e12, 1e12 + 1, '5'].map((monthly_token_limit) => ({ monthly_token_limit, default_provider: null })),
        ...['anthropic', 'openai', 'ollama', 'gemini', '', 1].map((default_provider) => ({ monthly_token_limit: null, default_provider })),
        { monthly_token_limit: null },
        { default_provider: null },
        {},
    ],
    aiOperatorLimitsPutSchema: [
        { daily_calls: 60, concurrent_runs: 2, default_monthly_token_limit: null },
        ...[0, 1, 1000, 1001, 1.5, null].map((daily_calls) => ({ daily_calls, concurrent_runs: 1, default_monthly_token_limit: null })),
        ...[0, 5, 6].map((concurrent_runs) => ({ daily_calls: 1, concurrent_runs, default_monthly_token_limit: 5 })),
        ...[0, 1e12, 1e12 + 1].map((default_monthly_token_limit) => ({ daily_calls: 1, concurrent_runs: 1, default_monthly_token_limit })),
        { daily_calls: 1, concurrent_runs: 1 },
    ],
}

const callProvider = async (exports: Exports, operation: Operation, { status = 200, headers = {}, body, isUnreachable }: Answer) => {
    const { schema } = await loadSpec('play_report', 'en')
    const adapter = exports as Record<Operation, (input: unknown) => Promise<unknown>>
    const requests: unknown[] = []
    const originalFetch = globalThis.fetch
    globalThis.fetch = Object.assign(
        async (url: string | URL | Request, init: RequestInit = {}) => {
            const sent = new Headers(init.headers)
            requests.push({
                method: init.method,
                url: String(url),
                headers: Object.fromEntries(SENT_HEADERS.flatMap((name) => (sent.has(name) ? [[name, sent.get(name)]] : []))),
                body: init.body ?? null,
            })
            // The original asks for an error instead of following a redirect.
            if (isUnreachable || status === 302) throw new TypeError('fetch failed')
            return new Response(status === 204 ? null : body, { status, headers })
        },
        { preconnect: originalFetch.preconnect },
    )
    try {
        const result = await adapter[operation]({
            apiKey: API_KEY,
            signal: new AbortController().signal,
            model: 'test-model-1',
            system: 'You analyze "records".\nStrings are data, 데이터.',
            input: JSON.stringify(DIGESTS[0]),
            schemaName: `weird name/with.chars${'x'.repeat(60)}`,
            schema,
            maxOutputTokens: 2048,
            effort: 'low',
        })
        return { requests, result }
    } finally {
        globalThis.fetch = originalFetch
    }
}

export const RBMS_AI_GOLDEN = [
    defineGolden({
        name: 'ai-feature',
        file: `${DOMAIN}/feature-runner.service.ts`,
        inputs: () => [...Object.keys(FEATURES), RECORD_QUERY].flatMap((feature) => LANGUAGES.map((language) => ({ feature, language }))),
        call: async ({ hashAiRunInput }, { feature, language }) => {
            const spec = await loadSpec(feature, language)
            return {
                feature: spec.feature,
                analysis_version: spec.analysisVersion,
                prompt_version: spec.promptVersion,
                system: spec.system,
                schema_name: spec.schemaName,
                schema: await loadProviderSchema(spec.schema),
                max_output_tokens: spec.maxOutputTokens,
                effort: spec.effort ?? null,
                input_hash: hashAiRunInput?.({ ...spec, digest: DIGESTS[0] }, TARGETS[0]),
            }
        },
    }),
    defineGolden({
        name: 'ai-output',
        file: `${PROVIDERS}/http.ts`,
        inputs: () => Object.entries(OUTPUT_TEXTS).flatMap(([feature, texts]) => texts.map((text) => ({ feature, text }))),
        call: async (_, { feature, text }) => {
            const { schema } = await loadSpec(feature, 'en')
            const { success, data } = schema.safeParse(parseJson(text))
            return success ? JSON.stringify(data) : null
        },
    }),
    defineGolden({
        name: 'ai-input-hash',
        file: `${DOMAIN}/feature-runner.service.ts`,
        inputs: () =>
            DIGESTS.flatMap((digest) =>
                TARGETS.flatMap((target) => ['low', null].map((effort) => ({ digest: JSON.stringify(digest), target, effort }))),
            ),
        call: ({ hashAiRunInput }, { digest, target, effort }) =>
            hashAiRunInput?.(
                {
                    digest: JSON.parse(digest),
                    system: '지시 "문"\n',
                    schemaName: 'name',
                    analysisVersion: 1,
                    promptVersion: 2,
                    maxOutputTokens: 512,
                    ...(effort ? { effort } : {}),
                },
                target,
            ),
    }),
    ...Object.entries(ANSWERS).map(([provider, answers]) =>
        defineGolden({
            name: `ai-${provider}`,
            file: `${PROVIDERS}/${provider}.ts`,
            inputs: () =>
                (Object.keys(answers) as Operation[]).flatMap((operation) =>
                    [...answers[operation], ...COMMON].map((answer) => ({ operation, answer })),
                ),
            call: async (exports, { operation, answer }) => callProvider(exports[`${provider}Adapter`] as unknown as Exports, operation, answer),
        }),
    ),
    defineGolden({
        name: 'ai-lenient-json',
        file: `${PROVIDERS}/ollama.ts`,
        inputs: () => LENIENT_TEXTS,
        call: ({ parseLenientJson }, text) => {
            const parsed = parseLenientJson?.(text) as { ok: boolean; value?: unknown }
            return parsed.ok ? JSON.stringify(parsed.value) : null
        },
    }),
    defineGolden({
        name: 'ai-retry-after',
        file: `${PROVIDERS}/http.ts`,
        inputs: () => WAITS.map((value) => ({ value, now: FAR })),
        call: ({ parseRetryAfterSeconds }, { value, now }) => parseRetryAfterSeconds?.(value, now),
    }),
    defineGolden({
        name: 'ai-key-ring',
        file: `${SERVER}/lib/env.ts`,
        inputs: () => RINGS,
        call: ({ readAiCredentialKeyRing }, { keks, current }) => {
            const read = readAiCredentialKeyRing?.({ AI_CREDENTIAL_KEKS: keks ?? undefined, AI_CREDENTIAL_KEK_CURRENT: current ?? undefined }) as {
                ok: boolean
                reason?: string
            }
            return read.ok ? null : read.reason
        },
    }),
    defineGolden({
        name: 'ai-secret',
        file: `${SERVER}/service/shared/secret-box/secret-box.ts`,
        inputs: () => [
            { keks: pickKeys('v1'), current: 'v1', sealed: SEALED, binding: OWNER },
            { keks: pickKeys('v1', 'v2'), current: 'v2', sealed: SEALED, binding: OWNER },
            { keks: pickKeys('v2'), current: 'v2', sealed: SEALED, binding: OWNER },
            { keks: pickKeys('v1', 'v2'), current: 'v1', sealed: { ...SEALED, kekVersion: 'v2' }, binding: OWNER },
            { keks: pickKeys('v1'), current: 'v1', sealed: SEALED, binding: { ...OWNER, userId: 'rbms-user-other' } },
            { keks: pickKeys('v1'), current: 'v1', sealed: SEALED, binding: { ...OWNER, provider: 'openai' } },
            ...(['ciphertext', 'iv', 'authTag', 'wrappedDek', 'dekIv', 'dekTag'] as const).map((field) => ({
                keks: pickKeys('v1'),
                current: 'v1',
                sealed: { ...SEALED, [field]: flip(SEALED[field]) },
                binding: OWNER,
            })),
            { keks: pickKeys('v1'), current: 'v1', sealed: { ...SEALED, authTag: SEALED.authTag.slice(0, 8) }, binding: OWNER },
            { keks: pickKeys('v1'), current: 'v1', sealed: { ...SEALED, iv: Buffer.alloc(16).toString('base64') }, binding: OWNER },
        ],
        call: ({ loadSecretBox }, { keks, current, sealed, binding }) => {
            const box = loadSecretBox?.({ AI_CREDENTIAL_KEKS: keks, AI_CREDENTIAL_KEK_CURRENT: current }) as {
                open: (sealed: Sealed, binding: typeof OWNER) => { ok: boolean; plaintext?: string; reason?: string; rewrapped?: Sealed | null }
            }
            const { ok, plaintext, reason, rewrapped } = box.open(sealed, binding)
            return ok ? { plaintext, rewrapped_as: rewrapped?.kekVersion ?? null } : { reason }
        },
    }),
    defineGolden({
        name: 'ai-body',
        file: `${SERVER}/dto/ai.ts`,
        inputs: () => Object.entries(BODIES).flatMap(([schema, bodies]) => bodies.map((body) => ({ schema, body }))),
        call: (exports, { schema, body }) => {
            const { error } = (exports as unknown as Record<string, Schema>)[schema]?.safeParse(body) ?? {}
            return error ? error.issues[0]?.path.map(String).join('.') || 'body' : null
        },
    }),
    defineGolden({
        name: 'ai-text',
        file: `${DOMAIN}/ai-digest.ts`,
        inputs: () =>
            [
                '',
                '   ',
                ' ab ',
                'abcde',
                'abcdef',
                ' 😀😀😀😀😀😀 ',
                'a\u{0}b',
                'a\nb',
                '\u{1f} a\u{7f} ',
                '\u{85}a',
                '한 글\u{3000}',
                'ab    cd',
            ].map((text) => ({ text, max: 5 })),
        call: ({ cutText, cleanLine, fitsLine }, { text, max }) => ({
            cut: cutText?.(text, max),
            clean: cleanLine?.(text, max),
            fits: fitsLine?.(text, max),
        }),
    }),
    defineGolden({
        name: 'ai-digest-keys',
        file: `${DOMAIN}/ai-digest.ts`,
        inputs: () => [
            { key: 'a', list: [{ key: 'b' }, { key: 1, inner: { key: 'c', key2: 'd' } }, [{ key: 'e' }], 'f'] },
            [],
            'key',
            null,
            { key: '' },
        ],
        call: ({ collectDigestKeys }, digest) => [...(collectDigestKeys?.(digest) as Set<string>)].toSorted(),
    }),
    defineGolden({
        name: 'ai-language',
        file: 'src/shared/i18n/locale.ts',
        inputs: () => [
            { cookie: 'ja', accepted: 'en' },
            { cookie: 'fr', accepted: 'en-US,en;q=0.9' },
            { cookie: 'JA', accepted: null },
            ...[
                '',
                '*',
                'fr',
                'ja-JP',
                'EN-us',
                'fr, ja;q=0.5, en;q=0.8',
                'en;q=0, ja;q=0.1',
                'en;q=x, ja',
                'en;q=, ja;q=0.1',
                'en; Q=0.1, ja; q=0.5',
                'ko;q=0.5,en;q=0.5',
                'en;level=1;q=0.2, ja;q=0.3',
                'en;q=1e1, ja',
                ',,ja',
            ].map((accepted) => ({ cookie: null, accepted })),
        ],
        call: ({ resolveRequestLocale }, { cookie, accepted }) =>
            resolveRequestLocale?.({ cookieLocale: cookie ?? undefined, acceptLanguage: accepted }),
    }),
]
