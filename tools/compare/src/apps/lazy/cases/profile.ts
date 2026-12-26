import type { CompareCase, CompareSuite, RequestSpec } from '../../../types'
import { OWNER, createToken } from '../visitors'

const PATH = '/api/profile'
const RECIPE = { id: 'my-tool', displayName: '내 도구', category: 'custom' }
const NAMES = ['b', 'B', 'a ', 'a', 'A', 'a-b', 'a_b', 'a.b', 'ab', 'á', '10', '9', '가']

const read = (name: string, request: Omit<RequestSpec<string>, 'path'> = {}): CompareCase<string> => ({ name, request: { path: PATH, ...request } })
const replace = (name: string, json: unknown, actor = 'owner'): CompareCase<string> => ({ name, request: { path: PATH, method: 'PUT', actor, json } })
const readWith = (name: string, token: string) => read(name, { headers: { authorization: `Bearer ${token}` } })
const open = (name: string, path: string, method = 'GET'): CompareCase<string> => ({ name, request: { path, method } })

export const profileSuite: CompareSuite<string> = {
    name: 'profile',
    cases: [
        open('상태', '/api/health'),
        open('카탈로그', '/api/catalog'),
        read('비로그인'),
        read('비로그인으로 바꾸기', { method: 'PUT', json: { environments: [], customRecipes: [] } }),
        read('비로그인의 깨진 본문', { method: 'PUT', body: '{bad' }),
        readWith('다른 키로 서명한 토큰', createToken(OWNER, { secret: 'another' })),
        readWith('끝난 토큰', createToken(OWNER, { expiresAt: 1 })),
        readWith('토큰이 아닌 글자', 'a.b.c'),
        read('소문자 bearer', { headers: { authorization: `bearer ${createToken(OWNER)}` } }),
        read('프로필', { actor: 'owner' }),
        read('저장한 것이 없는 사용자', { actor: 'newcomer' }),
        replace('키의 순서만 바꾸기', {
            environments: [
                { recipeId: 'go', pinnedVersion: 'go1.24.1' },
                { recipeId: 'Bun', customPath: '/opt/bun', enabled: true },
            ],
            customRecipes: [{ recipeId: 'my-tool', recipe: RECIPE }],
        }),
        replace('다른 사용자가 저장하기', { environments: [{ recipeId: 'go', pinnedVersion: 'other' }], customRecipes: [] }, 'newcomer'),
        read('다른 사용자가 저장한 뒤의 프로필', { actor: 'owner' }),
        replace('소수와 빈 값', {
            environments: [],
            customRecipes: [
                { recipeId: 'numbers', recipe: { whole: 1, half: 0.5, large: 1e21, none: null, list: [], '10': 1, '9': { b: 1, a: 2 } } },
            ],
        }),
        replace('비슷한 이름', {
            environments: NAMES.map((recipeId) => ({ recipeId })),
            customRecipes: NAMES.map((recipeId) => ({ recipeId, recipe: { id: recipeId } })),
        }),
        replace('겹치는 id', { environments: [{ recipeId: 'go' }, { recipeId: 'go' }], customRecipes: [] }),
        replace('틀린 값', { environments: [{ recipeId: 'go', enabled: null }], customRecipes: [] }),
        replace('빠진 목록', { environments: [] }),
        replace('배열로 보낸 행', { environments: [['go']], customRecipes: [] }),
        read('깨진 본문', { method: 'PUT', actor: 'owner', body: '{bad' }),
        read('빈 본문', { method: 'PUT', actor: 'owner' }),
        read('형식을 적지 않은 본문', { method: 'PUT', actor: 'owner', body: '{"environments":[{"recipeId":"go"}],"customRecipes":[]}' }),
        read('바꾼 프로필', { actor: 'owner' }),
        replace('모두 지우기', { environments: [], customRecipes: [] }),
        open('없는 주소', '/api/nothing'),
        open('끝에 빗금', '/api/profile/'),
        open('틀린 방식', '/api/profile', 'DELETE'),
        open('틀린 방식의 상태', '/api/health', 'POST'),
    ],
}
