import type { HubEndpoint } from './types'

const STAFF: Pick<HubEndpoint, 'access' | 'sites'> = { access: ['admin', 'editor'], sites: ['blog'] }

/** Endpoints of the blog. */
export const BLOG_ENDPOINTS: HubEndpoint[] = [
    { method: 'GET', path: '/api/blog/posts/facets', access: 'public' },
    { method: 'GET', path: '/api/blog/posts/:id/related', access: 'public' },
    { method: 'POST', path: '/api/blog/posts/:id/view', access: 'public' },
    { method: 'GET', path: '/api/blog/admin/categories', ...STAFF },
    { method: 'PATCH', path: '/api/blog/admin/categories/:id', ...STAFF },
    { method: 'DELETE', path: '/api/blog/admin/categories/:id', ...STAFF },
    { method: 'PATCH', path: '/api/blog/admin/tags/:id', ...STAFF },
    { method: 'DELETE', path: '/api/blog/admin/tags/:id', ...STAFF },
    { method: 'GET', path: '/api/blog/admin/images', ...STAFF },
    { method: 'DELETE', path: '/api/blog/admin/images/:id', ...STAFF },
    { method: 'GET', path: '/api/blog/images/:id', ...STAFF },
    { method: 'GET', path: '/api/blog/admin/messages', ...STAFF },
    { method: 'GET', path: '/api/blog/admin/messages/:id', ...STAFF },
    { method: 'DELETE', path: '/api/blog/admin/messages/:id', ...STAFF },
    { method: 'POST', path: '/api/blog/admin/messages/:id/restore', ...STAFF },
    // A ticket in the form proves that an image may be sent. Whoever sends none hears that it is missing.
    { method: 'POST', path: '/upload-blog-image', access: 'public' },
    { method: 'GET', path: '/api/blog/messages', access: 'public' },
    { method: 'GET', path: '/api/blog/lifecycle/purge-messages', access: 'key' },
    { method: 'POST', path: '/api/blog/lifecycle/purge-messages', access: 'key' },
]
