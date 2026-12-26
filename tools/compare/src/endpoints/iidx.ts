import { IIDX_IDS, IIDX_VISITORS } from './app-visitors'
import type { ForeignRequest, HubEndpoint } from './types'

const visitors = IIDX_VISITORS
const at = (path: string) => `/api/iidx${path}`
const open = (method: string, path: string): HubEndpoint => ({ method, path: at(path), access: 'public', visitors })
/** Changes only what belongs to the visitor, or makes something new. Another person may be named, as when somebody is blocked. */
const own = (method: string, path: string): HubEndpoint => ({ method, path: at(path), access: 'login', foreign: 'none', visitors })
const guarded = (method: string, path: string, foreign: ForeignRequest): HubEndpoint => ({
    ...{ method, path: at(path), access: 'login', visitors },
    foreign: { ...foreign, path: at(foreign.path) },
})
/** Shows everybody something of their own. */
const show = (path: string) => guarded('GET', path, { path, status: 200 })

const CONTENT = { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: '새 내용' }] }] }
const POST = `/board/posts/${IIDX_IDS.post}`

/** Endpoints for the score site and its browser extension. */
export const IIDX_ENDPOINTS: HubEndpoint[] = [
    ...['/catalog', '/catalog/state', '/extension/session', '/sitemap', '/users'].map((path) => open('GET', path)),
    ...['/profiles/:handle', '/profiles/:handle/records', '/files/*'].map((path) => open('GET', path)),
    ...['/board/posts', '/board/posts/:id', '/board/posts/:id/comments'].map((path) => open('GET', path)),
    ...['/auth/start', '/auth/callback', '/auth/get-session'].map((path) => open('GET', path)),
    ...['/auth/sign-out', '/auth/sign-in/email', '/auth/sign-up/email'].map((path) => open('POST', path)),

    show('/account'),
    own('POST', '/account'),
    own('POST', '/account/link'),
    own('DELETE', '/account/link'),
    own('PUT', '/account/password'),
    show('/profiles/me'),
    own('PATCH', '/profiles/me'),
    own('GET', '/records'),
    own('PATCH', '/records'),
    own('GET', '/import/status'),
    own('POST', '/import/records'),
    own('GET', '/preferences/display'),
    own('PATCH', '/preferences/display'),
    own('PUT', '/profiles/:handle/follow'),
    own('DELETE', '/profiles/:handle/follow'),
    own('GET', '/blocks'),
    own('PUT', '/blocks/:handle'),
    own('DELETE', '/blocks/:handle'),
    { ...own('POST', '/uploads'), isUnavailable: true },
    own('POST', '/cache/refresh'),

    show('/board/mine'),
    own('POST', '/board/posts'),
    own('POST', '/board/posts/:id/comments'),
    guarded('PATCH', '/board/posts/:id', { path: POST, json: { title: '새 제목', content: CONTENT }, status: 403 }),
    guarded('DELETE', '/board/posts/:id', { path: POST, status: 403 }),
    guarded('DELETE', '/board/comments/:id', { path: `/board/comments/${IIDX_IDS.comment}`, status: 403 }),

    { method: 'POST', path: at('/catalog/sync'), access: ['admin'], visitors, isUnavailable: true },
]
