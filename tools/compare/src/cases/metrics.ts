import { CRON_SECRET } from '../config'
import { JOB_STATEMENTS, type CompareCase, type CompareSuite } from '../types'

const ADMIN = { authorization: 'Bearer metrics-admin' }
const CLIENT = { authorization: 'Bearer metrics-client' }
const OPEN_TO_ROLES = { status: 200, reason: '로그인한 관리자는 토큰 없이 쓴다' }
const GENERIC_BODY_LIMIT = { status: 413, reason: '본문 크기 초과는 공통 코드 PAYLOAD_TOO_LARGE' }

const createLog = (receivedAt: string, payload: Record<string, unknown>, tokenId = 2) => ({
    tokenId,
    tokenAlias: '맥',
    deviceId: 'mac-1',
    hostname: 'mac',
    os: 'macos',
    arch: null,
    agentVersion: '1.0',
    payload,
    receivedAt: new Date(receivedAt),
})
const createDevice = (deviceId: string, lastSeenAt: string, intervalSec: number | null) => ({
    deviceId,
    tokenId: 2,
    tokenAlias: '맥',
    hostname: 'mac',
    os: null,
    arch: null,
    agentVersion: null,
    intervalSec,
    firstSeenAt: new Date('2026-01-01T00:00:00Z'),
    lastSeenAt: new Date(lastSeenAt),
})

const report = { deviceId: 'mac-1', payload: { cpu: { usage: 12.5, cores: [{ load: 1 }, { load: 2.5 }] }, count: 3 } }
const read = (path: string, headers: Record<string, string> = ADMIN): CompareCase => ({
    name: path,
    request: { path: `/api/metrics${path}`, headers },
})
const send = (name: string, json: unknown, headers: Record<string, string> = CLIENT, path = '/ingest'): CompareCase => ({
    name,
    request: { method: 'POST', path: `/api/metrics${path}`, json, headers },
})

export const metricsSuite: CompareSuite = {
    name: 'metrics',
    mongo: {
        metrics_logs: [
            createLog('2026-01-01T01:00:00Z', { cpu: { usage: 1 }, disks: { 0: { used: 5 } } }),
            createLog('2026-01-01T02:00:00Z', { cpu: { usage: 2.5 } }),
            createLog('2026-01-02T00:00:00Z', { cpu: { usage: 'x' } }),
            createLog('2036-01-01T00:00:00Z', { cpu: { usage: 3 }, disks: [{ used: 7 }] }),
            createLog('2036-01-02T00:00:00Z', { cpu: { usage: 4 } }, 5),
        ],
        metrics_devices: [createDevice('mac-1', '2026-01-02T00:00:00Z', 60), createDevice('mac-2', '2036-01-02T00:00:00Z', null)],
    },
    cases: [
        read('/devices'),
        read('/logs'),
        read('/logs?limit=2&offset=1'),
        read('/logs?tokenId=5'),
        read('/logs?deviceId=mac-1&from=2026-01-01T01:30:00Z&to=2026-01-03'),
        read('/logs?limit=201'),
        read('/series?deviceId=mac-1&field=cpu.usage'),
        read('/series?deviceId=mac-1&field=cpu.usage&limit=2&to=2036-01-01T12:00:00Z'),
        read('/series?deviceId=mac-1&field=disks.0.used'),
        read('/series?deviceId=mac-1&field=nothing'),
        read('/series?deviceId=unknown&field=cpu.usage'),
        read('/series?deviceId=mac-1&field=$where'),
        read('/series?deviceId=mac-1'),
        read('/tokens'),
        { ...read('/devices', CLIENT), name: '수집 토큰으로 조회' },
        { ...read('/devices', {}), name: '토큰 없음' },
        { name: '토큰 없이 로그인한 관리자', request: { path: '/api/metrics/tokens', actor: 'admin' }, intended: OPEN_TO_ROLES },
        { name: '토큰 없이 로그인한 사용자', request: { path: '/api/metrics/tokens', actor: 'user' }, intended: { ...OPEN_TO_ROLES, status: 403 } },
        { ...read('/devices', { authorization: 'Bearer nope' }), name: '잘못된 토큰' },
        { ...read('/devices', { authorization: 'Bearer metrics-revoked' }), name: '폐기된 토큰' },
        { ...read('/devices', { 'x-metrics-token': 'metrics-expired' }), name: '만료된 토큰' },
        { ...read('/devices', { 'x-metrics-token': 'metrics-admin' }), name: '다른 헤더의 토큰' },
        send('수집', report),
        send('자세한 수집', { ...report, hostname: 'new-host', os: 'linux', arch: 'arm64', agentVersion: '2.0', intervalSec: 600 }),
        send('새 기기 수집', { ...report, deviceId: 'mac-9' }),
        send('관리 토큰으로 수집', report, ADMIN),
        send('한도를 넘긴 토큰', report, { authorization: 'Bearer metrics-exhausted' }),
        send('payload 누락', { deviceId: 'mac-1' }),
        send('payload 가 배열', { deviceId: 'mac-1', payload: [1] }),
        send('큰 payload', { deviceId: 'mac-1', payload: { big: 'x'.repeat(65536) } }),
        { ...send('128KB 를 넘긴 본문', { deviceId: 'mac-1', payload: { big: 'x'.repeat(130 * 1024) } }), intended: GENERIC_BODY_LIMIT },
        send('간격 범위 밖', { ...report, intervalSec: 0 }),
        send('묶음 수집', { events: [report, { ...report, deviceId: 'mac-3' }, { ...report, hostname: 'last' }] }, CLIENT, '/ingest/batch'),
        send('빈 묶음', { events: [] }, CLIENT, '/ingest/batch'),
        send('51건 묶음', { events: Array.from({ length: 51 }, () => report) }, CLIENT, '/ingest/batch'),
        {
            ...send('토큰 발급', { alias: '새 토큰', scope: 'admin', dailyLimit: 10 }, ADMIN, '/tokens'),
            normalize: [{ pattern: /[0-9a-f]{64}/g, label: 'token' }],
        },
        { ...send('기본값 토큰 발급', { alias: '기본' }, ADMIN, '/tokens'), normalize: [{ pattern: /[0-9a-f]{64}/g, label: 'token' }] },
        send('별칭 없는 발급', {}, ADMIN, '/tokens'),
        send('모르는 범위', { alias: 'a', scope: 'root' }, ADMIN, '/tokens'),
        { name: '토큰 폐기', request: { method: 'DELETE', path: '/api/metrics/tokens/2', headers: ADMIN } },
        { name: '없는 토큰 폐기', request: { method: 'DELETE', path: '/api/metrics/tokens/999', headers: ADMIN } },
        { name: '보관 시크릿 없음', request: { path: '/api/metrics/archive' } },
        {
            name: '보관',
            request: { path: '/api/metrics/archive', headers: { authorization: `Bearer ${CRON_SECRET}` } },
            extraStatements: JOB_STATEMENTS,
        },
        {
            name: '보관할 것이 없음',
            request: { method: 'POST', path: '/api/metrics/archive', headers: { authorization: `Bearer ${CRON_SECRET}` } },
            extraStatements: JOB_STATEMENTS,
        },
    ],
}
