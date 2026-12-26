import { resolve } from 'node:path'
import type { ServerAction } from '../types'
import { ACTION_PATH, READY_PATH, finishResponse } from '../platform'
import { toResponse } from './next-errors'
import { ResponseCookies, importFromApp } from './next-modules'
import { findRoute, readRoutes } from './next-routes'
import { nextState, type NextState } from './next-state'

const METHODS = ['GET', 'HEAD', 'POST', 'PUT', 'PATCH', 'DELETE', 'OPTIONS']
const INTERNAL_ERROR_STATUS = 500
const METHOD_NOT_ALLOWED_STATUS = 405

const { ORIGIN_ROUTES, ORIGIN_HEADERS = '{}', PORT } = process.env
if (!ORIGIN_ROUTES) throw new Error('ORIGIN_ROUTES 가 필요합니다')

/** The folder that Next.js serves from the root of the site. */
const routesDirectory = resolve(ORIGIN_ROUTES)
const routes = readRoutes(routesDirectory)
if (routes.length === 0) throw new Error(`route 파일이 없습니다: ${routesDirectory}`)
const siteHeaders: Record<string, string> = JSON.parse(ORIGIN_HEADERS)

const { NextRequest } = await importFromApp<{ NextRequest: new (request: Request) => Request }>('next/server.js')

type RouteHandler = (request: Request, context: { params: Promise<unknown> }) => Promise<Response>
type RouteModule = Partial<Record<string, RouteHandler>>

const callRoute = async (request: Request): Promise<Response> => {
    const found = findRoute(routes, new URL(request.url).pathname)
    if (!found) return new Response(null, { status: 404 })
    const module: RouteModule = await import(resolve(routesDirectory, found.route.file))
    const handler = module[request.method]
    if (handler) return handler(new NextRequest(request), { params: Promise.resolve(found.parameters) })
    if (request.method === 'HEAD' && module.GET) return module.GET(new NextRequest(request), { params: Promise.resolve(found.parameters) })
    const allowed = METHODS.filter((method) => module[method] !== undefined || method === 'OPTIONS' || (method === 'HEAD' && module.GET))
    if (request.method === 'OPTIONS') return new Response(null, { status: 204, headers: { allow: allowed.toSorted().join(', ') } })
    return new Response(null, { status: METHOD_NOT_ALLOWED_STATUS })
}

const callAction = async (request: Request) => {
    const { file, name, args }: ServerAction = JSON.parse(await request.clone().text())
    const module: Record<string, (...input: unknown[]) => Promise<unknown>> = await import(resolve(process.cwd(), file))
    const action = module[name]
    if (!action) throw new Error(`${file} 에 ${name} 이 없습니다`)
    return Response.json((await action(...args)) ?? null)
}

const answer = async (request: Request) => {
    try {
        return new URL(request.url).pathname === ACTION_PATH ? await callAction(request) : await callRoute(request)
    } catch (error) {
        const response = toResponse(error)
        if (response) return response
        console.error(error)
        return new Response(null, { status: INTERNAL_ERROR_STATUS })
    }
}

/** Next.js adds the cookies that were set aside unless the answer sets one of the same name. */
const addCookies = (response: Response, { setCookies }: NextState) => {
    if (setCookies.length === 0) return response
    const collected = new Headers()
    const cookies = new ResponseCookies(collected)
    for (const input of setCookies) cookies.set(...input)
    const own = new Set(response.headers.getSetCookie().map((cookie) => cookie.split('=')[0]))
    const headers = new Headers(response.headers)
    for (const cookie of collected.getSetCookie()) if (!own.has(cookie.split('=')[0])) headers.append('set-cookie', cookie)
    return new Response(response.body, { status: response.status, headers })
}

Bun.serve({
    hostname: '127.0.0.1',
    port: Number(PORT),
    idleTimeout: 60,
    fetch: async (request) => {
        if (new URL(request.url).pathname === READY_PATH.next) return new Response('ready')
        const state: NextState = { request, setCookies: [], tasks: [] }
        const response = await nextState.run(state, async () => answer(request))
        // The comparison looks at the database next, so what comes after the answer has to be done by then.
        await Promise.allSettled(state.tasks)
        return finishResponse(addCookies(response, state), siteHeaders)
    },
})
