import { resolve } from 'node:path'
import { SITES_ORIGIN } from '../../origins'
import { createSignedCookieValue } from '../../session'
import { createOriginApp } from '../create-app'
import { BETTER_AUTH_VALUES, UUID_PATTERN, createClientHeaders, createIdentifierPattern } from '../requests'
import { tripSuite } from './cases/trips'

const SECRET = 'compare-only-trip-secret-c4a1f7b0e6d94283'
const CRON_SECRET = 'compare-only-trip-cron-secret-000000'
const PUBLIC_URL = 'https://trip.gumyo.net'
/** The sessions of the sample data. */
const SESSION_TOKENS: ReadonlyMap<string, string> = new Map([
    ['owner', 'TripSessionTokenOwner00000000001'],
    ['other', 'TripSessionTokenOther00000000001'],
])

export const tripApp = createOriginApp({
    name: 'trip',
    origin: SITES_ORIGIN,
    server: { kind: 'next-routes', routes: 'src/app/sites/trip' },
    environment: ({ databaseUrl }) => ({
        TRIP_DATABASE_URL: databaseUrl,
        TRIP_BETTER_AUTH_URL: PUBLIC_URL,
        TRIP_BETTER_AUTH_SECRET: SECRET,
        TRIP_CRON_SECRET: CRON_SECRET,
        TRIP_R2_ACCOUNT_ID: 'compare',
        TRIP_R2_ACCESS_KEY_ID: 'compare-r2-id',
        TRIP_R2_SECRET_ACCESS_KEY: 'compare-r2-secret',
        TRIP_R2_BUCKET: 'compare-bucket',
        TRIP_R2_PUBLIC_BASE_URL: 'https://images.example.test',
    }),
    database: { kind: 'mysql', migrations: 'drizzle/trip', seed: resolve(import.meta.dir, 'seed.sql') },
    signIn: (visitor) => {
        const token = SESSION_TOKENS.get(visitor)
        if (!token) throw new Error(`시드에 없는 사용자입니다: ${visitor}`)
        return { cookie: `__Secure-trip.session_token=${createSignedCookieValue(token, SECRET)}` }
    },
    createHeaders: (index) => ({ ...createClientHeaders(index), origin: PUBLIC_URL }),
    normalize: BETTER_AUTH_VALUES,
    identifiers: createIdentifierPattern(UUID_PATTERN, '[A-Za-z0-9]{32}'),
    suites: [tripSuite],
})
