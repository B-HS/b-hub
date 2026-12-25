import type { CompareCase, CompareSuite } from '../types'

const GUARD_FIRST = { status: 401, reason: '가드가 본문 검증보다 먼저' }
const JSON_HEADERS = { 'content-type': 'application/json' }
const MAX_NAME_LENGTH = 255
const LOOKS_FIRST = { count: 1, reason: '같은 이름이 있는지 먼저 찾는다' }
const TRIMS_NAMES = { status: 200, reason: '이름의 앞뒤 공백을 지운다' }
const REFUSES_SPACES = { status: 400, reason: '공백만 있는 이름은 빈 이름이다' }

const createWriteCases = (path: string, field: string): CompareCase[] => [
    { name: `${field} 비로그인`, request: { method: 'POST', path, json: { [field]: '새 항목' } } },
    { name: `${field} 비로그인 잘못된 본문`, request: { method: 'POST', path, json: { [field]: 1 } }, intended: GUARD_FIRST },
    { name: `${field} 만료된 세션`, request: { method: 'POST', path, json: { [field]: '새 항목' }, actor: 'expired' } },
    { name: `${field} 일반 사용자`, request: { method: 'POST', path, json: { [field]: '새 항목' }, actor: 'user' } },
    { name: `${field} 잘못된 타입`, request: { method: 'POST', path, json: { [field]: 1 }, actor: 'admin' } },
    { name: `${field} 필드 누락`, request: { method: 'POST', path, json: {}, actor: 'admin' } },
    { name: `${field} 빈 문자열`, request: { method: 'POST', path, json: { [field]: '' }, actor: 'admin' } },
    {
        name: `${field} 최대 길이`,
        request: { method: 'POST', path, json: { [field]: '가'.repeat(MAX_NAME_LENGTH) }, actor: 'admin' },
        extraStatements: LOOKS_FIRST,
    },
    { name: `${field} 최대 길이 초과`, request: { method: 'POST', path, json: { [field]: '가'.repeat(MAX_NAME_LENGTH + 1) }, actor: 'admin' } },
    { name: `${field} 배열 본문`, request: { method: 'POST', path, json: ['새 항목'], actor: 'admin' } },
    { name: `${field} null 본문`, request: { method: 'POST', path, json: null, actor: 'admin' } },
    { name: `${field} 깨진 JSON`, request: { method: 'POST', path, body: '{bad', headers: JSON_HEADERS, actor: 'admin' } },
    { name: `${field} 빈 본문`, request: { method: 'POST', path, body: '', headers: JSON_HEADERS, actor: 'admin' } },
    {
        name: `${field} JSON 이 아닌 본문`,
        request: { method: 'POST', path, body: `${field}=a`, headers: { 'content-type': 'text/plain' }, actor: 'admin' },
    },
    {
        name: `${field} 관리자 생성과 알 수 없는 키`,
        request: { method: 'POST', path, json: { [field]: '새 "항목" <1>', extra: 1 }, actor: 'admin' },
        extraStatements: LOOKS_FIRST,
    },
]

/** The original keeps the spaces, so these come after the lists. */
const createSpaceCases = (path: string, field: string): CompareCase[] => [
    { name: `${field} 앞뒤 공백`, request: { method: 'POST', path, json: { [field]: ' 공백 ' }, actor: 'admin' }, intended: TRIMS_NAMES },
    { name: `${field} 공백만`, request: { method: 'POST', path, json: { [field]: '  ' }, actor: 'admin' }, intended: REFUSES_SPACES },
]

export const blogTaxonomySuite: CompareSuite = {
    name: 'blog-taxonomy',
    cases: [
        { name: '카테고리 목록', request: { path: '/api/blog/categories' } },
        { name: '태그 목록 비로그인', request: { path: '/api/blog/tags' } },
        { name: '태그 목록 일반 사용자', request: { path: '/api/blog/tags', actor: 'user' } },
        { name: '태그 목록 관리자', request: { path: '/api/blog/tags', actor: 'admin' } },
        { name: '만료 세션은 비로그인과 같음', request: { path: '/api/blog/tags', actor: 'expired' } },
        {
            name: '서명이 틀린 쿠키',
            request: { path: '/api/blog/tags', headers: { cookie: '__Secure-better-auth.session_token=compare-session-token-admin-0001.bad' } },
        },
        ...createWriteCases('/api/blog/categories', 'category'),
        ...createWriteCases('/api/blog/tags', 'tag'),
        { name: '생성 뒤 카테고리 목록', request: { path: '/api/blog/categories' } },
        { name: '생성 뒤 태그 목록', request: { path: '/api/blog/tags', actor: 'admin' } },
        ...createSpaceCases('/api/blog/categories', 'category'),
        ...createSpaceCases('/api/blog/tags', 'tag'),
    ],
}
