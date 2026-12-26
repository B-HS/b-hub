import { resolve } from 'node:path'
import type { Side } from '../../config'
import { RBMS_ORIGIN } from '../../origins'
import { createSignedCookieValue } from '../../session'
import { createOriginApp } from '../create-app'
import { BETTER_AUTH_VALUES, UUID_PATTERN, createClientHeaders, createIdentifierPattern } from '../requests'
import { accountSuite } from './cases/account'
import { scoreSuite } from './cases/scores'

const SECRET = 'compare-only-rbms-secret-91e3d5a7b2c04f86'
const CRON_SECRET = 'compare-only-rbms-cron-secret-000000'
const PUBLIC_URL = 'https://rbms.example.test'
const SESSION_COOKIES = { origin: '__Secure-better-auth.session_token', rust: '__Secure-rbms.session_token' } as const satisfies Record<Side, string>
/** The sessions of the sample data. */
const SESSION_TOKENS: ReadonlyMap<string, string> = new Map([
    ['owner', 'RbmsSessionTokenOwner00000000001'],
    ['admin', 'RbmsSessionTokenAdmin00000000001'],
])
/** The game sends a token instead of a cookie. The sample data has only the hash of it. */
const GAME_TOKENS: ReadonlyMap<string, string> = new Map([['game', 'rbms_compare-token-of-the-owner']])

const SITE_HEADERS = {
    'x-content-type-options': 'nosniff',
    'x-frame-options': 'DENY',
    'referrer-policy': 'strict-origin-when-cross-origin',
    'permissions-policy': 'camera=(), microphone=(), geolocation=(), payment=(), usb=()',
    'content-security-policy':
        "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'",
}

export const rbmsApp = createOriginApp({
    name: 'rbms',
    origin: RBMS_ORIGIN,
    server: { kind: 'next-routes', routes: 'src/app', headers: SITE_HEADERS },
    environment: ({ databaseUrl }) => ({
        DATABASE_URL: databaseUrl,
        BETTER_AUTH_URL: PUBLIC_URL,
        NEXT_PUBLIC_APP_URL: PUBLIC_URL,
        BETTER_AUTH_SECRET: SECRET,
        CRON_SECRET,
        SERVER_VERSION: '0.0.0',
        SERVER_COMMIT: 'compare',
    }),
    database: { kind: 'mysql', migrations: 'drizzle', seed: resolve(import.meta.dir, 'seed.sql') },
    signIn: (visitor, implementation): Record<string, string> => {
        const gameToken = GAME_TOKENS.get(visitor)
        if (gameToken) return { authorization: `Bearer ${gameToken}` }
        const token = SESSION_TOKENS.get(visitor)
        if (!token) throw new Error(`시드에 없는 사용자입니다: ${visitor}`)
        return { cookie: `${SESSION_COOKIES[implementation]}=${createSignedCookieValue(token, SECRET)}` }
    },
    createHeaders: createClientHeaders,
    normalize: BETTER_AUTH_VALUES,
    // New rows have a prefix before the random part, and a token is stored as its hash.
    identifiers: createIdentifierPattern(UUID_PATTERN, '[a-z]{1,8}_[0-9a-f]{30}', 'rbms_[A-Za-z0-9_-]{43}', '[0-9a-f]{64}', '[A-Za-z0-9]{32}'),
    areNumberFormsCompared: true,
    suites: [accountSuite, scoreSuite],
})
