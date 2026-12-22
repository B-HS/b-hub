import { ACTOR_SESSION_TOKEN, SESSION_COOKIE_NAME, createSignedCookieValue, type Actor } from '../session'

export type ActorName = Actor

const COOKIE_DOMAIN = '.gumyo.net'

/** The cookie that production sets after signing in. */
export const createBrowserCookie = (actor: ActorName) => ({
    name: SESSION_COOKIE_NAME,
    value: createSignedCookieValue(ACTOR_SESSION_TOKEN[actor]),
    domain: COOKIE_DOMAIN,
    path: '/',
    httpOnly: true,
    secure: true,
    sameSite: 'Lax' as const,
})
