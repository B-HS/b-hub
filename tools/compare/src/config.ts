import { homedir } from 'node:os'
import { resolve } from 'node:path'

export const REPOSITORY_DIR = resolve(import.meta.dir, '../../..')
export const ORIGIN_DIR = process.env.ORIGIN_DIR ?? resolve(homedir(), 'development/b-hub')
/** The folder that holds the original hub and the projects that use it. */
export const PROJECTS_DIR = resolve(ORIGIN_DIR, '..')
export const CACHE_DIR = resolve(REPOSITORY_DIR, '.cache')
export const RUST_BINARY = resolve(process.env.CARGO_TARGET_DIR ?? resolve(REPOSITORY_DIR, 'target'), 'debug/hub')

export const MYSQL_ROOT_PASSWORD = 'compare'
export const SCHEMA_DATABASE = 'hub_schema'

const readPort = (name: string, port: number) => Number(process.env[name] ?? port)
/** These are the ports of compose.yml. Another set of containers is started with compose.ports.yml. */
export const MYSQL_PORT = readPort('COMPARE_MYSQL_PORT', 23306)
export const REDIS_PORT = readPort('COMPARE_REDIS_PORT', 26379)
// Databases are dropped through the name of the project but read through the ports, so one without the other empties somebody else's.
if (process.env.COMPARE_MYSQL_PORT && !process.env.COMPOSE_PROJECT_NAME)
    throw new Error('COMPARE_MYSQL_PORT 를 바꾸면 COMPOSE_PROJECT_NAME 도 적는다')

/** Comparisons that run at the same time each need a number of their own, from 0 to 9, besides their own containers. */
const SLOT = Number(process.env.COMPARE_SERVER_SLOT ?? 0)
const PORTS_PER_SLOT = 1000
const inSlot = (port: number) => port + SLOT * PORTS_PER_SLOT

export const SIDES = ['origin', 'rust'] as const
export type Side = (typeof SIDES)[number]

export const SIDE_CONFIG = {
    origin: {
        port: inSlot(19101),
        upstreamPort: inSlot(19201),
        database: 'hub_origin',
        redisIndex: 1,
        mongoPort: readPort('COMPARE_MONGO_PORT', 27117),
        imapPort: readPort('COMPARE_IMAP_PORT', 23143),
        smtpPort: inSlot(19301),
    },
    rust: {
        port: inSlot(19102),
        upstreamPort: inSlot(19202),
        database: 'hub_rust',
        redisIndex: 2,
        mongoPort: readPort('COMPARE_MONGO_RUST_PORT', 27118),
        imapPort: readPort('COMPARE_IMAP_RUST_PORT', 23144),
        smtpPort: inSlot(19302),
    },
} as const satisfies Record<
    Side,
    { port: number; upstreamPort: number; database: string; redisIndex: number; mongoPort: number; imapPort: number; smtpPort: number }
>

export const getMongoUri = (side: Side) => `mongodb://127.0.0.1:${SIDE_CONFIG[side].mongoPort}`

export const PUBLIC_BASE_URL = 'https://api.gumyo.net'
export const AUTH_SECRET = 'compare-only-auth-secret-8f1b6f0d3a7c4e52'
export const CRON_SECRET = 'compare-only-cron-secret'

type ServerAddresses = { port: number; upstreamPort: number; databaseUrl: string; mongoUri: string }

/** Everything a server needs to run on this machine without reaching a real service. */
export const createEnvironment = ({ port, upstreamPort, databaseUrl, mongoUri }: ServerAddresses) => ({
    PATH: process.env.PATH ?? '',
    HOME: CACHE_DIR,
    TZ: 'UTC',
    PORT: String(port),
    BASE_URL: PUBLIC_BASE_URL,
    COOKIE_DOMAIN: '.gumyo.net',
    DATABASE_URL: databaseUrl,
    MONGODB_URI: mongoUri,
    BETTER_AUTH_SECRET: AUTH_SECRET,
    MAIL_ENCRYPTION_KEY: 'compare-only-mail-encryption-key-000',
    AI_ENCRYPTION_KEY: 'compare-only-ai-encryption-key-00000',
    UPLOAD_SERVER_SECRET: CRON_SECRET,
    UPLOAD_SERVER_URL: 'https://upload.example.test',
    UPLOAD_DIRECTORY: resolve(CACHE_DIR, 'uploads'),
    GITHUB_CLIENT_ID: 'compare-github-id',
    GITHUB_CLIENT_SECRET: 'compare-github-secret',
    GOOGLE_CLIENT_ID: 'compare-google-id',
    GOOGLE_CLIENT_SECRET: 'compare-google-secret',
    SPOTIFY_CLIENT_ID: 'compare-spotify-id',
    SPOTIFY_CLIENT_SECRET: 'compare-spotify-secret',
    KMA_API_KEY: 'compare-kma-key',
    R2_END_POINT: `http://127.0.0.1:${upstreamPort}/r2`,
    R2_ACCESS_KEY_ID: 'compare-r2-id',
    R2_SECRET_ACCESS_KEY: 'compare-r2-secret',
    R2_BUCKET: 'compare-bucket',
    UPSTREAM_ORIGIN: `http://127.0.0.1:${upstreamPort}`,
})

export const createServerEnv = (side: Side) => {
    const { port, upstreamPort, database, redisIndex } = SIDE_CONFIG[side]
    return {
        ...createEnvironment({
            port,
            upstreamPort,
            databaseUrl: `mysql://${database}:${MYSQL_ROOT_PASSWORD}@127.0.0.1:${MYSQL_PORT}/${database}`,
            mongoUri: getMongoUri(side),
        }),
        NODE_ENV: 'production',
        REDIS_URL: `redis://127.0.0.1:${REDIS_PORT}/${redisIndex}`,
    }
}
