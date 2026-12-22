import { browser } from './state'

const SIMPLE_METHODS = new Set(['GET', 'HEAD', 'POST'])
const SIMPLE_CONTENT_TYPES = ['application/x-www-form-urlencoded', 'multipart/form-data', 'text/plain']
const originalFetch = globalThis.fetch

const checkCors = (response: Response, step: string) => {
    const isAllowed =
        response.headers.get('access-control-allow-origin') === browser.origin && response.headers.get('access-control-allow-credentials') === 'true'
    if (!isAllowed) throw new TypeError(`CORS: ${step} 응답을 브라우저가 막는다`)
}

const askPermission = async (request: Request) => {
    const contentType = request.headers.get('content-type')
    const isSimpleType = !contentType || SIMPLE_CONTENT_TYPES.some((type) => contentType.startsWith(type))
    if (SIMPLE_METHODS.has(request.method) && isSimpleType) return
    const headers = {
        origin: browser.origin,
        'access-control-request-method': request.method,
        ...(isSimpleType ? {} : { 'access-control-request-headers': 'content-type' }),
    }
    const response = await originalFetch(request.url, { method: 'OPTIONS', headers })
    checkCors(response, '사전 요청')
    const allowedMethods = response.headers.get('access-control-allow-methods')?.split(/,\s*/) ?? []
    const allowedHeaders = response.headers.get('access-control-allow-headers')?.toLowerCase().split(/,\s*/) ?? []
    if (!SIMPLE_METHODS.has(request.method) && !allowedMethods.includes(request.method)) throw new TypeError(`CORS: ${request.method} 를 쓸 수 없다`)
    if (!isSimpleType && !allowedHeaders.includes('content-type')) throw new TypeError('CORS: content-type 을 보낼 수 없다')
}

/** Sends requests like a browser on the site of the consumer would, including the checks that browsers make. */
export const installBrowserFetch = () => {
    const browserFetch = async (input: string | URL | Request, init?: RequestInit) => {
        const request = input instanceof Request ? new Request(input, init) : new Request(new URL(String(input), browser.apiUrl).href, init)
        if (!request.url.startsWith(browser.apiUrl)) return Response.json({ success: true, url: 'https://upload.example.test/file' })
        const isFromServer = request.headers.has('cookie') || init?.credentials !== 'include'
        if (isFromServer) return originalFetch(request)
        await askPermission(request)
        request.headers.set('origin', browser.origin)
        if (browser.cookie) request.headers.set('cookie', browser.cookie)
        const response = await originalFetch(request)
        checkCors(response, request.method)
        return response
    }
    globalThis.fetch = Object.assign(browserFetch, { preconnect: originalFetch.preconnect })
}
