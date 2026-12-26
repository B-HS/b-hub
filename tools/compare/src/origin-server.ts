import { resolve } from 'node:path'
import { ROUTES_PATH, finishResponse } from './platform'

const bundlePath = process.env.ORIGIN_BUNDLE
if (!bundlePath) throw new Error('ORIGIN_BUNDLE 이 필요합니다')

type Hub = { fetch: (request: Request) => Response | Promise<Response>; routes?: { method: string; path: string }[] }

const { default: hub }: { default: Hub } = await import(resolve(bundlePath))

Bun.serve({
    hostname: '127.0.0.1',
    port: Number(process.env.PORT),
    idleTimeout: 60,
    fetch: async (request) => {
        if (new URL(request.url).pathname === ROUTES_PATH) return Response.json(hub.routes?.map(({ method, path }) => ({ method, path })) ?? [])
        return finishResponse(await hub.fetch(request))
    },
})
