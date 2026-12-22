import { resolve } from 'node:path'
import { REPOSITORY_DIR } from './config'
import { resetDatabases } from './database'
import { readEndpoints, toSamplePath } from './endpoints'
import { buildOrigin, startServer } from './servers'

const UPDATE_DOCS_FLAG = '--update-docs'
const UNKNOWN_METHOD = 'LINK'
const METHOD_NOT_ALLOWED = 405
const UNKNOWN_PATH = '/nowhere/at/all'
const LEFT_OUT = new Set(['GET /swagger'])

await resetDatabases()
await buildOrigin()
const [origin, rust] = await Promise.all([startServer('origin'), startServer('rust')])

const request = async (method: string, path: string) => {
    const response = await fetch(`${rust.baseUrl}${path}`, { method, redirect: 'manual' })
    return { status: response.status, allowed: response.headers.get('allow')?.split(',') ?? [], body: await response.text() }
}

try {
    if (process.argv.includes(UPDATE_DOCS_FLAG)) {
        const description = await (await fetch(`${origin.baseUrl}/docs`)).text()
        await Bun.write(resolve(REPOSITORY_DIR, 'assets/openapi.json'), description)
    }
    const nowhere = await request('GET', UNKNOWN_PATH)
    const isServed = async (method: string, path: string) => {
        const probe = await request(UNKNOWN_METHOD, path)
        if (probe.status === METHOD_NOT_ALLOWED && probe.allowed.length > 0) return probe.allowed.includes(method)
        const answer = await request(method, path)
        return answer.status !== METHOD_NOT_ALLOWED && answer.body !== nowhere.body
    }

    const endpoints = await readEndpoints(origin.baseUrl)
    const missing: string[] = []
    for (const { method, path } of endpoints) {
        const name = `${method} ${path}`
        if (!LEFT_OUT.has(name) && !(await isServed(method, toSamplePath(path)))) missing.push(name)
    }
    process.stdout.write(`원본 엔드포인트 ${endpoints.length}개 중 Rust 에 없는 것 ${missing.length}개, 일부러 뺀 것 ${LEFT_OUT.size}개\n`)
    process.stdout.write(missing.map((endpoint) => `  ${endpoint}\n`).join(''))
    process.exitCode = missing.length > 0 ? 1 : 0
} finally {
    await Promise.all([origin.stop(), rust.stop()])
}
