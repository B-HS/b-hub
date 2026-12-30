import type { SQL } from 'bun'
import type { Endpoint } from '../endpoints'
import type { Visitor } from '../roles'

/** The roles that a permission can be given to. */
export type StaffRole = 'admin' | 'editor' | 'operator'

/** How the visitors of an application show who they are, where that is not the cookie of the hub and a site that the hub trusts. */
export type AppVisitors = {
    /** The site of the application. Its own pages send this with every request. */
    origin: string
    /** What a request of somebody has who signed in, such as a cookie or a token. Nobody asks for the headers of `nobody`. */
    createHeaders: (visitor: Exclude<Visitor, 'nobody'>) => Record<string, string>
    /** Stores the sessions that these headers name. It runs before every request, because endpoints may end them. */
    restoreSessions?: (sql: SQL) => Promise<unknown>
}

/** An endpoint that the original does not have, with what its tests need to know. */
export type HubEndpoint = Endpoint & {
    /**
     * `key` stands for endpoints that never look at a session. An empty list is for those that name somebody in their address and only
     * answer that one, so that no role helps.
     */
    access: 'public' | 'login' | 'key' | StaffRole[]
    /** Sites below the cookie domain that manage this part of the hub themselves, such as `blog`. */
    sites?: string[]
    /**
     * A request for something that belongs to the administrator. A normal user sends it and must not get anywhere.
     * Every endpoint for signed-in users needs one. Lists without a parameter are asked for at their own address with the status
     * 200, and must show the user something else than the administrator. `none` states that the endpoint neither shows nor changes
     * what belongs to anybody.
     */
    foreign?: ForeignRequest | 'none'
    /** Missing for endpoints of the hub itself, and for those that look at nobody. */
    visitors?: AppVisitors
    /** Needs something that the tests do not have, such as a storage of its own. Whoever may use it hears of a failure of the server instead. */
    isUnavailable?: boolean
    /** Only there to say 405 to whoever is let in, because a protocol asks for that. */
    isMethodRefused?: boolean
    /** Answers everybody alike and may stay in shared caches, whoever asks. */
    isCacheable?: boolean
}

export type ForeignRequest = {
    path: string
    json?: Record<string, unknown> | unknown[]
    /** What the endpoint asks for before it looks at anything, such as `if-match`. */
    headers?: Record<string, string>
    /** What strangers hear. Lists, and endpoints for several things at once, answer with 200. */
    status?: number
    /** Why even the owner is refused here, such as a mail server that the tests do not have. */
    ownerIsRefused?: string
}
