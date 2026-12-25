import { openPage, submitForm } from '../page-requests'
import type { CompareCase, CompareSuite } from '../types'
import { DELETES_CONTENTS, MAIL_UPSTREAM, MAILBOX, VOLATILE_MAIL } from './mail'

const open = (path: string, extra: Partial<CompareCase> = {}, actor: 'user' | 'other' = 'user') => {
    const page = openPage(`열기 ${path} ${actor}`, `/manage/mail${path}`, actor, extra)
    return { ...page, normalize: [...(page.normalize ?? []), ...VOLATILE_MAIL] }
}
const submit = (path: string, fields: Record<string, string> = {}, extra: Partial<CompareCase> = {}) => {
    const form = submitForm(`보내기 ${path} ${JSON.stringify(fields).slice(0, 120)}`, `/manage/mail${path}`, fields, 'user', extra)
    return { ...form, normalize: [...(form.normalize ?? []), ...VOLATILE_MAIL] }
}

const SERVER = { provider: 'imap', email: 'new@mail.test', username: 'new', password: 'secret', smtpHost: 'smtp.example.test' }

/** The page shows the whole status, which tells more than before. */
const KEPT_SESSION = { status: 200, reason: '조회만으로 이어받을 위치를 버리지 않음' }

const ACCOUNTS = [
    open('/accounts'),
    open('/accounts', {}, 'other'),
    submit('/accounts', { ...SERVER, imapHost: 'imap.example.test', imapPort: '993', smtpPort: '465', imapTls: 'true', smtpTls: 'true' }),
    submit('/accounts', { ...SERVER, email: 'not an address' }),
    submit('/accounts', { ...SERVER, imapPort: '0' }),
    submit('/accounts', { ...SERVER, provider: 'nothing' }),
    submit('/accounts/1/update', { displayName: '새 이름', isActive: 'true' }),
    submit('/accounts/3/update', { displayName: '' }),
    submit('/accounts/7/update', { displayName: '남의 계정' }),
    submit('/accounts/2/test'),
    submit('/accounts/6/test'),
    submit('/accounts/7/test'),
    submit('/accounts/3/delete', {}, { extraStatements: DELETES_CONTENTS }),
    submit('/accounts/7/delete'),
]
const MESSAGES = [
    open('/messages'),
    open('/messages', {}, 'other'),
    open('/messages?accountId=1&folderId=1&isRead=false&isStarred=false&size=5'),
    open('/messages?accountId=1&isRead=true'),
    open('/messages?accountId=7', { extraStatements: { count: 1, reason: '폴더가 없으면 계정이 누구 것인지 확인' } }),
    open('/messages?accountId=abc'),
    open('/messages?q=%ED%9A%8C%EC%9D%98&accountId=1'),
    open('/messages/1'),
    open('/messages/2'),
    open('/messages/5'),
    open('/messages/7'),
    open('/messages/999?flash=ok'),
    submit('/messages/mark-read', { messageId: '1', returnTo: '/manage/mail/messages/1' }),
    submit('/messages/mark-unread', { messageId: '1' }),
    submit('/messages/star', { messageId: '1' }),
    submit('/messages/unstar', { messageId: '1' }),
    submit('/messages/star', { messageId: 'abc' }),
    submit('/messages/star', { messageId: '7' }),
    submit('/messages/mark-all-read', {}),
    submit('/messages/mark-all-read', { accountId: '1', folderId: '' }),
    submit('/messages/move', { messageId: '1', targetFolderId: '' }),
    submit('/messages/move', { messageId: '1', targetFolderId: '4' }),
    submit('/messages/send', { accountId: '1', to: 'a@example.test, b@example.test', cc: 'c@example.test', subject: '제목', bodyText: '본문' }),
    submit('/messages/send', { accountId: '1', to: '', subject: '제목' }),
    submit('/messages/send', { accountId: '7', to: 'a@example.test', subject: '제목', bodyText: '본문' }),
    submit('/messages/2/reply', { bodyText: '답장' }),
    submit('/messages/999/reply', { bodyText: '답장' }),
    submit('/messages/2/forward', { to: 'a@example.test', bodyHtml: '<p>전달</p>' }),
    submit('/messages/2/forward', { to: 'nobody' }),
    submit('/messages/delete', { messageId: '2' }),
    submit('/messages/uploads/delete', { uploadId: '1' }),
    submit('/messages/uploads/delete', { uploadId: '2' }),
    submit('/messages/uploads/delete', {}),
]
const SYNC = [
    open('/sync'),
    open('/sync?accountId=1&flash=ok', { intended: KEPT_SESSION }),
    open('/sync?accountId=7'),
    submit('/sync', {}),
    submit('/sync', { accountId: '7' }),
    submit('/sync', { accountId: '2' }),
    submit('/sync/historical', { accountId: '2', batchSize: '1' }),
    submit('/sync/historical', { accountId: '7' }),
]

export const manageMailSuite: CompareSuite = {
    name: 'manage-mail',
    mongo: {},
    upstream: MAIL_UPSTREAM,
    mailbox: MAILBOX,
    cases: [...ACCOUNTS, ...MESSAGES, ...SYNC],
}
