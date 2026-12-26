import type { CompareCase, CompareSuite, RequestSpec } from '../../../types'
import { OWNER, createToken } from '../visitors'

const PATH = '/api/profile'
const RECIPE = { id: 'my-tool', displayName: '내 도구', category: 'custom' }

const read = (name: string, request: Omit<RequestSpec<string>, 'path'> = {}): CompareCase<string> => ({ name, request: { path: PATH, ...request } })
const replace = (name: string, json: unknown, actor = 'owner'): CompareCase<string> => ({ name, request: { path: PATH, method: 'PUT', actor, json } })
const readWith = (name: string, token: string) => read(name, { headers: { authorization: `Bearer ${token}` } })

export const profileSuite: CompareSuite<string> = {
    name: 'profile',
    cases: [
        { name: '상태', request: { path: '/api/health' } },
        read('비로그인'),
        readWith('다른 키로 서명한 토큰', createToken(OWNER, { secret: 'another' })),
        readWith('끝난 토큰', createToken(OWNER, { expiresAt: 1 })),
        read('프로필', { actor: 'owner' }),
        read('저장한 것이 없는 사용자', { actor: 'newcomer' }),
        replace('키의 순서만 바꾸기', {
            environments: [
                { recipeId: 'go', pinnedVersion: 'go1.24.1' },
                { recipeId: 'Bun', customPath: '/opt/bun', enabled: true },
            ],
            customRecipes: [{ recipeId: 'my-tool', recipe: RECIPE }],
        }),
        replace('소수와 빈 값', {
            environments: [],
            customRecipes: [{ recipeId: 'numbers', recipe: { whole: 1, half: 0.5, large: 1e21, none: null, list: [] } }],
        }),
        replace('겹치는 id', { environments: [{ recipeId: 'go' }, { recipeId: 'go' }], customRecipes: [] }),
        replace('틀린 값', { environments: [{ recipeId: 'go', enabled: null }], customRecipes: [] }),
        replace('빠진 목록', { environments: [] }),
        read('바꾼 프로필', { actor: 'owner' }),
        { name: '없는 주소', request: { path: '/api/nothing' } },
    ],
}
