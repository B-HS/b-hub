import type { HubEndpoint } from './types'

/** Endpoints of mail. */
export const MAIL_ENDPOINTS: HubEndpoint[] = [
    { method: 'GET', path: '/api/mail/providers', access: 'login', foreign: 'none' },
    { method: 'POST', path: '/api/mail/accounts/test', access: 'login', foreign: 'none' },
    {
        method: 'PATCH',
        path: '/api/mail/accounts/:accountId/connection',
        access: 'login',
        foreign: { path: '/api/mail/accounts/7/connection', json: { credentials: { password: 'new' }, imapPort: 993 } },
    },
    { method: 'GET', path: '/api/mail/sync/logs', access: 'login', foreign: { path: '/api/mail/sync/logs?accountId=7' } },
    { method: 'GET', path: '/api/mail/uploads', access: 'login', foreign: { path: '/api/mail/uploads', status: 200 } },

    { method: 'GET', path: '/api/mail/admin/accounts', access: ['admin'] },
    { method: 'GET', path: '/api/mail/admin/accounts/:id', access: ['admin'] },
    { method: 'PATCH', path: '/api/mail/admin/accounts/:id', access: ['admin'] },
    { method: 'POST', path: '/api/mail/admin/accounts/:id/sync', access: ['admin'] },
    { method: 'GET', path: '/api/mail/admin/sync-logs', access: ['admin'] },
    { method: 'GET', path: '/api/mail/admin/sync-sessions', access: ['admin'] },
    { method: 'GET', path: '/api/mail/admin/uploads', access: ['admin'] },
    { method: 'GET', path: '/api/mail/admin/uploads/summary', access: ['admin'] },
    { method: 'DELETE', path: '/api/mail/admin/uploads/:id', access: ['admin'] },
]
