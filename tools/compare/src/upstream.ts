import { SIDE_CONFIG, type Side } from './config'
import type { UpstreamFixture } from './types'

const UNEXPECTED_UPSTREAM_STATUS = 599

export const createUpstreamServer = (side: Side, fixtures: UpstreamFixture[]) => {
    const state = { requests: [] as string[] }

    const server = Bun.serve({
        hostname: '127.0.0.1',
        port: SIDE_CONFIG[side].upstreamPort,
        fetch: async (request) => {
            const url = new URL(request.url)
            const target = `${request.method} ${url.pathname}${url.search}`
            state.requests = [...state.requests, `${target} ${await request.text()}`.trimEnd()]
            const fixture = fixtures.find(({ match }) => target.startsWith(match))
            if (!fixture) return new Response(`예상하지 않은 외부 요청: ${target}`, { status: UNEXPECTED_UPSTREAM_STATUS })
            return new Response(fixture.body, { status: fixture.status ?? 200, headers: fixture.headers ?? { 'content-type': 'application/json' } })
        },
    })

    const takeRequests = () => {
        const { requests } = state
        state.requests = []
        return requests
    }

    return { takeRequests, stop: () => server.stop(true) }
}
