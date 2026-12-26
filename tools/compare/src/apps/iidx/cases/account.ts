import type { CompareCase, CompareSuite, RequestSpec } from '../../../types'

const PASSWORD = 'compare-password-한글'
const NEW_USER = { name: '새 사용자', email: 'New@Example.test', password: PASSWORD }

const get = (name: string, path: string, actor?: string): CompareCase<string> => ({ name, request: { path, actor } })
const send = (name: string, method: string, path: string, json: unknown, extra: Partial<RequestSpec<string>> = {}): CompareCase<string> => ({
    name,
    request: { method, path, json, ...extra },
})

export const accountSuite: CompareSuite<string> = {
    name: 'account',
    cases: [
        get('세션 비로그인', '/api/auth/get-session'),
        get('세션', '/api/auth/get-session', 'owner'),
        get('끝난 세션', '/api/auth/get-session', 'expired'),
        send('가입', 'POST', '/api/auth/sign-up/email', NEW_USER),
        send('겹치는 가입', 'POST', '/api/auth/sign-up/email', NEW_USER),
        send('로그인', 'POST', '/api/auth/sign-in/email', { email: 'new@example.test', password: PASSWORD }),
        send('틀린 비밀번호', 'POST', '/api/auth/sign-in/email', { email: 'new@example.test', password: 'wrong-password' }),
        send('다른 사이트의 로그인', 'POST', '/api/auth/sign-in/email', NEW_USER, { headers: { origin: 'https://evil.example.test' } }),
        get('사용자 목록', '/api/users'),
        get('사용자 목록의 틀린 쪽', '/api/users?page=0'),
        get('내 프로필 비로그인', '/api/profiles/me'),
        get('내 프로필', '/api/profiles/me', 'owner'),
        send(
            '프로필 바꾸기',
            'PATCH',
            '/api/profiles/me',
            { name: '새 이름', handle: 'renamed', bio: '', isPublic: true, avatarKey: null },
            { actor: 'owner' },
        ),
        send(
            '쓰고 있는 핸들',
            'PATCH',
            '/api/profiles/me',
            { name: '이름', handle: 'admin', bio: '', isPublic: true, avatarKey: null },
            { actor: 'owner' },
        ),
        get('남의 프로필', '/api/profiles/admin'),
        get('비공개 프로필', '/api/profiles/other'),
        send('로그아웃', 'POST', '/api/auth/sign-out', {}, { actor: 'other' }),
        get('로그아웃한 세션', '/api/auth/get-session', 'other'),
    ],
}
