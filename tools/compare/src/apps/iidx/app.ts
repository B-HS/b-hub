import { resolve } from 'node:path'
import { SIDE_CONFIG } from '../../config'
import { SITES_ORIGIN } from '../../origins'
import { MISSING, isHubHeader, isKeptPrivate, type Difference } from '../../diff'
import { createSignedCookieValue } from '../../session'
import type { Normalizer } from '../../types'
import { createOriginApp } from '../create-app'
import { BETTER_AUTH_VALUES, UUID_PATTERN, createClientHeaders, createIdentifierPattern } from '../requests'
import { accountSuite } from './cases/account'
import { boardLimitSuite, boardSuite, fileFailureSuite, fileSuite, profileSuite } from './cases/community'
import { catalogSyncSuite, importSuite, recordRuleSuite } from './cases/import'
import { recordSuite } from './cases/records'
import { signInSuite } from './cases/sign-in'

const SECRET = 'compare-only-iidx-secret-3b7e90c1d24f4a68'
const CRON_SECRET = 'compare-only-iidx-cron-secret-000000'
const EXTENSION_ORIGINS = `chrome-extension://${'a'.repeat(32)}`
const PUBLIC_URL = 'https://iidx.hyns.dev'
const createStorageEnvironment = (upstreamUrl: string) => ({
    IIDX_R2_URL: `${upstreamUrl}/r2/compare-bucket`,
    IIDX_R2_ACCESS_KEY: 'compare-r2-id',
    IIDX_R2_SECRET_KEY: 'compare-r2-secret',
})
/** The sessions of the sample data. */
const SESSION_TOKENS: ReadonlyMap<string, string> = new Map([
    ['owner', 'IidxSessionTokenOwner00000000001'],
    ['other', 'IidxSessionTokenOther00000000001'],
    ['admin', 'IidxSessionTokenAdmin00000000001'],
    ['expired', 'IidxSessionTokenExpired000000001'],
])

/** The accounts whose ids of a user the new hub keeps in another table, which has the password and the user of the hub as well. */
const HUB_USERS: ReadonlyMap<unknown, string> = new Map([['0a000000-0000-4000-8000-000000000003', 'compare-user-admin']])
const PASSWORDLESS: readonly unknown[] = ['0a000000-0000-4000-8000-000000000002', '0a000000-0000-4000-8000-000000000003']
const LINKED_AT = '2026-01-03T00:00:00.000Z'
/** Looks like every other password once those are made alike. */
const ANY_PASSWORD = `${'0'.repeat(32)}:${'0'.repeat(128)}`

type Row = Record<string, unknown>
const toAccount = ({ id, name, email, created_at, updated_at }: Row): Row => ({
    id,
    name,
    email,
    created_at,
    updated_at,
    user_id: HUB_USERS.get(id) ?? null,
    linked_at: HUB_USERS.has(id) ? LINKED_AT : null,
    password: PASSWORDLESS.includes(id) ? null : ANY_PASSWORD,
})
const ownedByAccount = ({ user_id: account_id, ...row }: Row): Row => ({ ...row, account_id })

/** The names of the cookies and what they hold differ. */
const SESSION_VALUES: Normalizer[] = [
    { pattern: /(?:__Secure-better-auth\.session_token|__Host-iidx\.session)=[^;\s]+/g, label: 'session' },
    { pattern: /(?:__Secure-better-auth\.session_token|__Host-iidx\.session)=(?=;)/g, label: 'no session' },
    { pattern: /(?<="session":\{[^{}]*"id":")[0-9a-f-]{36}/g, label: 'session id' },
    { pattern: /(?<="token":")[A-Za-z0-9]{32}(?=")/g, label: 'token' },
]
/** Two cookies that the original deletes but never sets. */
const UNUSED_COOKIE_PATTERN = /\\n__Secure-better-auth\.(?:session_data|dont_remember)=;[^\\"]*/g
const isUnusedCookie = ({ field, origin, rust }: Difference) => field === 'header set-cookie' && origin.replaceAll(UNUSED_COOKIE_PATTERN, '') === rust

/** What scripts have no use for. The new hub does not show it to them. */
const HIDDEN_FIELD_PATTERN = /^body\.(?:token|session\.(?:token|id|userId|createdAt|updatedAt|ipAddress|userAgent))$/
const isHidden = ({ field, rust }: Difference) =>
    (rust === MISSING && HIDDEN_FIELD_PATTERN.test(field)) || (rust === 'null' && field === 'body.user.image')

export const iidxApp = createOriginApp({
    name: 'iidx',
    origin: SITES_ORIGIN,
    server: { kind: 'next-routes', routes: 'src/app/sites/iidx-rank' },
    environment: ({ databaseUrl, upstreamUrl }) => ({
        IIDX_DATABASE_URL: databaseUrl,
        IIDX_BETTER_AUTH_URL: PUBLIC_URL,
        IIDX_BETTER_AUTH_SECRET: SECRET,
        IIDX_CRON_SECRET: CRON_SECRET,
        IIDX_EXTENSION_ORIGINS: EXTENSION_ORIGINS,
        ...createStorageEnvironment(upstreamUrl),
    }),
    database: { kind: 'sqlite', migrations: 'drizzle/iidx-rank', seeds: [resolve(import.meta.dir, 'seed.sql')] },
    tables: {
        verification: null,
        session: null,
        account: null,
        user: { name: 'iidx_account', convert: toAccount },
        user_profile: { name: 'iidx_profile', convert: ownedByAccount },
        user_follow: { name: 'iidx_follow' },
        user_block: { name: 'iidx_block' },
        user_record: { name: 'iidx_record', convert: ownedByAccount },
        user_record_history: { name: 'iidx_record_history', convert: ownedByAccount },
        user_record_revision: { name: 'iidx_record_revision', convert: ownedByAccount },
        // The copies that the original kept of the settings had this number.
        user_display_preference: { name: 'iidx_display_preference', convert: ({ revision: _, ...row }) => ownedByAccount(row) },
        // The text is compared letter by letter, because the pages compare it like that as well.
        board_post: { name: 'iidx_post' },
        board_comment: { name: 'iidx_comment' },
        uploaded_file: { name: 'iidx_file' },
        eamusement_import: { name: 'iidx_import', convert: ownedByAccount },
        catalog_charts: { name: 'iidx_chart' },
        catalog_source: { convert: ({ updated_at, ...row }) => ({ ...row, updated_on: updated_at && `${updated_at}T00:00:00.000Z` }) },
    },
    hub: {
        seeds: [resolve(import.meta.dir, 'hub-seed.sql')],
        environment: { IIDX_EXTENSION_ORIGINS: EXTENSION_ORIGINS, ...createStorageEnvironment(`http://127.0.0.1:${SIDE_CONFIG.rust.upstreamPort}`) },
    },
    signIn: (visitor, implementation) => {
        const token = SESSION_TOKENS.get(visitor)
        if (!token) throw new Error(`시드에 없는 사용자입니다: ${visitor}`)
        if (implementation === 'rust') return { cookie: `__Host-iidx.session=${token}` }
        return { cookie: `__Secure-better-auth.session_token=${createSignedCookieValue(token, SECRET)}` }
    },
    // The new hub would make up a number for the request, which looks like an identifier.
    createHeaders: (index) => ({ ...createClientHeaders(index), origin: PUBLIC_URL, 'x-correlation-id': `compare-${index}` }),
    normalize: [...SESSION_VALUES, ...BETTER_AUTH_VALUES],
    isIntended: (difference) => isHubHeader(difference) || isKeptPrivate(difference) || isHidden(difference) || isUnusedCookie(difference),
    identifiers: createIdentifierPattern(UUID_PATTERN, '[A-Za-z0-9]{32}', 'user_[0-9a-f]{12}'),
    suites: [
        accountSuite,
        recordSuite,
        signInSuite,
        importSuite,
        recordRuleSuite,
        catalogSyncSuite,
        profileSuite,
        fileSuite,
        fileFailureSuite,
        boardSuite,
        boardLimitSuite,
    ],
})
