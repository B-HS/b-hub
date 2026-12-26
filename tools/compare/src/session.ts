import { AUTH_SECRET } from './config'

export const SESSION_COOKIE_NAME = '__Secure-better-auth.session_token'

export const ACTOR_SESSION_TOKEN = {
    admin: 'compare-session-token-admin-0001',
    user: 'compare-session-token-user-00001',
    other: 'compare-session-token-other-0001',
    expired: 'compare-session-token-expired-01',
    stale: 'compare-session-token-stale-0001',
    banned: 'compare-session-token-banned-001',
    editor: 'compare-session-token-editor-001',
    operator: 'compare-session-token-operator-1',
} as const

export type Actor = keyof typeof ACTOR_SESSION_TOKEN
export const isActor = (name: string): name is Actor => name in ACTOR_SESSION_TOKEN

export const createSignedCookieValue = (value: string, secret = AUTH_SECRET) => {
    const signature = new Bun.CryptoHasher('sha256', secret).update(value).digest('base64')
    return encodeURIComponent(`${value}.${signature}`)
}

export const createSessionCookie = (actor: Actor) => `${SESSION_COOKIE_NAME}=${createSignedCookieValue(ACTOR_SESSION_TOKEN[actor])}`
