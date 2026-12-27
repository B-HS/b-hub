import { SIDE_CONFIG, type Side } from '../config'
import { APP_NAMES, IMAGE_HOST, UPLOAD_URL, getApp } from './apps'

export const GATEWAY_PORT = 9443
export const UPLOAD_PORT = 19405
const API_HOST = 'api.gumyo.net'
const VISITOR_NETWORK = '203.0.113'
const MAX_VISITORS = 250
const HOP_HEADERS = ['connection', 'keep-alive', 'transfer-encoding', 'upgrade']
const GITHUB_HOST = 'github.com'
const GOOGLE_HOST = 'accounts.google.com'
const IDLE_TIMEOUT_SECONDS = 120
/** Pictures of the seed data that nobody uploaded. */
const PICTURE_HOSTS = ['example.test', 'lh3.googleusercontent.com', 'www.google.com']
const STYLE_HOST = 'fonts.googleapis.com'
const PLACEHOLDER = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64')
/** Browsers get signed addresses of the object store. The policies of the frontends only accept its real host. */
const STORAGE_HOST = 'compare.r2.cloudflarestorage.com'
const JSON_CONTENT_TYPE = 'application/json'
const createPlaceholder = () => new Response(PLACEHOLDER, { headers: { 'content-type': 'image/png' } })

export type HubCall = { method: string; path: string; status: number; from: 'browser' | 'server' }

/** Stands in for nginx, the image network and the sign-in pages of GitHub and Google. */
export const startGateway = (side: Side, { certificate, key }: { certificate: string; key: string }) => {
    const { port, upstreamPort } = SIDE_CONFIG[side]
    const state = { calls: [] as HubCall[], githubCode: 'admin', googleCode: 'google', visitor: 1 }
    const targets = new Map<string, string>([
        [API_HOST, `http://127.0.0.1:${port}`],
        [IMAGE_HOST, `http://127.0.0.1:${upstreamPort}/r2/compare-bucket`],
        [STORAGE_HOST, `http://127.0.0.1:${upstreamPort}/r2`],
        // The new hub receives files itself.
        [new URL(UPLOAD_URL).host, `http://127.0.0.1:${side === 'origin' ? UPLOAD_PORT : port}`],
        ...APP_NAMES.map((name) => [getApp(name).host, `http://127.0.0.1:${getApp(name).port}`] as const),
    ])

    const grantAccess = (url: URL, code: string) => {
        const callback = new URL(url.searchParams.get('redirect_uri') ?? '')
        callback.searchParams.set('code', code)
        callback.searchParams.set('state', url.searchParams.get('state') ?? '')
        return Response.redirect(callback.toString(), 302)
    }

    const forward = async (request: Request, host: string, url: URL) => {
        const target = targets.get(host)
        if (!target) return new Response(`모르는 주소: ${host}`, { status: 502 })
        const headers = new Headers(request.headers)
        for (const name of HOP_HEADERS) headers.delete(name)
        const isServerCall = !headers.has('sec-fetch-mode') || headers.get('sec-fetch-site') === null
        headers.set('host', host)
        if (host === API_HOST) headers.set('accept-encoding', 'identity')
        headers.set('x-forwarded-host', host)
        headers.set('x-forwarded-proto', 'https')
        headers.set('x-forwarded-for', `${VISITOR_NETWORK}.${state.visitor}`)
        const response = await fetch(`${target}${url.pathname}${url.search}`, {
            method: request.method,
            headers,
            body: request.body,
            redirect: 'manual',
            decompress: false,
            signal: request.signal,
        })
        if (host === IMAGE_HOST && response.status === 404) return createPlaceholder()
        if (host === API_HOST) {
            state.calls.push({
                method: request.method,
                path: `${url.pathname}${url.search}`,
                status: response.status,
                from: isServerCall ? 'server' : 'browser',
            })
        }
        const answered = new Headers(response.headers)
        for (const name of HOP_HEADERS) answered.delete(name)
        if (host !== API_HOST || !response.headers.get('content-type')?.includes(JSON_CONTENT_TYPE)) {
            return new Response(response.body, { status: response.status, headers: answered })
        }
        const text = (await response.text()).replaceAll(`http://127.0.0.1:${upstreamPort}/r2`, `https://${STORAGE_HOST}`)
        answered.delete('content-length')
        return new Response(text, { status: response.status, headers: answered })
    }

    const server = Bun.serve({
        hostname: '127.0.0.1',
        port: GATEWAY_PORT,
        idleTimeout: IDLE_TIMEOUT_SECONDS,
        tls: { cert: Bun.file(certificate), key: Bun.file(key) },
        maxRequestBodySize: Number.MAX_SAFE_INTEGER,
        fetch: async (request) => {
            const url = new URL(request.url)
            const host = (request.headers.get('host') ?? url.host).replace(/:\d+$/, '')
            if (host === GITHUB_HOST) return grantAccess(url, state.githubCode)
            if (PICTURE_HOSTS.includes(host)) return createPlaceholder()
            if (host === STYLE_HOST) return new Response('', { headers: { 'content-type': 'text/css' } })
            if (host === GOOGLE_HOST) return grantAccess(url, state.googleCode)
            return forward(request, host, url)
        },
        error: (error) => new Response(`게이트웨이 오류: ${error.message}`, { status: 502 }),
    })

    const takeCalls = () => {
        const { calls } = state
        state.calls = []
        return calls
    }

    return {
        takeCalls,
        hasAnswered: (pattern: RegExp) => state.calls.some(({ method, path, status }) => pattern.test(`${status} ${method} ${path}`)),
        /** The hub counts requests per address. A test is far quicker than a person, so every scenario comes from its own address. */
        welcomeVisitor: () => {
            state.visitor = (state.visitor % MAX_VISITORS) + 1
        },
        /** Chooses the account that GitHub and Google report for the next sign-in. */
        chooseAccounts: ({ github = state.githubCode, google = state.googleCode }: { github?: string; google?: string }) => {
            state.githubCode = github
            state.googleCode = google
        },
        stop: () => server.stop(true),
    }
}

export type Gateway = ReturnType<typeof startGateway>
