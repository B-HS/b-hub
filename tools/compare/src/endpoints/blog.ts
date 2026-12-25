import type { HubEndpoint } from './types'

/** Endpoints of the blog. */
export const BLOG_ENDPOINTS: HubEndpoint[] = [
    { method: 'GET', path: '/api/blog/posts/facets', access: 'public' },
    { method: 'GET', path: '/api/blog/posts/:id/related', access: 'public' },
    { method: 'POST', path: '/api/blog/posts/:id/view', access: 'public' },
]
