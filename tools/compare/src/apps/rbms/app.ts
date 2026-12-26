import { resolve } from 'node:path'
import type { Side } from '../../config'
import { RBMS_ORIGIN } from '../../origins'
import { createSignedCookieValue } from '../../session'
import { createOriginApp } from '../create-app'
import { BETTER_AUTH_VALUES, SESSION_VALUES, UUID_PATTERN, createClientHeaders } from '../requests'
import { RBMS_AI_RECORD_TABLES } from './ai-record-tables'
import { RBMS_AI_TABLES } from './ai-tables'
import { accountSuite } from './cases/account'
import { aiSuite } from './cases/ai'
import { RBMS_AI_PLAY_SUITES } from './cases/ai-play'
import { RBMS_AI_PLAY_RICH_SUITES } from './cases/ai-play-rich'
import { RBMS_AI_RECORD_SUITES, RBMS_AI_SECRET_VALUES } from './cases/ai-record'
import { RBMS_BROWSE_SUITES } from './cases/browse'
import { RBMS_COURSE_SUITES } from './cases/courses'
import { RBMS_FOLDER_SUITES } from './cases/folders'
import { RBMS_PLAY_SUITES } from './cases/play'
import { CRON_SECRET, RBMS_REFRESH_SUITES } from './cases/refresh'
import { tableSuite } from './cases/table'
import { RBMS_TRACE_SUITES } from './cases/trace'
import { RBMS_TRAINING_SUITES } from './cases/training'
import { RBMS_COURSE_TABLES } from './course-tables'
import { RBMS_FOLDER_TABLES } from './folder-tables'
import { RBMS_IDENTIFIERS } from './identifiers'
import { RBMS_PLAY_TABLES } from './play-tables'
import { RBMS_TRACE_TABLES, readHubTrace } from './trace-tables'
import { RBMS_TRAINING_SEEDS } from './training-seeds'
import { RBMS_TRAINING_TABLES } from './training-tables'

const SECRET = 'compare-only-rbms-secret-91e3d5a7b2c04f86'
const PUBLIC_URL = 'https://rbms.example.test'
/** The sessions of the sample data. */
const SESSION_TOKENS: ReadonlyMap<string, string> = new Map([
    ['owner', 'RbmsSessionTokenOwner00000000001'],
    ['admin', 'RbmsSessionTokenAdmin00000000001'],
])
/** The players of the sample data, whose games send tokens. */
const PLAYERS = new Set(['p1', 'p2', 'p3', 'p4', 'p5', 'p6', 'p7'])
/** Scripts of an administrator send a token of the game to the original, but one of the hub to the hub. */
const SCRIPT_TOKENS = { origin: 'rbms_compare-token-of-the-admin', rust: 'hub-admin' } as const satisfies Record<Side, string>

/** A made-up key that wraps the keys for AI services. */
const AI_KEKS = JSON.stringify({ v1: Buffer.alloc(32, 1).toString('base64') })

/** The sessions of the original, which nothing in the new hub corresponds to. */
const ORIGIN_SESSIONS = { pattern: /(?<=__Secure-better-auth\.session_token=)[^;\s"]+/g, label: 'session' }
/** What compresses writes down the system that it runs on. */
const COMPRESSING_SYSTEM = { pattern: /(?<=_gz":\{"type":"Buffer","data":\[31,139,8,0,0,0,0,0,0,)\d+/g, label: 'system' }

/** The hub numbers its answers, which would count as something that it made up. */
const REQUEST_NUMBER = { pattern: new RegExp(`^${UUID_PATTERN}$`, 'g'), label: 'request' }

/** Finds the sample data of a suite in the form of both sides. */
const createSeeds = (names: string[]): Record<Side, string[]> => ({
    origin: names.map((name) => resolve(import.meta.dir, `${name}seed.sql`)),
    rust: names.map((name) => resolve(import.meta.dir, `${name}hub-seed.sql`)),
})
const PLAY_SEEDS = createSeeds(['play-'])
const COURSE_SEEDS = createSeeds(['play-', 'course-'])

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
        AI_CREDENTIAL_KEKS: AI_KEKS,
        AI_CREDENTIAL_KEK_CURRENT: 'v1',
        SERVER_VERSION: '0.0.0',
        SERVER_COMMIT: 'compare',
    }),
    database: { kind: 'mysql', migrations: 'drizzle', seeds: PLAY_SEEDS.origin },
    signIn: (visitor, implementation): Record<string, string> => {
        if (visitor === 'game') return { authorization: 'Bearer rbms_compare-token-of-the-owner' }
        if (PLAYERS.has(visitor)) return { authorization: `Bearer rbms_compare-token-of-the-${visitor}` }
        if (visitor === 'script') return { authorization: `Bearer ${SCRIPT_TOKENS[implementation]}` }
        const token = SESSION_TOKENS.get(visitor)
        if (!token) throw new Error(`시드에 없는 사용자입니다: ${visitor}`)
        return implementation === 'origin'
            ? { cookie: `__Secure-better-auth.session_token=${createSignedCookieValue(token, SECRET)}` }
            : { cookie: `__Host-rbms.session=hub-${visitor}`, origin: PUBLIC_URL }
    },
    tables: {
        ...RBMS_PLAY_TABLES,
        ...RBMS_COURSE_TABLES,
        ...RBMS_FOLDER_TABLES,
        ...RBMS_TRACE_TABLES,
        ...RBMS_AI_RECORD_TABLES,
        ...RBMS_AI_TABLES,
        ...RBMS_TRAINING_TABLES,
    },
    hub: {
        environment: {
            RBMS_PUBLIC_URL: PUBLIC_URL,
            RBMS_SERVER_VERSION: '0.0.0',
            RBMS_RULES_VERSION: 'compare',
            RBMS_AI_CREDENTIAL_KEKS: AI_KEKS,
            RBMS_AI_CREDENTIAL_KEK_CURRENT: 'v1',
        },
        seeds: PLAY_SEEDS.rust,
        convert: readHubTrace,
    },
    createHeaders: createClientHeaders,
    normalize: [REQUEST_NUMBER, ORIGIN_SESSIONS, ...SESSION_VALUES, COMPRESSING_SYSTEM, ...BETTER_AUTH_VALUES, RBMS_AI_SECRET_VALUES],
    identifiers: RBMS_IDENTIFIERS,
    areNumberFormsCompared: true,
    suites: [
        { ...accountSuite, seeds: createSeeds(['']) },
        ...RBMS_PLAY_SUITES,
        ...RBMS_COURSE_SUITES.map((suite) => ({ ...suite, seeds: COURSE_SEEDS })),
        { ...tableSuite, seeds: createSeeds(['table-']) },
        ...RBMS_FOLDER_SUITES.map((suite) => ({ ...suite, seeds: createSeeds(['play-', 'folder-']) })),
        ...RBMS_TRACE_SUITES.map((suite) => ({ ...suite, seeds: createSeeds(['play-', 'trace-']) })),
        ...RBMS_BROWSE_SUITES.map((suite) => ({ ...suite, seeds: createSeeds(['play-', 'course-', 'browse-']) })),
        ...RBMS_REFRESH_SUITES.map((suite) => ({ ...suite, seeds: COURSE_SEEDS })),
        { ...aiSuite, seeds: createSeeds(['', 'ai-']) },
        ...RBMS_AI_RECORD_SUITES.map((suite) => ({ ...suite, seeds: createSeeds(['play-', 'ai-record-']) })),
        ...RBMS_AI_PLAY_SUITES.map((suite) => ({ ...suite, seeds: createSeeds(['play-', 'ai-', 'ai-play-']) })),
        ...RBMS_AI_PLAY_RICH_SUITES,
        ...RBMS_TRAINING_SUITES.map((suite) => ({ ...suite, seeds: RBMS_TRAINING_SEEDS })),
    ],
})
