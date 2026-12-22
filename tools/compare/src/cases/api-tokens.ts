import type { CompareCase, CompareSuite } from '../types'

const PATH = '/api/auth/token'
const SHADOWED = '원본은 better-auth 경로에 가려져 항상 404'

const createShadowedCase = (name: string, status: number, request: Omit<Extract<CompareCase['request'], { path: string }>, 'path'>): CompareCase => ({
    name,
    request: { path: PATH, ...request },
    intended: { status, reason: SHADOWED },
})

export const apiTokenSuite: CompareSuite = {
    name: 'api-tokens',
    cases: [
        createShadowedCase('비로그인 목록', 401, {}),
        createShadowedCase('관리자 목록', 200, { actor: 'admin' }),
        createShadowedCase('이름 있는 발급', 200, { method: 'POST', json: { name: '새 토큰' }, actor: 'user' }),
        createShadowedCase('이름 없는 발급', 200, { method: 'POST', json: {}, actor: 'user' }),
        createShadowedCase('빈 이름', 400, { method: 'POST', json: { name: '' }, actor: 'user' }),
        createShadowedCase('긴 이름', 400, { method: 'POST', json: { name: '가'.repeat(101) }, actor: 'user' }),
        { name: '비로그인 삭제', request: { method: 'DELETE', path: PATH, json: { token: 'api-token-admin' } } },
        { name: '남의 토큰 삭제 시도', request: { method: 'DELETE', path: PATH, json: { token: 'api-token-admin' }, actor: 'user' } },
        { name: '내 토큰 삭제', request: { method: 'DELETE', path: PATH, json: { token: 'api-token-admin' }, actor: 'admin' } },
        { name: '빈 토큰 삭제', request: { method: 'DELETE', path: PATH, json: { token: '' }, actor: 'admin' } },
    ],
}
