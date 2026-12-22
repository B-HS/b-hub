import type { CompareSuite } from '../types'

const ALLOWED_ORIGIN = 'https://blog.gumyo.net'
const DENIED_ORIGIN = 'https://evil.example'

export const httpSuite: CompareSuite = {
    name: 'http',
    cases: [
        { name: '상태 확인', request: { path: '/api/health' } },
        { name: '상태 확인 HEAD', request: { method: 'HEAD', path: '/api/health' } },
        { name: '없는 API 경로', request: { path: '/api/nope' } },
        { name: '없는 최상위 경로', request: { path: '/nope' } },
        { name: '/api 자체', request: { path: '/api' } },
        { name: '끝에 슬래시가 붙은 경로', request: { path: '/api/health/' } },
        { name: '중복 슬래시', request: { path: '/api//health' } },
        {
            name: '허용되지 않은 메서드',
            request: { method: 'DELETE', path: '/api/health' },
            intended: { status: 405, reason: '경로는 있고 메서드만 다르면 405' },
        },
        { name: '쿼리가 붙은 경로', request: { path: '/api/health?x=1&y=%ED%95%9C' } },
        { name: '문서 경로', request: { path: '/docs' }, intended: { status: 404, reason: '원본 의도대로 운영에서 비공개' } },
        { name: 'swagger 경로', request: { path: '/swagger' }, intended: { status: 404, reason: '원본 의도대로 운영에서 비공개' } },
        { name: '허용된 Origin', request: { path: '/api/health', headers: { origin: ALLOWED_ORIGIN } } },
        { name: '루트 도메인 Origin', request: { path: '/api/health', headers: { origin: 'https://hyns.dev' } } },
        { name: '접미사만 비슷한 Origin', request: { path: '/api/health', headers: { origin: 'https://evilgumyo.net' } } },
        {
            name: '운영의 localhost Origin',
            request: { path: '/api/health', headers: { origin: 'http://localhost:3000' } },
            intended: { status: 200, reason: '원본 의도대로 운영에서 localhost 를 허용하지 않음' },
        },
        { name: '거부된 Origin', request: { path: '/api/health', headers: { origin: DENIED_ORIGIN } } },
        { name: 'URL 이 아닌 Origin', request: { path: '/api/health', headers: { origin: 'null' } } },
        { name: 'http 와 포트가 있는 Origin', request: { path: '/api/health', headers: { origin: 'http://a.b.gumyo.net:8080' } } },
        { name: '404 에도 CORS 헤더', request: { path: '/api/nope', headers: { origin: ALLOWED_ORIGIN } } },
        { name: 'API 밖 경로에는 CORS 없음', request: { path: '/nope', headers: { origin: ALLOWED_ORIGIN } } },
        {
            name: '허용된 preflight',
            request: {
                method: 'OPTIONS',
                path: '/api/blog/categories',
                headers: {
                    origin: ALLOWED_ORIGIN,
                    'access-control-request-method': 'POST',
                    'access-control-request-headers': 'content-type, x-api-token',
                },
            },
        },
        {
            name: '거부된 preflight',
            request: { method: 'OPTIONS', path: '/api/blog/categories', headers: { origin: DENIED_ORIGIN, 'access-control-request-method': 'POST' } },
        },
        { name: '없는 경로 preflight', request: { method: 'OPTIONS', path: '/api/nope', headers: { origin: ALLOWED_ORIGIN } } },
        { name: 'API 밖 OPTIONS', request: { method: 'OPTIONS', path: '/nope', headers: { origin: ALLOWED_ORIGIN } } },
        { name: '화면 경로 아래 없는 경로', request: { path: '/admin-nope' } },
        { name: 'CSP 제외 경로 아래 없는 경로', request: { path: '/api/spotify/playing' } },
        {
            name: '전달 헤더가 있는 404 로그',
            request: { path: '/api/blog/nope', headers: { 'x-forwarded-for': '203.0.113.9, 10.0.0.1', 'x-correlation-id': 'corr-1' } },
        },
        { name: 'x-real-ip 만 있는 404 로그', request: { path: '/api/mail/nope', headers: { 'x-real-ip': '203.0.113.10' } } },
        { name: 'logs 경로는 자기 자신을 기록하지 않음', request: { path: '/api/logs/nope' } },
        {
            name: '일정 구독 토큰이 든 경로 가리기',
            request: { method: 'POST', path: '/api/calendar/secret-token-value' },
            intended: { status: 405, reason: '읽기만 되는 주소' },
        },
    ],
}
