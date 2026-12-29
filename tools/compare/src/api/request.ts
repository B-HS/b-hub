import { createSessionCookie, type Actor } from '../session'

/** The site with the pages for managing the hub. */
export const CONSOLE_ORIGIN = 'https://gumyo.net'
export const BLOG_ORIGIN = 'https://blog.gumyo.net'
export const FOREIGN_ORIGIN = 'https://evil.example'

const HOSTS_PER_SUBNET = 250
/** Answers that go on for as long as somebody listens. Only their beginning is read. */
const ENDLESS = ['/api/memo/events']

export type ApiRequest = {
    method?: string
    /** Whose session the request has. */
    actor?: Actor
    /** The site that sends the request. Servers leave it out. */
    origin?: string
    json?: unknown
    body?: string
    headers?: Record<string, string>
}

export type ApiResponse = {
    status: number
    headers: Headers
    cookies: string[]
    text: string
    /** The parsed body, or nothing if it is not JSON. */
    json: unknown
}

const parseJson = (text: string): unknown => {
    try {
        return JSON.parse(text)
    } catch {
        return undefined
    }
}

const readBeginning = async (response: Response) => {
    const reader = response.body?.getReader()
    const { value } = (await reader?.read()) ?? {}
    await reader?.cancel()
    return new TextDecoder().decode(value)
}

/** Sends requests from a different address each time, so that they do not use up the quota of one visitor. */
export const createRequest = (baseUrl: string) => {
    const state = { requests: 0 }
    return async (path: string, { method = 'GET', actor, origin, json, body, headers = {} }: ApiRequest = {}): Promise<ApiResponse> => {
        state.requests += 1
        const response = await fetch(`${baseUrl}${path}`, {
            method,
            redirect: 'manual',
            headers: {
                'x-forwarded-for': `198.18.${Math.floor(state.requests / HOSTS_PER_SUBNET)}.${(state.requests % HOSTS_PER_SUBNET) + 1}`,
                ...(json === undefined ? {} : { 'content-type': 'application/json' }),
                ...(actor ? { cookie: createSessionCookie(actor) } : {}),
                ...(origin ? { origin } : {}),
                ...headers,
            },
            body: json === undefined ? body : JSON.stringify(json),
        })
        const isEndless = response.ok && ENDLESS.some((endless) => path.startsWith(endless))
        const text = await (isEndless ? readBeginning(response) : response.text())
        return { status: response.status, headers: response.headers, cookies: response.headers.getSetCookie(), text, json: parseJson(text) }
    }
}

export type SendRequest = ReturnType<typeof createRequest>
