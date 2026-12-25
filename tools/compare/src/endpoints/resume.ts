import type { HubEndpoint } from './types'

/** Endpoints of resumes. */
export const RESUME_ENDPOINTS: HubEndpoint[] = [
    { method: 'GET', path: '/api/resume/admin', access: ['admin'] },
    { method: 'GET', path: '/api/resume/admin/:id', access: ['admin'] },
    { method: 'PATCH', path: '/api/resume/admin/:id', access: ['admin'] },
    { method: 'DELETE', path: '/api/resume/admin/:id', access: ['admin'] },
]
