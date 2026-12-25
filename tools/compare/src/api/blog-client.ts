import type { Actor } from '../session'
import type { ApiRequest } from './request'
import type { Hub } from './server'

type Body<T> = {
    data: T
    pagination?: { page: number; limit: number; total: number; totalPages: number }
    error?: { code: string; fields?: { path: string; reason: string; limit?: number }[] }
}

/** Sends requests to the blog and reads their envelope. */
export const createBlogClient = (getHub: () => Hub) => {
    const send = async <T>(method: string, path: string, options: Omit<ApiRequest, 'method'> = {}) => {
        const { status, json, text } = await getHub().request(`/api/blog${path}`, { method, ...options })
        const { data, pagination, error } = json as Body<T>
        return { status, data, pagination, code: error?.code, fields: error?.fields, text }
    }
    const as =
        (actor: Actor) =>
        async <T>(method: string, path: string, json?: unknown) =>
            send<T>(method, path, { actor, ...(json === undefined ? {} : { json }) })
    return { send, asEditor: as('editor'), asAdmin: as('admin'), asUser: as('user'), asOther: as('other') }
}

/** Waits until requests are held up by locks in the database of the tests. Others may be waiting in theirs. */
export const waitForLocks = async ({ sql, waitFor }: Hub, count = 1) =>
    waitFor(async () => {
        const [row]: { waiting: number | string }[] = await sql`
            SELECT COUNT(DISTINCT locks.THREAD_ID) AS waiting
            FROM performance_schema.data_lock_waits AS waits
            JOIN performance_schema.data_locks AS locks ON locks.ENGINE_LOCK_ID = waits.REQUESTING_ENGINE_LOCK_ID
            WHERE locks.OBJECT_SCHEMA = DATABASE()`
        return Number(row?.waiting) >= count || undefined
    })
