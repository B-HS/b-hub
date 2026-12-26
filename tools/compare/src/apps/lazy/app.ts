import { resolve } from 'node:path'
import { LAZY_ORIGIN } from '../../origins'
import { UUID_PATTERN, createClientHeaders, createIdentifierPattern } from '../requests'
import { createOriginApp } from '../create-app'
import { profileSuite } from './cases/profile'
import { signInSuite } from './cases/sign-in'
import { VISITORS, createToken, SECRET } from './visitors'

const PUBLIC_URL = 'https://lazy.example.test'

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
    database: { kind: 'sqlite', migrations: 'drizzle', seed: resolve(import.meta.dir, 'seed.sql') },
    tables: {
        lazyenv_users: { name: 'lazy_users' },
        lazyenv_environments: { name: 'lazy_environments' },
        lazyenv_custom_recipes: { name: 'lazy_custom_recipes' },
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
    suites: [profileSuite, signInSuite],
})
