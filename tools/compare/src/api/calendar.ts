import type { Actor } from '../session'
import { CONSOLE_ORIGIN } from './request'
import type { Hub } from './server'

export const EVENTS = '/api/calendar/events'
export const GROUPS = '/api/calendar/groups'
export const SUBSCRIPTION = '/api/calendar/subscription'
/** The calendar of the normal user, as applications on a phone see it. */
export const CALDAV = '/caldav/caldav-token-user/default'

export type Event = {
    id: string
    uid: string
    title: string
    startDate: string
    endDate: string
    startTime?: string
    endTime?: string
    status?: string
    isAllDay: boolean
    groupId: string | null
    color?: string
    sequence: number
    rrule?: Record<string, unknown>
    createdAt: string
    updatedAt: string
}
export type Occurrence = Event & { occurrenceId: string; occurrenceDate: string }
export type InvalidField = { path: string; reason: string; limit?: number }
export type Pagination = { page: number; limit: number; total: number; totalPages: number }

type Answer<T> = { status: number; data: T; pagination?: Pagination; code?: string; fields?: InvalidField[] }
type Body<T> = { data: T; pagination?: Pagination; error?: { code: string; fields?: InvalidField[] } }

/** Sends requests of a user and takes the envelope off the answers. */
export const createClient =
    (getHub: () => Hub, defaultActor: Actor = 'user') =>
    async <T = unknown>(method: string, path: string, json?: unknown, actor: Actor = defaultActor): Promise<Answer<T>> => {
        const response = await getHub().request(path, { method, actor, origin: CONSOLE_ORIGIN, json })
        const { data, pagination, error } = (response.json ?? {}) as Body<T>
        return {
            status: response.status,
            data,
            ...(pagination ? { pagination } : {}),
            ...(error ? { code: error.code, ...(error.fields ? { fields: error.fields } : {}) } : {}),
        }
    }

export type Client = ReturnType<typeof createClient>

/** Counts the requests that wait for another one, or for a test, to finish what it is changing. */
export const countWaiting = async ({ sql }: Hub) => {
    const [row]: { total: number | string }[] = await sql`
        SELECT COUNT(DISTINCT waits.REQUESTING_THREAD_ID) AS total
        FROM performance_schema.data_lock_waits AS waits
        JOIN performance_schema.data_locks AS locks ON locks.ENGINE_LOCK_ID = waits.REQUESTING_ENGINE_LOCK_ID
        WHERE locks.OBJECT_SCHEMA = DATABASE()`
    return Number(row?.total)
}

const DAV_NAMESPACES = 'xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/"'

/** What an application on a phone does to keep its copy of the calendar up to date. */
export const createPhone = (getHub: () => Hub) => {
    const send = async (method: string, path: string, body?: string) => getHub().request(path, { method, ...(body === undefined ? {} : { body }) })
    const describe = async (path = `${CALDAV}/`) =>
        (await send('PROPFIND', path, `<D:propfind ${DAV_NAMESPACES}><D:prop><D:displayname/><CS:getctag/></D:prop></D:propfind>`)).text
    const readVersion = async () => /getctag>([^<]+)</.exec(await describe())?.[1] ?? ''

    /** Asks what has changed since a version, and tells changed events from deleted ones. */
    const synchronize = async (version: string) => {
        const token = `<D:sync-token>http://b-calendar/sync/${version}</D:sync-token>`
        const { text } = await send(
            'REPORT',
            `${CALDAV}/`,
            `<D:sync-collection ${DAV_NAMESPACES}>${token}<D:prop><D:getetag/></D:prop></D:sync-collection>`,
        )
        const responses = text.match(/<D:response>.*?<\/D:response>/gs) ?? []
        const uids = (isDeleted: boolean) =>
            responses
                .filter((response) => response.includes('404 Not Found') === isDeleted)
                .map((response) => /default\/([^<]+)\.ics</.exec(response)?.[1] ?? '')
                .toSorted()
        return { changed: uids(false), deleted: uids(true) }
    }
    const download = async (uid: string) => (await send('GET', `${CALDAV}/${shorten(uid)}.ics`)).text
    const upload = async (uid: string, ics: string) => (await send('PUT', `${CALDAV}/${shorten(uid)}.ics`, ics)).status
    return { describe, readVersion, synchronize, download, upload }
}

/** Addresses only contain the first part of an identifier. */
export const shorten = (uid: string) => uid.split('@')[0] ?? ''

export const createIcs = (...properties: string[]) =>
    ['BEGIN:VCALENDAR', 'VERSION:2.0', 'BEGIN:VEVENT', ...properties, 'END:VEVENT', 'END:VCALENDAR', ''].join('\r\n')
