import { ACCOUNT_ENDPOINTS } from './endpoints/account'
import { BLOG_ENDPOINTS } from './endpoints/blog'
import { CALENDAR_ENDPOINTS } from './endpoints/calendar'
import { DRIVE_ENDPOINTS } from './endpoints/drive'
import { EXTRA_ENDPOINTS } from './endpoints/extra'
import { IIDX_ENDPOINTS } from './endpoints/iidx'
import { LAZY_ENDPOINTS } from './endpoints/lazy'
import { LUCK_ENDPOINTS } from './endpoints/luck'
import { MAIL_ENDPOINTS } from './endpoints/mail'
import { MEMO_ENDPOINTS } from './endpoints/memo'
import { RBMS_ENDPOINTS } from './endpoints/rbms'
import { RESUME_ENDPOINTS } from './endpoints/resume'
import { TRIP_ENDPOINTS } from './endpoints/trip'
import type { HubEndpoint } from './endpoints/types'
import { ROUTES_PATH } from './platform'

const SAMPLE_VALUE = 'sample'
const CALDAV_TOKEN = 'caldav-token-user'

export type Endpoint = { method: string; path: string }

/** Another application draws the pages of the original now. */
const PAGE_PATTERN = /^\/(?:$|policy$|(?:admin|manage)(?:\/|$))/

/** Endpoints that the original does not have. */
export const HUB_ENDPOINTS: HubEndpoint[] = [
    ...ACCOUNT_ENDPOINTS,
    ...BLOG_ENDPOINTS,
    ...CALENDAR_ENDPOINTS,
    ...DRIVE_ENDPOINTS,
    ...EXTRA_ENDPOINTS,
    ...MAIL_ENDPOINTS,
    ...MEMO_ENDPOINTS,
    ...RESUME_ENDPOINTS,
    ...LUCK_ENDPOINTS,
    ...LAZY_ENDPOINTS,
    ...IIDX_ENDPOINTS,
    ...TRIP_ENDPOINTS,
    ...RBMS_ENDPOINTS,
]

/** Turns the pattern of a route into an address that it answers. */
export const toSamplePath = (path: string) =>
    path
        .replace('/caldav/:token', `/caldav/${CALDAV_TOKEN}`)
        .replace(/:[A-Za-z]+(?:\{[^}]*\})?\??/g, SAMPLE_VALUE)
        .replace(/\*$/, SAMPLE_VALUE)

/** Endpoints that the original hides behind a wildcard, because better-auth serves them. */
const AUTH_ENDPOINTS: Endpoint[] = [
    ...['get-session', 'list-accounts', 'list-sessions', 'account-info', 'ok', 'error', 'admin/get-user', 'admin/list-users'].map((name) => ({
        method: 'GET',
        path: `/api/auth/${name}`,
    })),
    ...[
        'sign-in/social',
        'sign-out',
        'link-social',
        'unlink-account',
        'update-user',
        'update-session',
        'revoke-session',
        'revoke-sessions',
        'revoke-other-sessions',
        'get-access-token',
        'refresh-token',
        'admin/create-user',
        'admin/update-user',
        'admin/set-role',
        'admin/set-user-password',
        'admin/ban-user',
        'admin/unban-user',
        'admin/remove-user',
        'admin/list-user-sessions',
        'admin/revoke-user-session',
        'admin/revoke-user-sessions',
        'admin/impersonate-user',
        'admin/stop-impersonating',
        'admin/has-permission',
    ].map((name) => ({ method: 'POST', path: `/api/auth/${name}` })),
]
const isEndpoint = (value: unknown): value is Endpoint => typeof value === 'object' && value !== null && 'method' in value && 'path' in value
const isAuthWildcard = ({ path }: Endpoint) => path === '/api/auth/*'

export const readEndpoints = async (originUrl: string) => {
    const listed: unknown = await (await fetch(`${originUrl}${ROUTES_PATH}`)).json()
    const routes = Array.isArray(listed) ? listed.filter(isEndpoint).filter(({ path }) => !PAGE_PATTERN.test(path)) : []
    const named = routes.filter((route) => route.method !== 'ALL' && !isAuthWildcard(route))
    const unique = new Map([...named, ...AUTH_ENDPOINTS].map((endpoint) => [`${endpoint.method} ${endpoint.path}`, endpoint]))
    return [...unique.values()]
}
