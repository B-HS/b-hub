import { SUITES } from '../cases'
import { createDatabaseReader, resetDatabases } from '../database'
import { buildOrigin, startServer } from '../servers'
import { createSessionCookie, isActor } from '../session'
import type { CompareApp } from './types'

/** The original hub, which the new one replaces at the same addresses and with the same tables. */
export const hubApp: CompareApp = {
    name: 'hub',
    suites: SUITES,
    prepare: buildOrigin,
    reset: async () => resetDatabases(),
    startServer,
    createReader: (_, side) => createDatabaseReader(side),
    signIn: (visitor) => {
        if (!isActor(visitor)) throw new Error(`시드에 없는 사용자입니다: ${visitor}`)
        return { cookie: createSessionCookie(visitor) }
    },
    toHubPath: (path) => path,
}
