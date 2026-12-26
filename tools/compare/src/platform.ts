export const PLATFORM_CACHE_CONTROL = 'public, max-age=0, must-revalidate'
export const MISSING_CONTENT_TYPE_HEADER = 'x-compare-missing-content-type'

/** Adds what the platform of the original adds, and says what Bun would add on its own. */
export const finishResponse = (response: Response, added: Readonly<Record<string, string>> = {}) => {
    const headers = new Headers(response.headers)
    for (const [name, value] of Object.entries({ 'cache-control': PLATFORM_CACHE_CONTROL, ...added })) {
        if (!headers.has(name)) headers.set(name, value)
    }
    if (!headers.has('content-type')) headers.set(MISSING_CONTENT_TYPE_HEADER, '1')
    return new Response(response.body, { status: response.status, headers })
}

/** Answers once a server can be used. The second one is that of the server that runs the routes of a Next.js app. */
export const READY_PATH = { hub: '/api/health', next: '/__ready' } as const

/** Where a function that the browser calls through Next.js can be called with a plain request. */
export const ACTION_PATH = '/__action'

/** Where the server of the original lists its routes. */
export const ROUTES_PATH = '/__routes'
