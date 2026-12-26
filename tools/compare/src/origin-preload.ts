const upstreamOrigin = process.env.UPSTREAM_ORIGIN
if (!upstreamOrigin) throw new Error('UPSTREAM_ORIGIN 이 필요합니다')

const LOCAL_HOSTNAMES = new Set(['127.0.0.1', 'localhost'])
/** Where an app that only knows its account finds its files. */
const STORAGE_DOMAIN = '.r2.cloudflarestorage.com'
const originalFetch = globalThis.fetch

const redirectedFetch = async (input: string | URL | Request, init?: RequestInit) => {
    const request = input instanceof Request ? new Request(input, init) : new Request(String(input), init)
    const url = new URL(request.url)
    if (LOCAL_HOSTNAMES.has(url.hostname)) return originalFetch(request)
    if (url.hostname.endsWith(STORAGE_DOMAIN)) return originalFetch(new Request(`${upstreamOrigin}/r2${url.pathname}${url.search}`, request))
    return originalFetch(new Request(`${upstreamOrigin}/${url.host}${url.pathname}${url.search}`, request))
}

globalThis.fetch = Object.assign(redirectedFetch, { preconnect: originalFetch.preconnect })
