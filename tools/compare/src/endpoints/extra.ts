import type { HubEndpoint } from './types'

/** Endpoints of AI, the weather, Spotify and follows, those that hand users over to sites or start scheduled jobs, and the one that tells whether the server can work. */
export const EXTRA_ENDPOINTS: HubEndpoint[] = [
    { method: 'GET', path: '/api/health/ready', access: 'public' },
    { method: 'GET', path: '/api/auth/sso/:site', access: 'public' },
    { method: 'GET', path: '/api/jobs', access: ['admin', 'operator'] },
    { method: 'POST', path: '/api/jobs/:domain/:name', access: 'key' },
    { method: 'GET', path: '/api/ai/admin/providers', access: ['admin'] },
    { method: 'PATCH', path: '/api/ai/admin/providers/:id', access: ['admin'] },
    { method: 'DELETE', path: '/api/ai/admin/providers/:id', access: ['admin'] },
    { method: 'GET', path: '/api/ai/admin/sessions', access: ['admin'] },
    { method: 'GET', path: '/api/ai/admin/prompts', access: ['admin'] },
    { method: 'GET', path: '/api/blog/admin/follows', access: ['admin', 'editor'], sites: ['blog'] },
    { method: 'GET', path: '/api/spotify/admin/accounts', access: ['admin'] },
    { method: 'GET', path: '/api/spotify/admin/keys', access: ['admin'] },
    { method: 'DELETE', path: '/api/spotify/admin/keys/:id', access: ['admin'] },
    { method: 'GET', path: '/api/spotify/admin/widget-tokens', access: ['admin'] },
    { method: 'PATCH', path: '/api/spotify/admin/widget-tokens/:id', access: ['admin'] },
    { method: 'GET', path: '/api/weather/admin/keys', access: ['admin', 'operator'] },
    { method: 'DELETE', path: '/api/weather/admin/keys/:id', access: ['admin', 'operator'] },
    { method: 'GET', path: '/api/weather/admin/logs', access: ['admin', 'operator'] },
    { method: 'GET', path: '/api/weather/admin/cache', access: ['admin', 'operator'] },
    { method: 'DELETE', path: '/api/weather/admin/cache', access: ['admin', 'operator'] },
]
