import { openPage, submitForm } from '../page-requests'
import type { CompareCase, CompareSuite } from '../types'

const open = (path: string, extra: Partial<CompareCase> = {}) => openPage(`열기 ${path}`, `/admin${path}`, 'admin', extra)
const submit = (path: string, fields: Record<string, string> = {}, extra: Partial<CompareCase> = {}) =>
    submitForm(`보내기 ${path} ${JSON.stringify(fields)}`, `/admin${path}`, fields, 'admin', extra)

const COLORS_OUTCOME = { status: 200, reason: '성공과 실패를 색으로 구분' }

const MAIL = [
    open('/mail/accounts'),
    open('/mail/accounts?q=example'),
    submit('/mail/accounts/2/toggle'),
    submit('/mail/accounts/2/toggle'),
    submit('/mail/accounts/999/toggle'),
    submit('/mail/accounts/999/sync'),
    open('/mail/accounts?flash=err&code=sync'),
    open('/mail/sync-logs', { intended: COLORS_OUTCOME }),
    open('/mail/sync-logs?accountId=1&status=completed'),
    open('/mail/sync-sessions'),
    open('/mail/sync-sessions?status=running'),
    open('/mail/messages'),
    open('/mail/messages?accountId=1&isRead=n&hasAttachments=n&size=5'),
    open('/mail/messages?folderId=1&isRead=y&hasAttachments=y&q=a'),
    open('/mail/uploads'),
    open('/mail/uploads?q=.png'),
    submit('/mail/uploads/1/delete'),
    submit('/mail/uploads/999/delete'),
]
const SPOTIFY = [
    open('/spotify/accounts'),
    open('/spotify/accounts?q=listener'),
    open('/spotify/keys?q=%EC%8A%A4'),
    submit('/spotify/keys/3/revoke'),
    submit('/spotify/keys/999/revoke'),
    open('/spotify/widget-tokens?size=100'),
    submit('/spotify/widget-tokens/3/toggle'),
    submit('/spotify/widget-tokens/3/toggle'),
]
const AI = [
    open('/ai/providers'),
    open('/ai/providers?q=admin&provider=codex&status=active'),
    open('/ai/providers?status=reauth_required&flash=ok'),
    submit('/ai/providers/5/status', { status: 'active', returnTo: '/admin/ai/providers?page=1&size=30' }),
    submit('/ai/providers/4/status', { status: 'whatever' }),
    submit('/ai/providers/6/delete'),
    submit('/ai/providers/999/delete'),
    open('/ai/sessions'),
    open('/ai/sessions?q=normal&provider=anthropic'),
    open('/ai/prompts'),
    open('/ai/prompts?q=%EA%B8%B0%EB%B3%B8&stage=system'),
    open('/ai/prompts?q=nothing'),
]
const RESUMES = [
    open('/resumes'),
    open('/resumes?q=%EC%9B%B9'),
    open('/resumes/1'),
    open('/resumes/2'),
    open('/resumes/4'),
    open('/resumes/999'),
    submit('/resumes/1/visibility', { returnTo: '/admin/resumes' }),
    submit('/resumes/3/delete'),
]
const CALENDAR = [
    open('/calendar/groups'),
    open('/calendar/events'),
    open('/calendar/events?q=%ED%9A%8C&userId=compare-user-normal&from=2026-01-01&to=2036-01-01&size=5'),
    open('/calendar/subscriptions'),
    submit('/calendar/subscriptions/compare-subscription-admin/revoke'),
    submit('/calendar/subscriptions/nothing/revoke'),
    open('/calendar/deleted'),
]
const DRIVE = [
    open('/drive/assets?status=preparing'),
    open('/drive/assets?tier=L3&userId=compare-user-admin'),
    open('/drive/assets?q=photo&tier=L1%2CL3&status=ready'),
    open('/drive/assets?userId=nobody'),
    open('/drive/folders'),
    open('/drive/lifecycle-logs'),
    open('/drive/lifecycle-logs?assetId=5'),
    submit('/drive/assets/1/delete'),
    submit('/drive/assets/5/delete'),
    submit('/drive/assets/999/delete'),
]

export const adminServicesSuite: CompareSuite = {
    name: 'admin-services',
    mongo: {},
    cases: [...MAIL, ...SPOTIFY, ...AI, ...RESUMES, ...CALENDAR, ...DRIVE],
}
