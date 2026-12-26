import type { HubEndpoint } from './types'

/** What the site of the lottery results reads. */
export const LUCK_ENDPOINTS: HubEndpoint[] = [
    { method: 'GET', path: '/api/luck/results/latest', access: 'public' },
    { method: 'GET', path: '/api/luck/results/:episode', access: 'public' },
    { method: 'GET', path: '/api/luck/episodes', access: 'public' },
]
