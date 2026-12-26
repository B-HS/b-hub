import type { SQL } from 'bun'
import type { HubEndpoint } from './endpoints/types'
import { ACTOR_SESSION_TOKEN } from './session'

/** The original does not know these roles, so its sample data has nobody with them. */
export const ADD_ROLES = `
    INSERT INTO user (id, name, email, email_verified, role, banned) VALUES
        ('compare-user-editor', '편집자', 'editor@example.test', 1, 'editor', 0),
        ('compare-user-operator', '운영자', 'operator@example.test', 1, 'operator', 0);
`

/** Who a session belongs to and when it ends. */
export const ROLE_SESSIONS = [
    ['admin', 'compare-user-admin', '2036-01-01'],
    ['user', 'compare-user-normal', '2036-01-01'],
    ['expired', 'compare-user-normal', '2026-01-06'],
    ['editor', 'compare-user-editor', '2036-01-01'],
    ['operator', 'compare-user-operator', '2036-01-01'],
] as const

/** Endpoints may end sessions, so every request starts with fresh ones. */
export const restoreSessions = async (sql: SQL) => {
    for (const [name, userId, expiresAt] of ROLE_SESSIONS)
        await sql`
            REPLACE INTO session (id, token, user_id, expires_at, created_at, updated_at)
            VALUES (${`permission-${name}`}, ${ACTOR_SESSION_TOKEN[name]}, ${userId}, ${expiresAt}, NOW(), NOW())`
}

/** Everybody a permission test asks as. */
export const VISITORS = ['nobody', 'expired', 'user', 'editor', 'operator', 'admin'] as const
export type Visitor = (typeof VISITORS)[number]
export type Outcome = 'login' | 'denied' | 'open'

/** What a visitor should hear from an endpoint that the original does not have. */
export const expectOutcome = ({ access }: HubEndpoint, visitor: Visitor): Outcome => {
    if (access === 'public') return 'open'
    if (access === 'key' || visitor === 'nobody' || visitor === 'expired') return 'login'
    if (access === 'login') return 'open'
    return access.some((role) => role === visitor) ? 'open' : 'denied'
}
