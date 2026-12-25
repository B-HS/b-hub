import type { Actor } from '../session'
import { CONSOLE_ORIGIN, type ApiRequest } from './request'
import type { Hub } from './server'

const ADMIN = '/api/mail/admin'

type InvalidField = { path: string; reason: string; limit?: number }
type Body<T> = { data: T; error?: { code: string; fields?: InvalidField[] }; pagination?: { total: number } }

/** Sends requests as somebody with a mailbox, and as the administrator from the site for managing the hub. */
export const createCalls = (getHub: () => Hub) => {
    const call = async <T>(path: string, request: ApiRequest) => {
        const { status, json, text } = await getHub().request(path, request)
        const { data, error, pagination } = json as Body<T>
        return { status, data, text, code: error?.code, fields: error?.fields, total: pagination?.total }
    }
    return {
        get: async <T>(path: string, actor: Actor = 'user') => call<T>(path, { actor }),
        send: async <T>(method: string, path: string, json?: unknown, actor: Actor = 'user') => call<T>(path, { method, actor, json }),
        post: async <T>(path: string, json?: unknown, actor: Actor = 'user') => call<T>(path, { method: 'POST', actor, json }),
        manage: async <T>(path: string, method = 'GET', json?: unknown) =>
            call<T>(`${ADMIN}${path}`, { method, actor: 'admin', origin: CONSOLE_ORIGIN, json }),
    }
}
