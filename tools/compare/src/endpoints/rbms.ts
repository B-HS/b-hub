import { RBMS_FOLDER, RBMS_GAME_VISITORS, RBMS_PAGE_VISITORS, RBMS_SCRIPT_VISITORS } from './app-visitors'
import type { AppVisitors, ForeignRequest, HubEndpoint } from './types'

const at = (path: string) => `/api/rbms${path}`
const open = (method: string, path: string): HubEndpoint => ({ method, path: at(path), access: 'public', visitors: RBMS_PAGE_VISITORS })
const login = (method: string, path: string, foreign: ForeignRequest | 'none', visitors: AppVisitors): HubEndpoint => ({
    ...{ method, path: at(path), access: 'login', visitors },
    foreign: foreign === 'none' ? foreign : { ...foreign, path: at(foreign.path) },
})
/** Changes only what belongs to the visitor of the pages, or makes something new. */
const own = (method: string, path: string) => login(method, path, 'none', RBMS_PAGE_VISITORS)
/** Stores what somebody has played. The body has to name the owner of the token. */
const send = (path: string) => login('POST', path, 'none', RBMS_GAME_VISITORS)
/** Shows everybody something of their own. */
const show = (path: string, visitors = RBMS_PAGE_VISITORS) => login('GET', path, { path, status: 200 }, visitors)
/** Only answers the player in the address, who is somebody else than the one of the samples. */
const personal = (method: string, path: string): HubEndpoint => ({ method, path: at(path), access: [], visitors: RBMS_GAME_VISITORS })
const administrate = (method: string, path: string, visitors = RBMS_PAGE_VISITORS): HubEndpoint => ({
    ...{ method, path: at(path), access: ['admin'], visitors },
})

/** Asks for the folder of the administrator. */
const ofFolder = (method: string, path = '', json?: Record<string, unknown>) =>
    login(method, `${FOLDER}${path}`, { path: `/fe/me/folders/${RBMS_FOLDER.id}${path}`, json }, RBMS_PAGE_VISITORS)

const CREDENTIAL = '/fe/me/ai/credentials/:provider'
const FOLDER = '/fe/me/folders/:folderId'
const PLAYER = '/fe/players/:playerId'
const DASHBOARD = '/fe/me/dashboard'

/** Endpoints for the game and its site. */
export const RBMS_ENDPOINTS: HubEndpoint[] = [
    ...['/health', '/version', '/auth/start', '/auth/callback', '/auth/get-session'].map((path) => open('GET', path)),
    ...['/auth/register', '/auth/login', '/auth/sign-out', '/fe/auth/register', '/fe/auth/login'].map((path) => open('POST', path)),
    ...['/charts/:hash/ranking', '/charts/:hash/best', '/charts/:hash/replays', '/replays/:id'].map((path) => open('GET', path)),
    ...['/players/:playerId', '/players/:playerId/scores', '/players/:playerId/rivals'].map((path) => open('GET', path)),
    ...['/fe/tables', '/fe/tables/:tableId', '/tables/:tableId/header.json', '/tables/:tableId/data.json'].map((path) => ({
        ...open('GET', path),
        isCacheable: true,
    })),
    ...['/tables', '/tables/:tableId'].map((path) => open('GET', path)),
    ...['/courses/:courseHash', '/courses/:courseHash/ranking', '/fe/courses', '/fe/courses/:courseHash/catalog'].map((path) => open('GET', path)),

    show('/auth/me', RBMS_GAME_VISITORS),
    login('DELETE', '/auth/token/current', 'none', RBMS_GAME_VISITORS),
    send('/match/ticket'),
    send('/scores'),
    send('/charts/:hash/replays'),
    send('/courses'),
    personal('PUT', '/players/:playerId/rivals'),
    personal('GET', '/players/:playerId/rival-overtakes'),
    personal('GET', '/players/:playerId/settings/:name'),
    personal('PUT', '/players/:playerId/settings/:name'),

    show('/fe/account'),
    own('POST', '/fe/account'),
    own('POST', '/fe/account/link'),
    own('DELETE', '/fe/account/link'),
    own('PUT', '/fe/account/password'),
    show('/fe/tokens'),
    own('POST', '/fe/tokens'),
    login('DELETE', '/fe/tokens/:tokenId', { path: '/fe/tokens/rbms-token-admin' }, RBMS_PAGE_VISITORS),
    show('/fe/me/settings'),
    login('GET', '/fe/tables/:tableId/records', { path: '/fe/tables/insane1/records', status: 200 }, RBMS_PAGE_VISITORS),
    show('/fe/me/dans'),
    own('PUT', '/fe/me/dans/display'),

    show('/fe/me/ai/credentials'),
    own('PUT', CREDENTIAL),
    own('PATCH', CREDENTIAL),
    own('DELETE', CREDENTIAL),
    own('POST', `${CREDENTIAL}/validate`),
    own('GET', `${CREDENTIAL}/models`),
    show('/fe/me/ai/settings'),
    own('PUT', '/fe/me/ai/settings'),
    show('/fe/me/ai/usage'),

    administrate('GET', '/admin/builds'),
    administrate('POST', '/admin/builds'),
    administrate('POST', '/tables'),
    administrate('GET', '/admin/ai/limits'),
    administrate('PUT', '/admin/ai/limits'),
    administrate('GET', '/admin/chart-blocklist', RBMS_SCRIPT_VISITORS),
    administrate('PUT', '/admin/chart-blocklist', RBMS_SCRIPT_VISITORS),

    show('/fe/me/folders'),
    own('POST', '/fe/me/folders'),
    own('PUT', '/fe/me/folders/order'),
    login('GET', '/fe/me/folders/containing/:hash', { path: `/fe/me/folders/containing/${RBMS_FOLDER.md5}`, status: 200 }, RBMS_PAGE_VISITORS),
    ofFolder('GET'),
    ofFolder('PATCH', '', { name: '바꾼 이름' }),
    ofFolder('DELETE'),
    ofFolder('POST', '/items', { items: [{ md5: '1'.repeat(32) }] }),
    ofFolder('PUT', '/items', { items: [] }),
    ofFolder('POST', '/items/remove', { md5s: [RBMS_FOLDER.md5] }),
    personal('GET', '/players/:playerId/folders'),
    personal('GET', '/players/:playerId/folders/:folderId'),

    send('/charts/:hash/traces'),
    show('/fe/me/traces/sharing'),
    own('PUT', '/fe/me/traces/sharing'),
    ...['/admin/traces/usage', '/admin/chart-patterns/coverage'].map((path) => administrate('GET', path, RBMS_SCRIPT_VISITORS)),
    ...['/admin/traces/recompute', '/admin/chart-patterns/recompute'].map((path) => administrate('POST', path, RBMS_SCRIPT_VISITORS)),
    administrate('PUT', '/admin/chart-patterns/:md5', RBMS_SCRIPT_VISITORS),

    ...['/fe/charts/search', '/fe/charts/:hash/leaderboard', '/fe/activity/recent', '/fe/stats/summary', '/fe/leaderboards/players'].map((path) =>
        open('GET', path),
    ),
    ...['recent', 'stats', 'rating', 'play-days'].map((part) => open('GET', `${PLAYER}/${part}`)),
    ...['overview', 'calendar', 'courses', 'rivals', 'replays'].map((part) => show(`${DASHBOARD}/${part}`)),
    login('GET', `${DASHBOARD}/tables/:tableId/progress`, { path: `${DASHBOARD}/tables/insane1/progress`, status: 200 }, RBMS_PAGE_VISITORS),
]
