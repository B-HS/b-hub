import { ROUTES_PATH } from './platform'

const SAMPLE_VALUE = 'sample'
const CALDAV_TOKEN = 'caldav-token-user'

export type Endpoint = { method: string; path: string }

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
    const routes = Array.isArray(listed) ? listed.filter(isEndpoint) : []
    const named = routes.filter((route) => route.method !== 'ALL' && !isAuthWildcard(route))
    const unique = new Map([...named, ...AUTH_ENDPOINTS].map((endpoint) => [`${endpoint.method} ${endpoint.path}`, endpoint]))
    return [...unique.values()]
}
