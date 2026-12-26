import type { CompareCase, CompareSuite, RequestSpec } from '../../../types'

const PASSWORD = 'compare-password-한글'
const NEW_USER = { name: '새 사용자', email: 'New@Example.test', password: PASSWORD }
const SIGN_IN = '/api/auth/sign-in/email'
const SIGN_UP = '/api/auth/sign-up/email'

type Extra = Partial<RequestSpec<string>>
const post = (name: string, path: string, json: unknown, extra: Extra = {}): CompareCase<string> => ({
    name,
    request: { method: 'POST', path, json, ...extra },
})
const raw = (name: string, path: string, body: string, contentType: string, extra: Extra = {}): CompareCase<string> => ({
    name,
    request: { method: 'POST', path, body, headers: { 'content-type': contentType }, ...extra },
})
const signIn = (name: string, email: unknown, password: unknown, extra: Extra = {}) => post(name, SIGN_IN, { email, password }, extra)
const signUp = (name: string, changes: Record<string, unknown>, extra: Extra = {}) => post(name, SIGN_UP, { ...NEW_USER, ...changes }, extra)
const get = (name: string, path: string, actor?: string): CompareCase<string> => ({ name, request: { path, actor } })
const without = (key: keyof typeof NEW_USER) => Object.fromEntries(Object.entries(NEW_USER).filter(([name]) => name !== key))
const SAME_CLIENT = { headers: { 'x-forwarded-for': '203.0.113.77' } }

const intended = (status: number, reason: string, compareCase: CompareCase<string>): CompareCase<string> => ({
    ...compareCase,
    intended: { status, reason },
})

export const signInSuite: CompareSuite<string> = {
    name: 'sign-in',
    cases: [
        post('가입', SIGN_UP, NEW_USER),
        signUp('대소문자만 다른 가입', { email: 'NEW@example.TEST' }),
        signUp('이름이 빈 가입', { email: 'empty@example.test', name: '' }),
        signUp('역할을 넣은 가입', { email: 'role@example.test', role: 'admin' }),
        signUp('사진을 넣은 가입', { email: 'image@example.test', image: 'https://example.test/a.png' }),
        signUp('이모지 네 개의 비밀번호', { email: 'emoji@example.test', password: '😀😀😀😀' }),
        signUp('일곱 자의 비밀번호', { email: 'short@example.test', password: '1234567' }),
        signUp('빈 비밀번호', { email: 'short@example.test', password: '' }),
        signUp('128자의 비밀번호', { email: 'long@example.test', password: 'a'.repeat(128) }),
        signUp('129자의 비밀번호', { email: 'longer@example.test', password: 'a'.repeat(129) }),
        signUp('이모지 65개의 비밀번호', { email: 'longer@example.test', password: '😀'.repeat(65) }),
        signUp('형식이 틀린 이메일의 가입', { email: 'not-an-address' }),
        signUp('형식과 비밀번호가 틀린 가입', { email: 'not-an-address', password: 'short' }),
        signUp('ASCII 가 아닌 이메일의 가입', { email: 'nëw2@example.test' }),
        ...(['name', 'email', 'password'] as const).map((key) => post(key + ' 이 없는 가입', SIGN_UP, without(key))),
        signUp('이름이 숫자인 가입', { email: 'number@example.test', name: 1 }),
        signUp('image 가 숫자인 가입', { email: 'number@example.test', image: 1 }),
        signUp('image 가 null 인 가입', { email: 'number@example.test', image: null }),
        signUp('rememberMe 가 글자인 가입', { email: 'number@example.test', rememberMe: 'yes' }),
        signUp('role 이 숫자인 가입', { email: 'number@example.test', role: 1 }),
        signUp('다른 출처의 가입', { email: 'origin@example.test' }, { headers: { origin: 'https://evil.example.test' } }),
        signIn('로그인', 'new@example.test', PASSWORD),
        signIn('대문자로 적은 로그인', 'NEW@EXAMPLE.TEST', PASSWORD),
        signIn('조합이 다른 한글의 비밀번호', 'new@example.test', PASSWORD.normalize('NFD')),
        signIn('이름이 빈 사람의 로그인', 'empty@example.test', PASSWORD),
        signIn('이모지 비밀번호의 로그인', 'emoji@example.test', '😀😀😀😀'),
        signIn('원본에서 만든 비밀번호', 'owner@example.test', 'correct horse battery'),
        intended(
            415,
            'JSON 만 받는다',
            raw('양식으로 보낸 로그인', SIGN_IN, 'email=new%40example.test&password=a', 'application/x-www-form-urlencoded'),
        ),
        signIn('틀린 비밀번호', 'new@example.test', 'wrong-password'),
        signIn('없는 이메일', 'nobody@example.test', PASSWORD),
        signIn('비밀번호가 없는 계정', 'other@example.test', PASSWORD),
        signIn('일곱 자의 비밀번호로 로그인', 'new@example.test', '1234567'),
        signIn('빈 비밀번호로 로그인', 'new@example.test', ''),
        signIn('129자의 비밀번호로 로그인', 'new@example.test', 'a'.repeat(129)),
        ...[
            ' new@example.test',
            'new@example.test ',
            'nëw@example.test',
            'new@example',
            'new',
            '',
            'ｎｅｗ@example.test',
            'new@example.test\u{200b}',
        ].map((email) => signIn('형식이 틀린 이메일 ' + JSON.stringify(email), email, PASSWORD)),
        signIn('형식과 비밀번호가 틀린 로그인', 'new', 'a'.repeat(129)),
        post('비밀번호가 없는 로그인', SIGN_IN, { email: 'new@example.test' }),
        post('빈 본문의 로그인', SIGN_IN, {}),
        signIn('이메일이 숫자인 로그인', 1, PASSWORD),
        signIn('비밀번호가 null 인 로그인', 'new@example.test', null),
        post('rememberMe 가 글자인 로그인', SIGN_IN, { email: 'new@example.test', password: PASSWORD, rememberMe: 'yes' }),
        post('모르는 칸이 있는 로그인', SIGN_IN, { email: 'new@example.test', password: PASSWORD, extra: 1 }),
        post('배열인 본문', SIGN_IN, []),
        post('null 인 본문', SIGN_IN, null),
        raw('JSON 이 아닌 본문', SIGN_IN, '{bad', 'application/json'),
        raw('본문이 없는 로그인', SIGN_IN, '', 'application/json'),
        intended(415, 'JSON 만 받는다', raw('글자로 보낸 로그인', SIGN_IN, JSON.stringify(NEW_USER), 'text/plain')),
        raw('대문자로 적은 형식', SIGN_IN, JSON.stringify(NEW_USER), 'Application/JSON; charset=utf-8'),
        signIn('다른 출처', 'new@example.test', PASSWORD, { headers: { origin: 'https://evil.example.test' } }),
        signIn('출처가 null', 'new@example.test', PASSWORD, { headers: { origin: 'null' } }),
        signIn('쿠키가 있고 출처가 null', 'new@example.test', PASSWORD, { headers: { origin: 'null', cookie: 'a=1' } }),
        intended(403, '출처를 먼저 본다', signIn('다른 출처와 틀린 본문', 1, 1, { headers: { origin: 'https://evil.example.test' } })),
        intended(405, '없는 주소와 틀린 메서드를 가른다', get('GET 으로 로그인', SIGN_IN)),
        get('없는 주소', '/api/auth/nothing'),
        intended(405, '없는 주소와 틀린 메서드를 가른다', get('GET 으로 로그아웃', '/api/auth/sign-out')),
        intended(405, '코드가 다르다', post('POST 로 세션', '/api/auth/get-session', {})),
        post('비로그인의 로그아웃', '/api/auth/sign-out', {}),
        post('다른 출처의 로그아웃', '/api/auth/sign-out', {}, { actor: 'other', headers: { origin: 'https://evil.example.test' } }),
        get('다른 출처의 로그아웃 뒤의 세션', '/api/auth/get-session', 'other'),
        ...[1, 2, 3, 4].map((number) => signIn('한 주소의 로그인 ' + number, 'nobody@example.test', 'wrong-password', SAME_CLIENT)),
        ...[1, 2, 3, 4].map((number) => signUp('한 주소의 가입 ' + number, { email: 'bad' }, SAME_CLIENT)),
        get('확장의 세션 비로그인', '/api/extension/session'),
        get('확장의 세션', '/api/extension/session', 'owner'),
        get('확장의 끝난 세션', '/api/extension/session', 'expired'),
        get('세션을 늘리지 않는 조회', '/api/auth/get-session?disableRefresh=true', 'owner'),
    ],
}
