import { CRON_SECRET } from '../config'
import { JOB_STATEMENTS, type CompareCase, type CompareSuite } from '../types'

const GENERIC_BODY_LIMIT = { status: 413, reason: '본문 크기 초과는 공통 코드 PAYLOAD_TOO_LARGE' }
const GUARD_FIRST = { status: 401, reason: '가드가 입력 검증보다 먼저' }
/** The new hub keeps requests to the API as well, so it also deletes the old ones. */
const PURGES_REQUESTS = {
    additions: ['body.data.requestLogDeleted'],
    extraStatements: { count: 1 + JOB_STATEMENTS.count, reason: `오래된 요청 기록도 지운다. ${JOB_STATEMENTS.reason}` },
}
const event = { service: 'firmware', errorCode: 'BOOT' }
const device = { 'x-device-key': 'device-key-named', 'x-forwarded-for': '203.0.113.7' }

const createIngestCase = (name: string, json: unknown, headers: Record<string, string> = device): CompareCase => ({
    name: `수집 ${name}`,
    request: { method: 'POST', path: '/api/logs', json, headers },
})

export const logsSuite: CompareSuite = {
    name: 'logs',
    cases: [
        createIngestCase('최소 항목', event),
        createIngestCase('모든 항목', {
            ...event,
            errorDescription: '설명',
            severity: 'ERROR',
            category: 'c',
            deviceId: '무시되는 값',
            firmwareVersion: '1.0',
            source: 'boot',
            correlationId: 'corr',
            sessionId: 'sess',
            retryCount: 3,
            occurredAt: '2026-01-01T09:00:00+09:00',
            details: { heap: 1024, nested: { a: [1, 'b', null] } },
        }),
        createIngestCase('숫자 심각도와 밀리초 시각', { ...event, severity: 45, occurredAt: 1767225600123 }),
        createIngestCase('이름 없는 기기', event, { 'x-device-key': 'device-key-anonymous' }),
        createIngestCase('키 없음', event, {}),
        createIngestCase('잘못된 키', event, { 'x-device-key': 'nope' }),
        createIngestCase('폐기된 키', event, { 'x-device-key': 'device-key-revoked' }),
        createIngestCase('한도를 넘긴 키', event, { 'x-device-key': 'device-key-exhausted' }),
        createIngestCase('심각도 범위 밖', { ...event, severity: 101 }),
        createIngestCase('모르는 심각도', { ...event, severity: 'LOUD' }),
        createIngestCase('서비스 누락', { errorCode: 'BOOT' }),
        createIngestCase('긴 코드', { ...event, errorCode: 'x'.repeat(65) }),
        createIngestCase('details 가 배열', { ...event, details: [1] }),
        { ...createIngestCase('1MB 초과', { ...event, details: { big: 'x'.repeat(1024 * 1024) } }), intended: GENERIC_BODY_LIMIT },
        {
            name: '묶음 수집',
            request: { method: 'POST', path: '/api/logs/batch', json: { events: [event, { ...event, severity: 'WARN' }] }, headers: device },
        },
        { name: '빈 묶음', request: { method: 'POST', path: '/api/logs/batch', json: { events: [] }, headers: device } },
        {
            name: '51건 묶음',
            request: { method: 'POST', path: '/api/logs/batch', json: { events: Array.from({ length: 51 }, () => event) }, headers: device },
        },
        { name: '묶음 안의 잘못된 항목', request: { method: 'POST', path: '/api/logs/batch', json: { events: [event, {}] }, headers: device } },
        { name: '목록 비로그인', request: { path: '/api/logs' } },
        { name: '목록 비로그인과 잘못된 조건', request: { path: '/api/logs?limit=0' }, intended: GUARD_FIRST },
        { name: '목록 일반 사용자', request: { path: '/api/logs', actor: 'user' } },
        ...[
            'limit=3',
            'limit=2&offset=2',
            'service=firmware&limit=2',
            'severityGte=40&to=2036-01-04T12:00:00Z&from=2036-01-01&limit=5',
            'deviceId=esp32-1&unresolved=true&limit=1',
            'unresolved=false&errorCode=WIFI',
            'correlationId=corr-seed&category=sensor',
            'service=&limit=1',
            'limit=501',
            'unresolved=maybe',
            'from=yesterday',
        ].map((query) => ({ name: `목록 ${query}`, request: { path: `/api/logs?${query}`, actor: 'admin' as const } })),
        {
            name: '해결 처리',
            request: { method: 'PATCH', path: '/api/logs/1/resolve', json: { resolvedAt: '2026-01-03T00:00:00Z' }, actor: 'admin' },
        },
        { name: '시각 없이 해결 처리', request: { method: 'PATCH', path: '/api/logs/3/resolve', json: {}, actor: 'admin' } },
        { name: '없는 로그 해결 처리', request: { method: 'PATCH', path: '/api/logs/99999/resolve', json: {}, actor: 'admin' } },
        { name: '숫자가 아닌 로그 id', request: { method: 'PATCH', path: '/api/logs/abc/resolve', json: {}, actor: 'admin' } },
        { name: '기기 키 목록', request: { path: '/api/logs/device-keys', actor: 'admin' } },
        { name: '기기 키 목록 일반 사용자', request: { path: '/api/logs/device-keys', actor: 'user' } },
        {
            name: '기기 키 발급',
            request: { method: 'POST', path: '/api/logs/device-keys', json: { deviceId: 'esp32-9', label: '새 기기' }, actor: 'admin' },
            normalize: [{ pattern: /[0-9a-f]{64}/g, label: 'token' }],
        },
        { name: '기기 키 폐기', request: { method: 'DELETE', path: '/api/logs/device-keys/1', actor: 'admin' } },
        { name: '숫자가 아닌 기기 키', request: { method: 'DELETE', path: '/api/logs/device-keys/abc', actor: 'admin' } },
        { name: '정리 비로그인', request: { method: 'POST', path: '/api/logs/purge' } },
        { name: '정리 관리자', request: { method: 'POST', path: '/api/logs/purge', actor: 'admin' } },
        { name: '예약 정리 시크릿 없음', request: { path: '/api/logs/purge' } },
        { name: '예약 정리 틀린 시크릿', request: { path: '/api/logs/purge', headers: { authorization: 'Bearer nope' } } },
        { name: '예약 정리', request: { path: '/api/logs/purge', headers: { authorization: `Bearer ${CRON_SECRET}` } }, ...PURGES_REQUESTS },
        { name: '다른 헤더로 예약 정리', request: { path: '/api/logs/purge', headers: { 'x-cron-secret': CRON_SECRET } }, ...PURGES_REQUESTS },
    ],
}
