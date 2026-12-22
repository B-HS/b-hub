import type { CompareSuite } from '../types'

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
        ...['/api/blog/categories', '/api/blog/tags'].flatMap((path) => {
            const field = path.endsWith('tags') ? 'tag' : 'category'
            return [
                { name: `${field} 비로그인 정상 본문`, request: { method: 'POST', path, json: { [field]: '새 항목' } } },
                { name: `${field} 비로그인 잘못된 타입`, request: { method: 'POST', path, json: { [field]: 123 } } },
                { name: `${field} 빈 객체`, request: { method: 'POST', path, json: {}, actor: 'admin' as const } },
                { name: `${field} 빈 문자열`, request: { method: 'POST', path, json: { [field]: '' }, actor: 'admin' as const } },
                { name: `${field} 너무 긴 값`, request: { method: 'POST', path, json: { [field]: '가'.repeat(300) }, actor: 'admin' as const } },
                { name: `${field} 배열 본문`, request: { method: 'POST', path, json: [1], actor: 'admin' as const } },
                { name: `${field} null 본문`, request: { method: 'POST', path, json: null, actor: 'admin' as const } },
                {
                    name: `${field} 알 수 없는 키`,
                    request: { method: 'POST', path, json: { [field]: 1, extra: { a: [1.5, 1e21, '한'] } }, actor: 'admin' as const },
                },
                { name: `${field} 깨진 JSON`, request: { method: 'POST', path, body: '{bad', headers: { 'content-type': 'application/json' } } },
                { name: `${field} 빈 본문`, request: { method: 'POST', path, body: '', headers: { 'content-type': 'application/json' } } },
                { name: `${field} JSON 아닌 content-type`, request: { method: 'POST', path, body: '{}', headers: { 'content-type': 'text/plain' } } },
                {
                    name: `${field} charset 이 붙은 JSON`,
                    request: { method: 'POST', path, body: '{"a":1}', headers: { 'content-type': 'application/json; charset=utf-8' } },
                },
                { name: `${field} 일반 사용자`, request: { method: 'POST', path, json: { [field]: '새 항목' }, actor: 'user' as const } },
                { name: `${field} 관리자 생성`, request: { method: 'POST', path, json: { [field]: '새 "항목" <1>' }, actor: 'admin' as const } },
            ]
        }),
        { name: '생성 뒤 카테고리 목록', request: { path: '/api/blog/categories' } },
        { name: '생성 뒤 태그 목록', request: { path: '/api/blog/tags', actor: 'admin' } },
    ],
}
