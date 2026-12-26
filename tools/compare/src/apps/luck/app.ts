import { resolve } from 'node:path'
import { SITES_ORIGIN } from '../../origins'
import { createOriginApp } from '../create-app'
import { publicSuite } from './cases/public'

export const luckApp = createOriginApp({
    name: 'luck',
    origin: SITES_ORIGIN,
    server: { kind: 'next-routes', routes: 'src/app/sites/luck' },
    environment: ({ databaseUrl }) => ({ LUCK_TURSO_DATABASE_URL: databaseUrl }),
    database: { kind: 'sqlite', migrations: 'drizzle/luck', seed: resolve(import.meta.dir, 'seed.sql') },
    tables: { episodes: {}, lotto_results: { name: 'luck_results' } },
    signIn: () => ({}),
    suites: [publicSuite],
})
