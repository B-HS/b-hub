import { TRIP_IDS, TRIP_VISITORS } from './app-visitors'
import type { ForeignRequest, HubEndpoint } from './types'

const visitors = TRIP_VISITORS
const at = (path: string) => `/api/trip${path}`
const open = (method: string, path: string): HubEndpoint => ({ method, path: at(path), access: 'public', visitors })
/** Changes only what belongs to the visitor, or makes something new. Another person may be named, as when somebody is blocked. */
const own = (method: string, path: string): HubEndpoint => ({ method, path: at(path), access: 'login', foreign: 'none', visitors })
const guarded = (method: string, path: string, foreign: ForeignRequest): HubEndpoint => ({
    ...{ method, path: at(path), access: 'login', visitors },
    foreign: { ...foreign, path: at(foreign.path) },
})
/** Shows everybody something of their own. */
const show = (path: string) => guarded('GET', path, { path, status: 200 })
/** The trip of the administrator, with nothing in the address that others could tell from one that does not exist. */
const inTrip = (method: string, path: string, json?: Record<string, unknown> | unknown[], names: Record<string, string> = {}) => {
    const address = Object.entries(names).reduce((current, [name, id]) => current.replace(`:${name}`, id), path)
    return guarded(method, `/trips/:id${path}`, { path: `/trips/${TRIP_IDS.trip}${address}`, json })
}
const inPost = (method: string, path: string, json?: Record<string, unknown>) =>
    guarded(method, `/posts/:id${path}`, { path: `/posts/${TRIP_IDS.post}${path}`, json, status: 403 })
const administrate = (method: string, path: string): HubEndpoint => ({ method, path: at(`/admin${path}`), access: ['admin'], visitors })

const CONTENT = { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: '새 내용' }] }] }
const BASICS = { title: '새 여행', destination: '도쿄', startDate: '2026-05-01', endDate: '2026-05-01', destinations: [{ countryCode: 'JP' }] }
const KIND = { id: TRIP_IDS.kind, key: 'planned', label: '새 계획', legendLabel: '계획 일정' }

/** Endpoints for the trips. */
export const TRIP_ENDPOINTS: HubEndpoint[] = [
    ...['/auth/start', '/auth/get-session', '/capabilities', '/home', '/sitemap', '/explore', '/shared/:slug'].map((path) => open('GET', path)),
    ...['', '/posts', '/trips', '/liked-trips'].map((path) => open('GET', `/profiles/:username${path}`)),
    ...['/boards', '/boards/:key', '/posts', '/posts/:id', '/posts/:id/like', '/posts/:id/comments'].map((path) => open('GET', path)),
    open('GET', '/trips/:id/like'),
    { ...open('GET', '/v1/openapi.json'), isCacheable: true },
    open('POST', '/auth/sign-out'),
    open('POST', '/posts/:id/view'),

    own('POST', '/me/welcome'),
    own('POST', '/me/invites/accept'),
    own('GET', '/me/invites/waiting'),
    show('/me/profile'),
    own('PATCH', '/me/profile'),
    own('PUT', '/me/username'),
    own('PUT', '/me/consent'),
    own('GET', '/me/blocks'),
    own('PUT', '/me/blocks/:userId'),
    own('DELETE', '/me/blocks/:userId'),
    own('POST', '/uploads'),
    own('POST', '/reports'),

    own('POST', '/posts'),
    own('PUT', '/posts/:id/like'),
    own('POST', '/posts/:id/comments'),
    inPost('PATCH', '', { boardId: 'qna', title: '새 제목', body: CONTENT }),
    inPost('DELETE', ''),
    inPost('PUT', '/accepted-comment', { commentId: TRIP_IDS.answer }),
    guarded('PATCH', '/comments/:id', { path: `/comments/${TRIP_IDS.comment}`, json: { body: '고친 댓글' }, status: 403 }),
    guarded('DELETE', '/comments/:id', { path: `/comments/${TRIP_IDS.comment}`, status: 403 }),

    show('/trips'),
    own('POST', '/trips'),
    own('POST', '/trips/from-template'),
    own('GET', '/trips/favorites'),
    inTrip('GET', ''),
    inTrip('DELETE', ''),
    inTrip('GET', '/template'),
    inTrip('PUT', '/content', { ...BASICS, scheduleKinds: [{ key: 'planned', label: '계획', legendLabel: '계획 일정' }], days: [] }),
    inTrip('PUT', '/basics', BASICS),
    inTrip('PUT', '/flights', []),
    inTrip('PUT', '/lodgings', [{ name: '새 숙소' }]),
    inTrip('PUT', '/sidebar', { sidebarNote: '새 안내', links: [] }),
    inTrip('PUT', '/bookings', []),
    inTrip('PUT', '/info-sections', [{ title: '새 안내' }]),
    inTrip('PUT', '/schedule-kinds', { kinds: [KIND], replacements: {} }),
    inTrip('PUT', '/days', { id: TRIP_IDS.day, date: '2026-05-01', shortLabel: '1일', title: '새 날' }),
    inTrip('PUT', '/day-order', { dayIds: [TRIP_IDS.day] }),
    inTrip('DELETE', '/days/:dayId', undefined, { dayId: TRIP_IDS.day }),
    inTrip('PUT', '/share', { isPublic: true }),
    inTrip('PUT', '/like', { liked: true }),
    inTrip('PUT', '/favorite', { isFavorite: true }),
    inTrip('GET', '/members'),
    inTrip('POST', '/members', { email: 'new@example.test', role: 'viewer' }),
    inTrip('PATCH', '/members/:userId', { role: 'editor' }, { userId: TRIP_IDS.member }),
    inTrip('DELETE', '/members/:userId', undefined, { userId: TRIP_IDS.member }),
    inTrip('DELETE', '/invites/:inviteId', undefined, { inviteId: TRIP_IDS.invite }),
    inTrip('GET', '/user-state'),
    inTrip('PUT', '/schedule-items/:itemId/check', { checked: true }, { itemId: TRIP_IDS.item }),
    inTrip('PUT', '/bookings/:bookingId/check', { checked: true }, { bookingId: TRIP_IDS.booking }),
    inTrip('DELETE', '/days/:dayId/checks', undefined, { dayId: TRIP_IDS.day }),
    inTrip('PUT', '/days/:dayId/memo', { content: '메모' }, { dayId: TRIP_IDS.day }),

    own('GET', '/ai/keys'),
    own('PUT', '/ai/keys/:provider'),
    own('DELETE', '/ai/keys/:provider'),
    own('GET', '/ai/models'),
    guarded('GET', '/ai/conversations/:id', { path: `/ai/conversations/${TRIP_IDS.conversation}` }),
    guarded('POST', '/ai/jobs', {
        path: '/ai/jobs',
        json: { tripId: TRIP_IDS.trip, provider: 'openai', model: 'gpt-5', prompt: '질문' },
        ownerIsRefused: '등록한 키가 없다',
    }),
    guarded('POST', '/ai/jobs/:id/retry', { path: `/ai/jobs/${TRIP_IDS.job}/retry`, ownerIsRefused: '등록한 키가 없다' }),
    guarded('POST', '/ai/proposals/:id/decision', { path: `/ai/proposals/${TRIP_IDS.proposal}/decision`, json: { decision: 'approve' } }),
    guarded('POST', '/ai/proposals/:id/apply', { path: `/ai/proposals/${TRIP_IDS.proposal}/apply`, ownerIsRefused: '아직 승인하지 않았다' }),
    show('/developer-tokens'),
    own('POST', '/developer-tokens'),
    guarded('DELETE', '/developer-tokens/:id', { path: `/developer-tokens/${TRIP_IDS.token}` }),

    administrate('GET', '/reports'),
    ...['hide', 'dismiss', 'ban', 'reopen'].map((action) => administrate('POST', `/reports/:id/${action}`)),
    administrate('GET', '/posts/removed'),
    administrate('POST', '/posts/:id/restore'),
    administrate('PUT', '/users/:userId/ban'),
    administrate('DELETE', '/users/:userId/ban'),

    // Programs prove who they are with a token of their own, so a session does not help.
    ...['GET', 'POST'].map((method): HubEndpoint => ({ method, path: at('/v1/trips'), access: 'key' })),
    ...['GET', 'PUT', 'DELETE'].map((method): HubEndpoint => ({ method, path: at('/v1/trips/:id'), access: 'key' })),
    { method: 'GET', path: at('/v1/token'), access: 'key' },
]
