import { resolve } from 'node:path'
import type { Side } from '../../config'
import { SITES_ORIGIN } from '../../origins'
import { MISSING, isHubHeader, isKeptPrivate, type Difference } from '../../diff'
import { SESSION_COOKIE_NAME, createSignedCookieValue } from '../../session'
import { createOriginApp } from '../create-app'
import { BETTER_AUTH_VALUES, SESSION_VALUES, UUID_PATTERN, createClientHeaders, createIdentifierPattern } from '../requests'
import { developerApiSuite } from './cases/developer-api'
import { tripAiSuite } from './cases/trip-ai'
import { tripCommunitySuite } from './cases/trip-community'
import { tripContentSuite } from './cases/trip-content'
import { tripVisitorSuite } from './cases/trip-visitors'
import { tripSuite } from './cases/trips'

/** The lists of somebody's own trips also say which ones everybody may see. */
const isAddedToLists = ({ field, origin }: Difference) => origin === MISSING && /^body\.data\[\d+\]\.isPublic$/.test(field)

const SECRET = 'compare-only-trip-secret-c4a1f7b0e6d94283'
const CRON_SECRET = 'compare-only-trip-cron-secret-000000'
const PUBLIC_URL = 'https://trip.gumyo.net'
/** The sessions of the sample data. */
const SESSION_TOKENS: ReadonlyMap<string, string> = new Map([
    ['owner', 'TripSessionTokenOwner00000000001'],
    ['other', 'TripSessionTokenOther00000000001'],
    ['unverified', 'TripSessionTokenUnver00000000001'],
    ['admin', 'TripSessionTokenAdmin00000000001'],
    ['target', 'TripSessionTokenTarge00000000001'],
])

/** What both servers are told alike, about the storage for pictures and the keys for AI services. */
const SHARED_ENVIRONMENT = {
    TRIP_R2_ACCOUNT_ID: 'compare',
    TRIP_R2_ACCESS_KEY_ID: 'compare-r2-id',
    TRIP_R2_SECRET_ACCESS_KEY: 'compare-r2-secret',
    TRIP_R2_BUCKET: 'compare-bucket',
    TRIP_R2_PUBLIC_BASE_URL: 'https://images.example.test',
    TRIP_APP_ENCRYPTION_KEY: Buffer.alloc(32, 7).toString('base64'),
}

/** Finds sample data in the form of both sides. */
const createSeeds = (parts: string[]): Record<Side, string[]> => ({
    origin: parts.map((part) => resolve(import.meta.dir, `seed${part}.sql`)),
    rust: parts.map((part) => resolve(import.meta.dir, `hub-seed${part}.sql`)),
})
const SEEDS = createSeeds(['', '-visitors', '-community'])

export const tripApp = createOriginApp({
    name: 'trip',
    origin: SITES_ORIGIN,
    server: { kind: 'next-routes', routes: 'src/app/sites/trip' },
    environment: ({ databaseUrl }) => ({
        TRIP_DATABASE_URL: databaseUrl,
        TRIP_BETTER_AUTH_URL: PUBLIC_URL,
        TRIP_BETTER_AUTH_SECRET: SECRET,
        TRIP_CRON_SECRET: CRON_SECRET,
        ...SHARED_ENVIRONMENT,
    }),
    database: { kind: 'mysql', migrations: 'drizzle/trip', seeds: SEEDS.origin },
    signIn: (visitor, implementation) => {
        const token = SESSION_TOKENS.get(visitor)
        if (!token) throw new Error(`시드에 없는 사용자입니다: ${visitor}`)
        if (implementation === 'rust') return { cookie: `${SESSION_COOKIE_NAME}=${createSignedCookieValue(token)}` }
        return { cookie: `__Secure-trip.session_token=${createSignedCookieValue(token, SECRET)}` }
    },
    createHeaders: (index) => ({ ...createClientHeaders(index), origin: PUBLIC_URL }),
    normalize: [...SESSION_VALUES, ...BETTER_AUTH_VALUES],
    isIntended: (difference) => isHubHeader(difference) || isKeptPrivate(difference) || isAddedToLists(difference),
    extraStatements: { count: 14, reason: '여행의 표마다 따로 읽고, 함께 읽는 것은 한 스냅숏에서 읽는다' },
    identifiers: createIdentifierPattern(UUID_PATTERN, '[A-Za-z0-9]{32}'),
    tables: {
        trip_user: {
            name: 'trip_profile',
            convert: ({ id, email: _email, email_verified: _verified, role: _role, ...row }) => ({ ...row, user_id: id }),
        },
        trip_account: null,
        trip_session: null,
        trip_verification: null,
        trip___drizzle_migrations: null,
    },
    hub: {
        seeds: SEEDS.rust,
        // Without this, the new hub keeps the pictures that nobody uses.
        environment: { ...SHARED_ENVIRONMENT, TRIP_DELETE_PICTURES: 'true' },
    },
    suites: [tripSuite, tripContentSuite, tripVisitorSuite, tripCommunitySuite, developerApiSuite, tripAiSuite],
})
