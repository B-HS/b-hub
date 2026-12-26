import { resolve } from 'node:path'
import { SITES_ORIGIN } from '../../origins'
import { createSignedCookieValue } from '../../session'
import { createOriginApp } from '../create-app'
import { BETTER_AUTH_VALUES, UUID_PATTERN, createClientHeaders, createIdentifierPattern } from '../requests'
import { accountSuite } from './cases/account'
import { recordSuite } from './cases/records'

const SECRET = 'compare-only-iidx-secret-3b7e90c1d24f4a68'
const CRON_SECRET = 'compare-only-iidx-cron-secret-000000'
const PUBLIC_URL = 'https://iidx.hyns.dev'
/** The sessions of the sample data. */
const SESSION_TOKENS: ReadonlyMap<string, string> = new Map([
    ['owner', 'IidxSessionTokenOwner00000000001'],
    ['other', 'IidxSessionTokenOther00000000001'],
    ['admin', 'IidxSessionTokenAdmin00000000001'],
    ['expired', 'IidxSessionTokenExpired000000001'],
])

export const iidxApp = createOriginApp({
    name: 'iidx',
    origin: SITES_ORIGIN,
    server: { kind: 'next-routes', routes: 'src/app/sites/iidx-rank' },
    environment: ({ databaseUrl, upstreamUrl }) => ({
        IIDX_DATABASE_URL: databaseUrl,
        IIDX_BETTER_AUTH_URL: PUBLIC_URL,
        IIDX_BETTER_AUTH_SECRET: SECRET,
        IIDX_CRON_SECRET: CRON_SECRET,
        IIDX_R2_URL: `${upstreamUrl}/r2/compare-bucket`,
        IIDX_R2_ACCESS_KEY: 'compare-r2-id',
        IIDX_R2_SECRET_KEY: 'compare-r2-secret',
    }),
    database: { kind: 'sqlite', migrations: 'drizzle/iidx-rank', seed: resolve(import.meta.dir, 'seed.sql') },
    tables: {
        verification: null,
        user_profile: { name: 'iidx_profile' },
        user_follow: { name: 'iidx_follow' },
        user_block: { name: 'iidx_block' },
        user_record: { name: 'iidx_record' },
        user_record_history: { name: 'iidx_record_history' },
        user_record_revision: { name: 'iidx_record_revision' },
        user_display_preference: { name: 'iidx_display_preference' },
        board_post: { name: 'iidx_post', convert: (row) => ({ ...row, content: JSON.parse(String(row.content)) }) },
        board_comment: { name: 'iidx_comment' },
        uploaded_file: { name: 'iidx_file' },
        eamusement_import: { name: 'iidx_import' },
        catalog_charts: { name: 'iidx_chart' },
        catalog_source: { convert: ({ updated_at, ...row }) => ({ ...row, updated_on: updated_at }) },
    },
    signIn: (visitor) => {
        const token = SESSION_TOKENS.get(visitor)
        if (!token) throw new Error(`시드에 없는 사용자입니다: ${visitor}`)
        return { cookie: `__Secure-better-auth.session_token=${createSignedCookieValue(token, SECRET)}` }
    },
    createHeaders: (index) => ({ ...createClientHeaders(index), origin: PUBLIC_URL }),
    normalize: BETTER_AUTH_VALUES,
    identifiers: createIdentifierPattern(UUID_PATTERN, '[A-Za-z0-9]{32}', 'user_[0-9a-f]{12}'),
    suites: [accountSuite, recordSuite],
})
