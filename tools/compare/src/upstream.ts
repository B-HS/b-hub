import { SIDE_CONFIG, type Side } from './config'
import { describeMail } from './mail-message'
import type { UpstreamFixture } from './types'

const UNEXPECTED_UPSTREAM_STATUS = 599
const STORAGE_PATH = '/r2/'
/** The storage under the address of its service, which some applications are told by the name of the account. */
const STORAGE_HOST_PATTERN = /^\/[^/]+\.r2\.cloudflarestorage\.com\//
const STORAGE_LIST_PATTERN = /^\/r2\/[^/]+\/?$/
const GZIP_CONTENT_TYPE = 'application/gzip'
const COPY_SOURCE_HEADER = 'x-amz-copy-source'
const METADATA_DIRECTIVE_HEADER = 'x-amz-metadata-directive'
const REPLACE_METADATA = 'REPLACE'
const COPY_XML =
    '<?xml version="1.0" encoding="UTF-8"?><CopyObjectResult><LastModified>2026-01-01T00:00:00.000Z</LastModified><ETag>&quot;e&quot;</ETag></CopyObjectResult>'

type StoredObject = { body: Uint8Array<ArrayBuffer>; contentType: string; disposition: string | null }

const createListXml = (keys: string[]) =>
    `<?xml version="1.0" encoding="UTF-8"?><ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Name>compare-bucket</Name><IsTruncated>false</IsTruncated><KeyCount>${keys.length}</KeyCount><MaxKeys>1000</MaxKeys>${keys
        .map(
            (key) =>
                `<Contents><Key>${key}</Key><LastModified>2026-01-01T00:00:00.000Z</LastModified><ETag>&quot;e&quot;</ETag><Size>1</Size><StorageClass>STANDARD</StorageClass></Contents>`,
        )
        .join('')}</ListBucketResult>`

const createStorageError = (status: number, code: string) =>
    new Response(`<Error><Code>${code}</Code></Error>`, { status, headers: { 'content-type': 'application/xml' } })
const createMissingObject = () => createStorageError(404, 'NoSuchKey')

const findSourceKey = (copySource: string) => decodeURIComponent(`${STORAGE_PATH.slice(0, -1)}${copySource}`)

/** Finds what the real storage refuses about a request that stores something. */
const findStorageError = ({ headers }: Request, { pathname, searchParams }: URL) => {
    if (headers.get('content-length') === null) return createStorageError(411, 'MissingContentLength')
    const copySource = headers.get(COPY_SOURCE_HEADER)
    if (copySource === null) return undefined
    const signed = searchParams.get('X-Amz-SignedHeaders')?.split(';') ?? []
    const needed = [COPY_SOURCE_HEADER, METADATA_DIRECTIVE_HEADER].filter((name) => headers.has(name))
    if (needed.some((name) => !signed.includes(name))) return createStorageError(403, 'AccessDenied')
    const isOntoItself = findSourceKey(copySource) === decodeURIComponent(pathname)
    if (isOntoItself && headers.get(METADATA_DIRECTIVE_HEADER) !== REPLACE_METADATA) return createStorageError(400, 'InvalidRequest')
    return undefined
}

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

    const findFixture = async (requestLine: string) => {
        const fixture = fixtures.find(({ match }) => match.test(requestLine))
        if (fixture?.delayMs) await Bun.sleep(fixture.delayMs)
        await fixture?.hold?.()
        return fixture
    }
    const createAnswer = ({ body, status = 200, headers = { 'content-type': 'application/json' } }: UpstreamFixture, request = '') =>
        new Response(typeof body === 'function' ? body(request) : body, { status, headers })

    const handleStorage = async (request: Request, url: URL) => {
        const body = new Uint8Array(await request.arrayBuffer())
        const contentType = request.headers.get('content-type') ?? ''
        const prefix = url.searchParams.get('prefix')
        const copySource = request.headers.get(COPY_SOURCE_HEADER)
        const details = [prefix ?? '', copySource ? `copy:${copySource}` : '', contentType, describeBody(body, contentType)]
        const target = [request.method, url.pathname, ...details].filter(Boolean).join(' ')
        state.requests = [...state.requests, target]
        // A copy that takes long still has what was there in the beginning.
        const original = copySource ? state.objects.get(findSourceKey(copySource)) : undefined
        const fixture = await findFixture(`${request.method} ${url.pathname}${url.search}`)
        if (fixture && !fixture.isCarriedOut) return createAnswer(fixture)
        const answer = carryOut(request, url, body, original)
        return fixture ? createAnswer(fixture) : answer
    }

    const carryOut = (request: Request, url: URL, body: Uint8Array<ArrayBuffer>, original: StoredObject | undefined) => {
        const contentType = request.headers.get('content-type') ?? ''
        const prefix = url.searchParams.get('prefix')
        const key = decodeURIComponent(url.pathname)
        if (request.method === 'PUT') {
            const error = findStorageError(request, url)
            if (error) return error
            const sent = { body, contentType, disposition: request.headers.get('content-disposition') }
            if (!request.headers.has(COPY_SOURCE_HEADER)) {
                state.objects.set(key, sent)
                return new Response(null, { headers: { etag: '"e"' } })
            }
            if (!original) return createMissingObject()
            const isReplaced = request.headers.get(METADATA_DIRECTIVE_HEADER) === REPLACE_METADATA
            state.objects.set(key, isReplaced ? { ...sent, body: original.body } : original)
            return new Response(COPY_XML, { headers: { 'content-type': 'application/xml' } })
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
        if (!stored) return createMissingObject()
        const disposition = url.searchParams.get('response-content-disposition') ?? stored.disposition
        return new Response(stored.body, {
            headers: { 'content-type': stored.contentType, ...(disposition ? { 'content-disposition': disposition } : {}) },
        })
    }

    const server = Bun.serve({
        hostname: '127.0.0.1',
        port,
        fetch: async (request) => {
            const url = new URL(request.url)
            url.pathname = url.pathname.replace(STORAGE_HOST_PATTERN, STORAGE_PATH)
            if (url.pathname.startsWith(STORAGE_PATH)) return handleStorage(request, url)
            const target = `${request.method} ${url.pathname}${url.search}`
            const text = await request.text()
            const described = await describeRequest(request.method, `${url.pathname}${url.search}`, text)
            state.requests = [...state.requests, ...described]
            const requestLine = `${target}${text ? ` ${text}` : ''}`
            const token = request.headers.get('authorization')?.replace('Bearer ', '')
            const fixture = await findFixture(token ? `${requestLine}#${token}` : requestLine)
            return fixture ? createAnswer(fixture, text) : new Response(`예상하지 않은 외부 요청: ${target}`, { status: UNEXPECTED_UPSTREAM_STATUS })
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
