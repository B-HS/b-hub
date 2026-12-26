import { resolve } from 'node:path'
import { SITES_ORIGIN } from '../../origins'
import { createOriginApp } from '../create-app'
import { publicSuite } from './cases/public'

const LARGEST_PLAIN_NUMBER = 0xffffffff
/** Numbers that need more than four bytes come as text from MySQL. */
const writeLargeNumbers = (row: Record<string, unknown>) =>
    Object.fromEntries(
        Object.entries(row).map(([column, value]) => [column, typeof value === 'number' && value > LARGEST_PLAIN_NUMBER ? String(value) : value]),
    )

export const luckApp = createOriginApp({
    name: 'luck',
    origin: SITES_ORIGIN,
    server: { kind: 'next-routes', routes: 'src/app/sites/luck' },
    environment: ({ databaseUrl }) => ({ LUCK_TURSO_DATABASE_URL: databaseUrl }),
    database: { kind: 'sqlite', migrations: 'drizzle/luck', seeds: [resolve(import.meta.dir, 'seed.sql')] },
    tables: { episodes: {}, lotto_results: { name: 'luck_results', convert: writeLargeNumbers } },
    hub: { seeds: [resolve(import.meta.dir, 'hub-seed.sql')] },
    signIn: () => ({}),
    suites: [publicSuite],
})
