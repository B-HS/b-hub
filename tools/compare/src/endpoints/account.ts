import type { HubEndpoint, StaffRole } from './types'

const ADMIN: StaffRole[] = ['admin']
const OPERATORS: StaffRole[] = ['admin', 'operator']

/** Endpoints of users, sessions, tokens, logs, metrics and overviews. */
export const ACCOUNT_ENDPOINTS: HubEndpoint[] = [
    { method: 'GET', path: '/api/me/overview', access: 'login', foreign: { path: '/api/me/overview', status: 200 } },
    { method: 'DELETE', path: '/api/auth/token/:id', access: 'login', foreign: { path: '/api/auth/token/1' } },
    { method: 'GET', path: '/api/auth/token/permissions', access: 'login', foreign: 'none' },
    { method: 'POST', path: '/api/auth/app/start', access: 'login', foreign: 'none' },
    { method: 'POST', path: '/api/auth/app/exchange', access: 'public' },

    { method: 'GET', path: '/api/admin/dashboard', access: ['admin', 'editor', 'operator'] },
    { method: 'GET', path: '/api/admin/users', access: ADMIN },
    { method: 'GET', path: '/api/admin/users/:id', access: ADMIN },
    { method: 'PATCH', path: '/api/admin/users/:id', access: ADMIN },
    { method: 'GET', path: '/api/admin/sessions', access: ADMIN },
    { method: 'DELETE', path: '/api/admin/sessions/:id', access: ADMIN },
    { method: 'GET', path: '/api/admin/api-tokens', access: ADMIN },
    { method: 'DELETE', path: '/api/admin/api-tokens/:id', access: ADMIN },
    { method: 'GET', path: '/api/admin/api-limits', access: ADMIN },
    { method: 'PUT', path: '/api/admin/api-limits/default', access: ADMIN },
    { method: 'PUT', path: '/api/admin/api-limits/users/:id', access: ADMIN },
    { method: 'DELETE', path: '/api/admin/api-limits/users/:id', access: ADMIN },
    { method: 'GET', path: '/api/admin/requests', access: OPERATORS },

    { method: 'GET', path: '/api/logs/stats', access: OPERATORS },
    { method: 'POST', path: '/api/logs/resolve', access: OPERATORS },
    { method: 'GET', path: '/api/logs/:id', access: OPERATORS },
    { method: 'DELETE', path: '/api/logs/:id/resolve', access: OPERATORS },

    // The original has these as well, but only for tokens.
    { method: 'GET', path: '/api/metrics/tokens', access: OPERATORS },
    { method: 'POST', path: '/api/metrics/tokens', access: OPERATORS },
    { method: 'DELETE', path: '/api/metrics/tokens/:id', access: OPERATORS },
    { method: 'GET', path: '/api/metrics/devices', access: OPERATORS },
    { method: 'GET', path: '/api/metrics/logs', access: OPERATORS },
    { method: 'GET', path: '/api/metrics/series', access: OPERATORS },
]
