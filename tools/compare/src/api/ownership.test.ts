import { describe, expect, test } from 'bun:test'
import { OWNER_SECRETS, canNameBelongings } from '../belongings'
import { findChangedRows, type TableRows } from '../diff'
import { HUB_ENDPOINTS } from '../endpoints'
import type { ForeignRequest, HubEndpoint } from '../endpoints/types'
import { restoreSessions } from '../roles'
import { useHub, type Hub } from './server'
import { identify } from './visitors'

/** Endpoints that have been there before. They show that the test notices who owns something. */
const KNOWN_ENDPOINTS: HubEndpoint[] = [
    {
        method: 'GET',
        path: '/api/calendar/events/detail/:uid',
        access: 'login',
        foreign: { path: '/api/calendar/events/detail/admin-5' },
    },
    {
        method: 'PATCH',
        path: '/api/drive/folders/:folderId',
        access: 'login',
        foreign: { path: '/api/drive/folders/compare-folder-admin', json: { name: '이름' } },
    },
    {
        method: 'POST',
        path: '/api/mail/messages/mark-all-read',
        access: 'login',
        foreign: { path: '/api/mail/messages/mark-all-read', json: { accountId: 7 } },
    },
    { method: 'GET', path: '/api/calendar/groups', access: 'login', foreign: { path: '/api/calendar/groups', status: 200 } },
    {
        method: 'GET',
        path: '/api/drive/assets',
        access: 'login',
        foreign: { path: '/api/drive/assets?folderId=compare-folder-admin', status: 200 },
    },
]
/**
 * Everybody may change these by using the hub at all. The hub keeps the profile of a player who looks at a page that needs it, and what it
 * has answered to changes of memos, even when it refused them. What memos are searched by follows on its own a moment after somebody has
 * changed one.
 */
const IGNORED_TABLES = new Set(['session', 'rbms_play_profile', 'memo_mutation', 'memo_search'])
const NOT_FOUND = 404
const FIRST_ERROR = 400
const INTERNAL_ERROR = 500

type Attempt = ForeignRequest & Pick<HubEndpoint, 'method' | 'visitors'>
type Outcome = { status: number; text: string; changed: string[]; outgoing: string[] }

/** What is wrong if the same request does not do more for the owner. Without that it proves nothing about the stranger. */
const describeOwner = (owner: Outcome, stranger: Outcome, ownerIsRefused?: string) => {
    if (owner.status === INTERNAL_ERROR || (owner.status >= FIRST_ERROR && !ownerIsRefused)) return `주인이 거절당했다: ${owner.status} ${owner.text}`
    if (owner.status === stranger.status && owner.text === stranger.text && owner.changed.length === 0)
        return `주인도 남과 같다: ${owner.status} ${owner.text}`
    return '주인에게만 통한다'
}

const ATTEMPTS = [...KNOWN_ENDPOINTS, ...HUB_ENDPOINTS].flatMap(({ method, path, foreign, visitors }): [string, Attempt][] =>
    foreign && foreign !== 'none' ? [[`${method} ${path}`, { method, visitors, ...foreign }]] : [],
)

/** Sends the request and reports what came of it, apart from the answer itself. */
const send = async (hub: Hub, attempt: Attempt, actor: 'admin' | 'user'): Promise<Outcome> => {
    const { method, path, json, visitors } = attempt
    const { headers, ...identity } = identify(attempt, actor)
    if (visitors) await restoreSessions(hub.sql)
    await visitors?.restoreSessions?.(hub.sql)
    const before: TableRows = await hub.readTables()
    hub.takeUpstreamRequests()
    const { status, text } = await hub.request(path, {
        method,
        ...identity,
        headers: { ...headers, ...attempt.headers },
        ...(visitors ? { origin: visitors.origin } : {}),
        ...(method === 'GET' ? {} : { json: json ?? {} }),
    })
    const changes = [...findChangedRows(before, await hub.readTables())].filter(([table, rows]) => rows.length > 0 && !IGNORED_TABLES.has(table))
    return { status, text, changed: changes.map(([table]) => table), outgoing: hub.takeUpstreamRequests() }
}

test('본인 것만 여는 경로에는 남의 것을 요청하는 시험이 있거나, 받지 않는다고 적었다', () => {
    const untested = HUB_ENDPOINTS.filter((endpoint) => canNameBelongings(endpoint) && endpoint.foreign === undefined)
    expect(untested.map(({ method, path }) => `${method} ${path}`)).toEqual([])
})

describe.each(ATTEMPTS)('%s', (_, attempt) => {
    const getHub = useHub()

    test('남은 아무것도 얻거나 바꾸지 못하고, 주인에게는 같은 요청이 통한다', async () => {
        const stranger = await send(getHub(), attempt, 'user')
        const leaked = OWNER_SECRETS.filter((secret) => stranger.text.includes(secret))
        expect({ ...stranger, text: undefined, leaked }).toEqual({
            status: attempt.status ?? NOT_FOUND,
            text: undefined,
            changed: [],
            outgoing: [],
            leaked: [],
        })
        const owner = await send(getHub(), attempt, 'admin')
        expect(describeOwner(owner, stranger, attempt.ownerIsRefused)).toBe('주인에게만 통한다')
    })
})
