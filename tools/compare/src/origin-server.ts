import { resolve } from 'node:path'
import { MISSING_CONTENT_TYPE_HEADER, PLATFORM_CACHE_CONTROL } from './platform'

const bundlePath = process.env.ORIGIN_BUNDLE
if (!bundlePath) throw new Error('ORIGIN_BUNDLE 이 필요합니다')

const { default: hub }: { default: { fetch: (request: Request) => Response | Promise<Response> } } = await import(resolve(bundlePath))

Bun.serve({
    hostname: '127.0.0.1',
    port: Number(process.env.PORT),
    idleTimeout: 60,
    fetch: async (request) => {
        const response = await hub.fetch(request)
        const headers = new Headers(response.headers)
        if (!headers.has('cache-control')) headers.set('cache-control', PLATFORM_CACHE_CONTROL)
        if (!headers.has('content-type')) headers.set(MISSING_CONTENT_TYPE_HEADER, '1')
        return new Response(response.body, { status: response.status, headers })
    },
})
