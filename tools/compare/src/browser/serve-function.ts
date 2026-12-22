import { createServer } from 'node:http'
import { resolve } from 'node:path'
import { Readable } from 'node:stream'

/** Serves an app that is written as a function of a request, the way its host does in production. */
const [bundle, port] = process.argv.slice(2)
if (!bundle || !port) throw new Error('실행할 파일과 포트가 필요합니다')

const { default: app }: { default: { fetch: (request: Request) => Response | Promise<Response> } } = await import(resolve(bundle))

createServer(async (incoming, outgoing) => {
    const headers = Object.entries(incoming.headers).flatMap(([name, value]) =>
        typeof value === 'string' ? [[name, value] satisfies [string, string]] : [],
    )
    const response = await app.fetch(new Request(`https://${incoming.headers.host}${incoming.url}`, { method: incoming.method, headers }))
    outgoing.writeHead(response.status, { ...Object.fromEntries(response.headers), 'set-cookie': response.headers.getSetCookie() })
    if (!response.body) return outgoing.end()
    Readable.fromWeb(response.body).pipe(outgoing)
}).listen(Number(port), '127.0.0.1')
