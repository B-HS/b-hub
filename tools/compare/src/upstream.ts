import { SIDE_CONFIG, type Side } from './config'
import { describeMail } from './mail-message'
import type { UpstreamFixture } from './types'

const UNEXPECTED_UPSTREAM_STATUS = 599
const STORAGE_PATH = '/r2/'
const STORAGE_LIST_PATTERN = /^\/r2\/[^/]+\/?$/
const GZIP_CONTENT_TYPE = 'application/gzip'

type StoredObject = { body: Uint8Array<ArrayBuffer>; contentType: string }

const createListXml = (keys: string[]) =>
    `<?xml version="1.0" encoding="UTF-8"?><ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Name>compare-bucket</Name><IsTruncated>false</IsTruncated><KeyCount>${keys.length}</KeyCount><MaxKeys>1000</MaxKeys>${keys
        .map(
            (key) =>
                `<Contents><Key>${key}</Key><LastModified>2026-01-01T00:00:00.000Z</LastModified><ETag>&quot;e&quot;</ETag><Size>1</Size><StorageClass>STANDARD</StorageClass></Contents>`,
        )
        .join('')}</ListBucketResult>`

const describeBody = (body: Uint8Array<ArrayBuffer>, contentType: string) => {
    if (body.length === 0) return ''
    if (contentType === GZIP_CONTENT_TYPE) return new TextDecoder().decode(Bun.gunzipSync(body))
    return `${body.length}:${Bun.SHA256.hash(body, 'hex')}`
}

const sortKeys = (value: unknown): unknown => {
    if (Array.isArray(value)) return value.map(sortKeys)
    if (typeof value !== 'object' || value === null) return value
    return Object.fromEntries(
        Object.entries(value)
            .toSorted(([left], [right]) => left.localeCompare(right))
            .map(([key, child]) => [key, sortKeys(child)]),
    )
}

const canonicalizeText = (text: string) => {
    try {
        return JSON.stringify(sortKeys(JSON.parse(text)))
    } catch {
        return text
    }
}

const LABEL_CHANGES_PATTERN = /\/messages\/batchModify$/
const SENT_MESSAGE_PATTERN = /\/messages\/send$/

const describeRequest = async (method: string, path: string, text: string) => {
    if (LABEL_CHANGES_PATTERN.test(path)) {
        const { ids, ...changes }: { ids: string[] } = JSON.parse(text)
        return ids.map((id) => `${method} ${path.replace('batchModify', `${id}/modify`)} ${canonicalizeText(JSON.stringify(changes))}`)
    }
    if (SENT_MESSAGE_PATTERN.test(path)) {
        const { raw, ...rest }: { raw: string } = JSON.parse(text)
        return [`${method} ${path} ${JSON.stringify({ ...rest, message: await describeMail(Buffer.from(raw, 'base64url')) })}`]
    }
    return [`${method} ${path} ${canonicalizeText(text)}`.trimEnd()]
}

export const createUpstreamServer = (side: Side, fixtures: UpstreamFixture[]) => createUpstreamServerAt(SIDE_CONFIG[side].upstreamPort, fixtures)

/** The storage works like the real one unless a fixture answers in its place, for example with a failure. */
export const createUpstreamServerAt = (port: number, fixtures: UpstreamFixture[]) => {
    const state = { requests: [] as string[], objects: new Map<string, StoredObject>() }

    const findAnswer = async (requestLine: string) => {
        const fixture = fixtures.find(({ match }) => match.test(requestLine))
        if (!fixture) return undefined
        await fixture.hold?.()
        return new Response(fixture.body, { status: fixture.status ?? 200, headers: fixture.headers ?? { 'content-type': 'application/json' } })
    }

    const handleStorage = async (request: Request, url: URL) => {
        const body = new Uint8Array(await request.arrayBuffer())
        const contentType = request.headers.get('content-type') ?? ''
        const prefix = url.searchParams.get('prefix')
        const target = [request.method, url.pathname, prefix ?? '', contentType, describeBody(body, contentType)].filter(Boolean).join(' ')
        state.requests = [...state.requests, target]
        const answer = await findAnswer(`${request.method} ${url.pathname}${url.search}`)
        if (answer) return answer

        const key = decodeURIComponent(url.pathname)
        if (request.method === 'PUT') {
            state.objects.set(key, { body, contentType })
            return new Response(null, { headers: { etag: '"e"' } })
        }
        if (request.method === 'DELETE') {
            state.objects.delete(key)
            return new Response(null, { status: 204 })
        }
        if (STORAGE_LIST_PATTERN.test(url.pathname)) {
            const root = key.endsWith('/') ? key : `${key}/`
            const keys = [...state.objects.keys()].map((stored) => stored.slice(root.length)).filter((stored) => stored.startsWith(prefix ?? ''))
            return new Response(createListXml(keys.toSorted()), { headers: { 'content-type': 'application/xml' } })
        }
        const stored = state.objects.get(key)
        if (stored) return new Response(stored.body, { headers: { 'content-type': stored.contentType } })
        return new Response('<Error><Code>NoSuchKey</Code></Error>', { status: 404, headers: { 'content-type': 'application/xml' } })
    }

    const server = Bun.serve({
        hostname: '127.0.0.1',
        port,
        fetch: async (request) => {
            const url = new URL(request.url)
            if (url.pathname.startsWith(STORAGE_PATH)) return handleStorage(request, url)
            const target = `${request.method} ${url.pathname}${url.search}`
            const text = await request.text()
            const described = await describeRequest(request.method, `${url.pathname}${url.search}`, text)
            state.requests = [...state.requests, ...described]
            const requestLine = `${target}${text ? ` ${text}` : ''}`
            const token = request.headers.get('authorization')?.replace('Bearer ', '')
            const answer = await findAnswer(token ? `${requestLine}#${token}` : requestLine)
            return answer ?? new Response(`예상하지 않은 외부 요청: ${target}`, { status: UNEXPECTED_UPSTREAM_STATUS })
        },
    })

    const takeRequests = () => {
        const { requests } = state
        state.requests = []
        return requests
    }

    const record = (request: string) => {
        state.requests = [...state.requests, request]
    }

    return { record, takeRequests, stop: () => server.stop(true) }
}
