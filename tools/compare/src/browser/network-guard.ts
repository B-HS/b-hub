import net from 'node:net'

/**
 * Loaded into every Node.js process of the frontends. It sends connections for the production names to the local gateway and
 * refuses all others, so that a test can never reach a real server.
 */
const GATEWAY_PORT = Number(process.env.GATEWAY_PORT)
const LOCAL_HOSTS = new Set(['localhost', '127.0.0.1', '::1'])
const OWN_DOMAIN = '.gumyo.net'

type Target = { host?: unknown; hostname?: unknown; port?: unknown; path?: unknown }

const isTarget = (value: unknown): value is Target => typeof value === 'object' && value !== null && !Array.isArray(value)

const redirect = (target: Target) => {
    const host = String(target.host ?? target.hostname ?? 'localhost')
    if (target.path && target.port === undefined) return
    if (LOCAL_HOSTS.has(host)) return
    if (!host.endsWith(OWN_DOMAIN)) throw new Error(`시험 중에는 외부에 접속할 수 없습니다: ${host}`)
    target.host = '127.0.0.1'
    target.port = GATEWAY_PORT
}

net.Socket.prototype.connect = new Proxy(net.Socket.prototype.connect, {
    apply: (connect, socket, args: unknown[]) => {
        const first: unknown = args[0]
        const target = Array.isArray(first) ? first[0] : first
        if (isTarget(target)) redirect(target)
        return Reflect.apply(connect, socket, args)
    },
})
