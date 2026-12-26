import { normalizeNumber, normalizeText } from './normalize'
import { describeMarkup, hasGeneratedStyle, isMarkup } from './markup'
import { comparePictures } from './picture'
import { PLATFORM_CACHE_CONTROL } from './platform'
import type { CapturedResponse, Normalizer, RequestSpec } from './types'

const CORS_HEADERS = ['access-control-allow-credentials', 'access-control-allow-origin']
const CONTRACT_HEADERS = [
    ...CORS_HEADERS,
    'cache-control',
    'cdn-cache-control',
    'content-disposition',
    'content-security-policy',
    'content-type',
    'dav',
    'etag',
    'location',
    'permissions-policy',
    'referrer-policy',
    'set-cookie',
    'strict-transport-security',
    'www-authenticate',
    'x-content-type-options',
    'x-frame-options',
    'x-ratelimit-limit',
    'x-ratelimit-remaining',
]
const FIRST_REDIRECT_STATUS = 300
export const FIRST_ERROR_STATUS = 400
const NO_CONTENT_STATUS = 204
const NUMBER_TOLERANCE = 1e-12
const OK_STATUS = 200
const MAX_REPORTED_LENGTH = 300
const MAX_MARKUP_DIFFERENCES = 6
const VALIDATION_ERROR = 'VALIDATION_ERROR'
/** The name of a sentence that the pages translate, as opposed to a sentence of the library that checks the input. */
const SENTENCE_NAME_PATTERN = /^(?:error|validation)(?:\.\w+)+$/
export const MISSING = '(없음)'
const MARKUP_BEGINNINGS = ['<?xml', '<svg', '<!DOCTYPE']

export type Difference = { field: string; origin: string; rust: string }

const describe = (value: unknown) => (value === undefined ? MISSING : JSON.stringify(value).slice(0, MAX_REPORTED_LENGTH))

const createDifference = (field: string, origin: unknown, rust: unknown): Difference => ({ field, origin: describe(origin), rust: describe(rust) })

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value)

const parseJson = (text: string): unknown => {
    try {
        return JSON.parse(text)
    } catch {
        return undefined
    }
}

const normalizeLeaf = (value: unknown, normalizers: Normalizer[]) => {
    if (typeof value === 'string') return normalizeText(value, normalizers)
    if (typeof value === 'number') return normalizeNumber(value)
    return value
}

export const compareValues = (path: string, origin: unknown, rust: unknown, normalizers: Normalizer[]): Difference[] => {
    if (Array.isArray(origin) && Array.isArray(rust)) {
        const length = Math.max(origin.length, rust.length)
        return Array.from({ length }).flatMap((_, index) => compareValues(`${path}[${index}]`, origin[index], rust[index], normalizers))
    }
    if (isRecord(origin) && isRecord(rust)) {
        const keys = [...new Set([...Object.keys(origin), ...Object.keys(rust)])]
        return keys.flatMap((key) => compareValues(`${path}.${key}`, origin[key], rust[key], normalizers))
    }
    if (typeof origin === 'number' && typeof rust === 'number' && VOLATILE_FIELD_PATTERN.test(path)) return []
    if (typeof origin === 'number' && typeof rust === 'number' && Math.abs(origin - rust) <= Math.abs(origin) * NUMBER_TOLERANCE) return []
    return normalizeLeaf(origin, normalizers) === normalizeLeaf(rust, normalizers) ? [] : [createDifference(path, origin, rust)]
}

const readHeader = ({ headers }: CapturedResponse, name: string, normalizers: Normalizer[]) => {
    const values = headers.filter(([candidate]) => candidate === name).map(([, value]) => normalizeText(value, normalizers))
    if (values.length === 0) return undefined
    return name === 'content-type' ? values[0]?.split(';')[0]?.trim().toLowerCase() : values.join('\n')
}

const readError = ({ body }: CapturedResponse) => {
    const parsed = parseJson(body)
    if (!isRecord(parsed)) return undefined
    const { code, message } = isRecord(parsed.error) ? parsed.error : parsed
    return typeof code === 'string' ? { code, message } : undefined
}

const isSentenceOfLibrary = ({ code, message }: { code: string; message: unknown }) =>
    code === VALIDATION_ERROR && !(typeof message === 'string' && SENTENCE_NAME_PATTERN.test(message))

const compareMarkup = (origin: CapturedResponse, rust: CapturedResponse, normalizers: Normalizer[]) => {
    const isStyleIgnored = hasGeneratedStyle(origin.body)
    const [left, right] = [origin, rust].map(({ body }) => describeMarkup(normalizeText(body, normalizers), isStyleIgnored))
    return compareValues('html', left, right, []).slice(0, MAX_MARKUP_DIFFERENCES)
}

const compareFailureBodies = (origin: CapturedResponse, rust: CapturedResponse, normalizers: Normalizer[]) => {
    if (origin.body === rust.body) return []
    if (isMarkup(origin.body) && isMarkup(rust.body)) return compareMarkup(origin, rust, normalizers)
    const originError = readError(origin)
    const rustError = readError(rust)
    if (rustError === undefined) return [createDifference('오류 봉투', originError, rust.body)]
    if (originError === undefined) return []
    if (isSentenceOfLibrary(originError)) return compareValues('error.code', originError.code, rustError.code, normalizers)
    return compareValues('error', originError, rustError, normalizers)
}

const RESPONSE_PATTERN = /<D:response>.*?<\/D:response>/gs

const canonicalizeXml = (xml: string) => {
    const compact = xml
        .replaceAll(/ xmlns:\w+="[^"]*"/g, '')
        .replaceAll(/>\s+</g, '><')
        .replaceAll(/<([\w:-]+)((?: [\w:-]+="[^"]*")*)><\/\1>/g, '<$1$2/>')
        .replaceAll('&quot;', '"')
        .trim()
    const responses = compact.match(RESPONSE_PATTERN) ?? []
    return [compact.replaceAll(RESPONSE_PATTERN, ''), ...responses.toSorted()].join('\n')
}

const EVENT_BEGINNING = 'event:'
const VOLATILE_FIELD_PATTERN = /\.durationMs$/

const parseEvents = (body: string) =>
    body
        .trim()
        .split('\n\n')
        .map((block) => Object.fromEntries(block.split('\n').map((line) => [line.split(':')[0], line.slice(line.indexOf(':') + 1).trim()])))
        .map(({ data = '', ...event }) => ({ ...event, data: parseJson(data) ?? data }))

const parseBody = ({ body }: CapturedResponse, normalizers: Normalizer[]) => {
    if (MARKUP_BEGINNINGS.some((beginning) => body.startsWith(beginning))) return canonicalizeXml(normalizeText(body, normalizers))
    if (body.startsWith(EVENT_BEGINNING)) return parseEvents(body)
    return parseJson(body) ?? body
}

const compareSuccessBodies = (origin: CapturedResponse, rust: CapturedResponse, normalizers: Normalizer[], pictureTolerance: number) => {
    if (origin.picture && rust.picture) {
        const share = comparePictures(origin.picture, rust.picture)
        return share <= pictureTolerance ? [] : [createDifference('그림에서 다른 점의 비율', pictureTolerance, share)]
    }
    if (origin.isBinary || rust.isBinary) return origin.body === rust.body ? [] : [createDifference('body', origin.body, rust.body)]
    if (isMarkup(origin.body) && isMarkup(rust.body)) return compareMarkup(origin, rust, normalizers)
    return compareValues('body', parseBody(origin, normalizers), parseBody(rust, normalizers), normalizers)
}

const isEquivalentPreflight = (origin: number, rust: number, method: string) =>
    method === 'OPTIONS' && origin === NO_CONTENT_STATUS && rust === OK_STATUS

export const compareResponses = (
    origin: CapturedResponse,
    rust: CapturedResponse,
    normalizers: Normalizer[] = [],
    method = 'GET',
    pictureTolerance = 0,
) => {
    const isPreflight = isEquivalentPreflight(origin.status, rust.status, method)
    if (origin.status !== rust.status && !isPreflight) return [createDifference('status', origin.status, rust.status)]

    const isFailure = origin.status >= FIRST_ERROR_STATUS
    const hasNoContent = origin.status >= FIRST_REDIRECT_STATUS
    const headerNames = isPreflight ? CORS_HEADERS : CONTRACT_HEADERS.filter((name) => !(hasNoContent && name === 'content-type'))
    const headerDifferences = headerNames.flatMap((name) => {
        const originValue = readHeader(origin, name, normalizers)
        const rustValue = readHeader(rust, name, normalizers)
        return originValue === rustValue ? [] : [createDifference(`header ${name}`, originValue, rustValue)]
    })
    return [
        ...headerDifferences,
        ...(isFailure ? compareFailureBodies(origin, rust, normalizers) : compareSuccessBodies(origin, rust, normalizers, pictureTolerance)),
    ]
}

const PRIVATE_CACHE_CONTROL = 'private, no-store'
const ADMINISTRATION_PATTERN = /^\/api\/(?:[^/]+\/)?admin(?:\/|$)/

/** Whether only one user may see the answer to a request, which includes the cookies of somebody who signs in. */
export const isPersonal = ({ actor, headers, path }: RequestSpec, answer: Pick<CapturedResponse, 'headers'>) =>
    actor !== undefined ||
    headers?.cookie !== undefined ||
    ADMINISTRATION_PATTERN.test(path.split('?')[0] ?? '') ||
    answer.headers.some(([name]) => name === 'set-cookie')

/** The new hub keeps personal answers out of shared caches. The original lets every cache store them. */
export const isKeptPrivate = ({ field, origin, rust }: Difference) =>
    field === 'header cache-control' && origin === describe(PLATFORM_CACHE_CONTROL) && rust === describe(PRIVATE_CACHE_CONTROL)

/** A request that comes from another site on each side is also allowed for another site. */
export const isOwnOrigin = ({ rustHeaders }: RequestSpec, { field, rust }: Difference) =>
    rustHeaders?.origin !== undefined && field === 'header access-control-allow-origin' && rust === describe(rustHeaders.origin)

export type TableRows = ReadonlyMap<string, string[]>

const subtractRows = (rows: string[], removed: string[]) => {
    const remaining = new Map<string, number>()
    for (const row of removed) remaining.set(row, (remaining.get(row) ?? 0) + 1)
    return rows.filter((row) => {
        const count = remaining.get(row) ?? 0
        if (count > 0) remaining.set(row, count - 1)
        return count === 0
    })
}

const normalizeRows = (rows: string[] = []) => rows.map((row) => normalizeText(row))

export const findChangedRows = (before: TableRows, after: TableRows): TableRows =>
    new Map(
        [...new Set([...before.keys(), ...after.keys()])].map((table) => {
            const previous = normalizeRows(before.get(table))
            const current = normalizeRows(after.get(table))
            return [
                table,
                [...subtractRows(previous, current).map((row) => `삭제 ${row}`), ...subtractRows(current, previous).map((row) => `추가 ${row}`)],
            ]
        }),
    )

export const compareTables = (origin: TableRows, rust: TableRows, normalizers: Normalizer[] = []) =>
    [...new Set([...origin.keys(), ...rust.keys()])].flatMap((table) => {
        const originRows = (origin.get(table) ?? []).map((row) => normalizeText(row, normalizers)).toSorted()
        const rustRows = (rust.get(table) ?? []).map((row) => normalizeText(row, normalizers)).toSorted()
        return Bun.deepEquals(originRows, rustRows) ? [] : [createDifference(`table ${table}`, originRows, rustRows)]
    })
