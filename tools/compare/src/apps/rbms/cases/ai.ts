import type { CompareCase, CompareSuite, UpstreamFixture } from '../../../types'

const ORIGIN = 'https://rbms.example.test'
const CREDENTIALS = '/api/fe/me/ai/credentials'
const SETTINGS = '/api/fe/me/ai/settings'
const LIMITS = '/api/admin/ai/limits'
const KEYS = {
    right: 'made-up-key-0123456789',
    wrong: 'made-up-wrong-key-000',
    forbidden: 'made-up-forbidden-key',
    slow: 'made-up-slowed-key-00',
    broken: 'made-up-broken-key-00',
}

type Options = { method?: string; json?: unknown; actor?: string }
const call = (name: string, path: string, { actor = 'owner', ...options }: Options = {}): CompareCase<string> => ({
    name,
    request: { path, actor, headers: { origin: ORIGIN }, ...options },
})
const register = (name: string, provider: string, api_key: unknown, actor?: string) =>
    call(name, `${CREDENTIALS}/${provider}`, { method: 'PUT', json: { api_key }, actor })
const anonymous = (name: string, path: string, method = 'GET', json?: unknown): CompareCase<string> => ({
    name: `비로그인 ${name}`,
    request: { path, method, json, headers: { origin: ORIGIN } },
})

const MODELS = { anthropic: `${CREDENTIALS}/anthropic/models`, openai: `${CREDENTIALS}/openai/models`, ollama: `${CREDENTIALS}/ollama/models` }
const answer = (match: RegExp, body: unknown, status = 200, headers: Record<string, string> = {}): UpstreamFixture => ({
    match,
    status,
    headers: { 'content-type': 'application/json', ...headers },
    body: JSON.stringify(body),
})

/** The keys, models, limits and usage of the AI services. Every limit is for an account, so each of them only gets a few requests. */
export const aiSuite: CompareSuite<string> = {
    name: 'ai',
    upstream: [
        answer(/api\.anthropic\.com\/v1\/models/, {
            data: [
                { id: 'claude-a', display_name: 'Claude A', capabilities: { structured_outputs: { supported: true } } },
                { id: 'claude-b', capabilities: { structured_outputs: { supported: false } } },
                { id: 'claude-c' },
            ],
        }),
        answer(new RegExp(`#${KEYS.wrong}$`), { error: { type: 'invalid_request_error', code: 'invalid_api_key' } }, 401, {
            'x-request-id': 'req_wrong',
        }),
        answer(new RegExp(`#${KEYS.forbidden}$`), { error: { code: 'unsupported_country_region_territory' } }, 403),
        answer(new RegExp(`#${KEYS.slow}$`), { error: { code: 'rate_limit_exceeded' } }, 429, { 'retry-after': '17' }),
        answer(new RegExp(`#${KEYS.broken}$`), {}, 500),
        answer(/api\.openai\.com\/v1\/models/, { data: [{ id: 'gpt-b' }, { id: 'gpt-a' }] }),
        answer(/ollama\.com\/api\/balance/, { included: {} }),
        answer(/ollama\.com\/api\/tags/, { data: [] }),
    ],
    cases: [
        anonymous('키 목록', CREDENTIALS),
        anonymous('키 등록', `${CREDENTIALS}/anthropic`, 'PUT', { api_key: KEYS.right }),
        anonymous('키 지우기', `${CREDENTIALS}/anthropic`, 'DELETE'),
        anonymous('설정', SETTINGS),
        anonymous('한도', LIMITS),
        call('게임 토큰으로는 안 됨', CREDENTIALS, { actor: 'game' }),
        call('원본이 저장한 키의 목록', CREDENTIALS),
        call('원본이 저장한 키 다시 확인', `${CREDENTIALS}/anthropic/validate`, { method: 'POST' }),
        call('모델 목록', MODELS.anthropic),
        call('모델 고르기', `${CREDENTIALS}/anthropic`, { method: 'PATCH', json: { model: 'claude-a' } }),
        call('틀린 모델', `${CREDENTIALS}/anthropic`, { method: 'PATCH', json: { model: 'has space' } }),
        call('없는 키의 모델', `${CREDENTIALS}/openai`, { method: 'PATCH', json: { model: 'gpt-a' } }),
        call('없는 키의 모델 목록', MODELS.openai),
        call('모르는 공급자', `${CREDENTIALS}/gemini`, { method: 'PATCH', json: { model: 'a' } }),
        register('틀린 키', 'openai', KEYS.wrong),
        register('막힌 키는 저장', 'openai', KEYS.forbidden),
        call('막힌 키의 모델 목록', MODELS.openai),
        register('다시 등록하면 모델이 비워짐', 'anthropic', `  ${KEYS.right} `),
        register('맞는 키로 바꾸기', 'openai', KEYS.right),
        register('다섯 번을 넘김', 'openai', KEYS.right),
        call('바꾼 뒤의 모델 목록', MODELS.openai),
        call('키 목록', CREDENTIALS),
        register('짧은 키', 'ollama', 'short', 'admin'),
        register('올라마', 'ollama', KEYS.right, 'admin'),
        call('목록의 형식이 틀림', MODELS.ollama, { actor: 'admin' }),
        register('요청이 많음', 'openai', KEYS.slow, 'admin'),
        register('공급자의 오류', 'openai', KEYS.broken, 'admin'),
        call('설정의 기본값', SETTINGS),
        call('설정 저장', SETTINGS, { method: 'PUT', json: { monthly_token_limit: 700_000, default_provider: 'openai' } }),
        call('설정의 틀린 값', SETTINGS, { method: 'PUT', json: { monthly_token_limit: 0, default_provider: null } }),
        call('설정에서 빠진 값', SETTINGS, { method: 'PUT', json: { monthly_token_limit: null } }),
        call('저장한 설정', SETTINGS),
        call('사용량', '/api/fe/me/ai/usage'),
        call('관리자가 아닌 사람의 한도', LIMITS),
        call('관리자가 아닌 사람이 한도 바꾸기', LIMITS, { method: 'PUT', json: {} }),
        call('한도의 기본값', LIMITS, { actor: 'admin' }),
        {
            ...call('한도 바꾸기', LIMITS, {
                method: 'PUT',
                json: { daily_calls: 60, concurrent_runs: 2, default_monthly_token_limit: 500_000 },
                actor: 'admin',
            }),
            extraStatements: { count: 1, reason: '관리자가 hub 사용자라서 이어진 게임 계정을 찾는다' },
        },
        call('한도의 틀린 값', LIMITS, {
            method: 'PUT',
            json: { daily_calls: 1001, concurrent_runs: 2, default_monthly_token_limit: null },
            actor: 'admin',
        }),
        call('바꾼 한도', LIMITS, { actor: 'admin' }),
        call('바꾼 한도에서의 사용량', '/api/fe/me/ai/usage', { actor: 'admin' }),
        call('너무 큰 본문', SETTINGS, { method: 'PUT', json: { more: 'x'.repeat(5000) } }),
        call('키 지우기', `${CREDENTIALS}/anthropic`, { method: 'DELETE' }),
        call('지운 키 지우기', `${CREDENTIALS}/anthropic`, { method: 'DELETE' }),
    ],
}
