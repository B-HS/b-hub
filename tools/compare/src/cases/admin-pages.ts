import { openPage, submitForm } from '../page-requests'
import type { CompareCase, CompareSuite, Normalizer } from '../types'

const open = (path: string, extra: Partial<CompareCase> = {}) => openPage(`열기 ${path}`, `/admin${path}`, 'admin', extra)
const submit = (path: string, fields: Record<string, string> = {}, extra: Partial<CompareCase> = {}) =>
    submitForm(`보내기 ${path} ${JSON.stringify(fields)}`, `/admin${path}`, fields, 'admin', extra)

const KNOWN_ROLES = { status: 303, reason: '모르는 역할은 저장하지 않고 알린다' }
const NUMERIC_ID = { status: 400, reason: '숫자가 아닌 ID 는 400 으로 통일' }

/** The original only knows two roles. */
const MORE_ROLES: Normalizer[] = [
    { pattern: /<select[^>]*name="role"[\s\S]*?<\/select>/g, label: 'roles' },
    { pattern: /<form[^>]*\/role"[\s\S]*?<\/form>/g, label: 'roles' },
]

const IDENTITY = [
    open(''),
    open('/users'),
    open('/users?q=compare&role=user&banned=n&size=5'),
    open('/users?role=admin'),
    open('/users?banned=y&page=9'),
    open('/users?q=nobody'),
    open('/users?flash=ok'),
    open('/users?flash=err&code=validation'),
    open('/users?flash=err&code=what'),
    open('/users/compare-user-normal'),
    open('/users/compare-user-banned'),
    open('/users/compare-user-admin?flash=ok'),
    open('/users/nobody'),
    submit('/users/compare-user-other/role', { role: 'admin' }),
    submit('/users/nobody/role', { role: 'whatever', returnTo: '/admin/users' }, { intended: KNOWN_ROLES }),
    submit('/users/compare-user-other/role', { role: 'user', returnTo: 'https://evil.test' }),
    submit('/users/compare-user-released/ban', { action: 'ban', reason: ' 이유 ', expires: '2036-01-01' }),
    submit('/users/compare-user-released/ban', { action: 'ban', expires: 'someday' }),
    submit('/users/compare-user-released/ban', { action: 'unban', reason: '남는 이유' }),
    submit('/users/compare-user-other/quota', { bytes: '1000' }),
    submit('/users/compare-user-other/quota', { bytes: '-1' }),
    submit('/users/compare-user-other/sessions/compare-session-other/revoke', { returnTo: '/admin/users/compare-user-other' }),
    submit('/users/compare-user-banned/sessions/revoke-all'),
    open('/sessions'),
    open('/sessions?q=normal&size=5&page=1'),
    submit('/sessions/compare-session-expired/revoke', { returnTo: '/admin/sessions?page=1&size=20' }),
    submit('/sessions/user/compare-user-normal/revoke-all'),
    open('/api/tokens'),
    open('/api/tokens?q=admin'),
    submit('/api/tokens/1/revoke', { returnTo: '/admin/api/tokens?page=1' }),
    submit('/api/tokens/abc/revoke', {}, { intended: NUMERIC_ID }),
    open('/api/logs'),
    open('/api/logs?path=mail&status=500&from=2026-01-01&to=2026-12-31'),
]
const OBSERVABILITY = [
    open('/logs'),
    open('/logs?severity=40&service=b-hub-mail'),
    open('/logs?unresolved=y&from=2036-01-01&size=5'),
    open('/logs?unresolved=n&from=2036-01-01&to=2036-01-03&size=5&page=2&flash=ok'),
    submit('/logs/1/resolve', { returnTo: '/admin/logs?page=1' }),
    submit('/logs/999/resolve'),
    open('/metrics/tokens'),
    submit('/metrics/tokens', { alias: ' 새 토큰 ', scope: 'admin', expiresInDays: '7', dailyLimit: '10' }),
    submit('/metrics/tokens', { alias: '  ' }),
    openPage('토큰 보여 주기', '/admin/metrics/tokens', 'admin', {
        request: { path: '/admin/metrics/tokens', actor: 'admin', headers: { cookie: 'hub_reveal=secret%20value; admin_theme=dark' } },
    }),
    submit('/metrics/tokens', { alias: '무기한', scope: 'x', expiresInDays: '', dailyLimit: '0' }),
    submit('/metrics/tokens/1/revoke'),
]

export const adminPagesSuite: CompareSuite = {
    name: 'admin-pages',
    mongo: {},
    cases: [...OBSERVABILITY, ...IDENTITY].map((page) => ({ ...page, normalize: [...(page.normalize ?? []), ...MORE_ROLES] })),
}
