import { LAZY_VISITORS } from './app-visitors'
import type { HubEndpoint } from './types'

const visitors = LAZY_VISITORS

/** Endpoints for the installed programs of LazyEnvironment. */
export const LAZY_ENDPOINTS: HubEndpoint[] = [
    ...['health', 'catalog', 'auth/github', 'auth/github/callback'].map((path) => ({
        method: 'GET',
        path: `/api/lazy/${path}`,
        access: 'public' as const,
        visitors,
    })),
    // Everybody has one profile, which no address names.
    { method: 'GET', path: '/api/lazy/profile', access: 'login', foreign: { path: '/api/lazy/profile', status: 200 }, visitors },
    { method: 'PUT', path: '/api/lazy/profile', access: 'login', foreign: 'none', visitors },
]
