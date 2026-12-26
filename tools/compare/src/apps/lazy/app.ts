import { resolve } from 'node:path'
import { LAZY_ORIGIN } from '../../origins'
import { isHubHeader, isKeptPrivate, type Difference } from '../../diff'
import { UUID_PATTERN, createClientHeaders, createIdentifierPattern } from '../requests'
import { createOriginApp } from '../create-app'
import { profileSuite } from './cases/profile'
import { signInSuite } from './cases/sign-in'
import { VISITORS, createToken, SECRET } from './visitors'

const PUBLIC_URL = 'https://lazy.example.test'

/** The new hub knows people by the ids of its own users, whom it finds by their number at GitHub. */
const HUB_USERS: Readonly<Record<string, string>> = { '1001': 'compare-user-admin', '2002': 'compare-user-newcomer' }
const convert = ({ user_id: id, ...row }: Record<string, unknown>) => ({ ...row, user_id: HUB_USERS[String(id)] ?? id })

const CATALOG_UPDATED_AT = '2026-07-17T14:39:21.000Z'

/** Differences that are meant to be there. The rust side is written like a value in JSON. */
const INTENDED: Readonly<Record<string, string>> = {
    // No page of another site calls this server.
    'header access-control-allow-origin': '(없음)',
    // The original names the time at which its file was written on this machine.
    'body.data.updatedAt': JSON.stringify(CATALOG_UPDATED_AT),
    // The address holds the token.
    'header cache-control': JSON.stringify('no-store'),
}
const isIntended = (difference: Difference) => isHubHeader(difference) || isKeptPrivate(difference) || INTENDED[difference.field] === difference.rust

export const lazyApp = createOriginApp({
    name: 'lazy',
    origin: LAZY_ORIGIN,
    server: { kind: 'fetch', entry: 'app.ts' },
    environment: ({ databaseUrl }) => ({
        TURSO_DATABASE_URL: databaseUrl,
        JWT_SECRET: SECRET,
        GITHUB_CLIENT_ID: 'compare-github-id',
        GITHUB_CLIENT_SECRET: 'compare-github-secret',
        SERVER_BASE_URL: PUBLIC_URL,
    }),
    database: { kind: 'sqlite', migrations: 'drizzle', seeds: [resolve(import.meta.dir, 'seed.sql')] },
    tables: {
        lazyenv_users: null,
        lazyenv_environments: { name: 'lazy_environments', convert },
        lazyenv_custom_recipes: { name: 'lazy_custom_recipes', convert },
    },
    hub: {
        environment: { LAZY_JWT_SECRET: SECRET, LAZY_PUBLIC_URL: PUBLIC_URL },
        seeds: [resolve(import.meta.dir, 'hub-seed.sql')],
    },
    signIn: (visitor) => {
        const user = VISITORS.get(visitor)
        if (!user) throw new Error(`시드에 없는 사용자입니다: ${visitor}`)
        return { authorization: `Bearer ${createToken(user)}` }
    },
    // The addresses for signing in are not below `/api`.
    toHubPath: (path) => `/api/lazy${path.replace(/^\/api(?=\/)/, '')}`,
    createHeaders: createClientHeaders,
    identifiers: createIdentifierPattern(UUID_PATTERN),
    isIntended,
    suites: [profileSuite, signInSuite],
})
