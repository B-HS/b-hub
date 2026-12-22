import { normalizeText } from './normalize'
import type { CapturedResponse, Normalizer } from './types'

const IGNORED_HEADERS = new Set(['date', 'connection', 'keep-alive', 'content-length', 'transfer-encoding', 'server'])
const DIFF_CONTEXT_LENGTH = 80

export type Difference = { field: string; origin: string; rust: string }

const toHeaderMap = (headers: [string, string][], normalizers: Normalizer[]) => {
    const entries = headers.filter(([name]) => !IGNORED_HEADERS.has(name))
    const names = [...new Set(entries.map(([name]) => name))]
    return new Map(
        names.map((name) => [
            name,
            entries
                .filter(([candidate]) => candidate === name)
                .map(([, value]) => normalizeText(value, normalizers))
                .join('\n'),
        ]),
    )
}

export const sliceAroundDifference = (origin: string, rust: string) => {
    const length = Math.min(origin.length, rust.length)
    const index = Array.from({ length }).findIndex((_, position) => origin[position] !== rust[position])
    const position = index === -1 ? length : index
    const start = Math.max(0, position - DIFF_CONTEXT_LENGTH)
    const end = position + DIFF_CONTEXT_LENGTH
    return { origin: origin.slice(start, end), rust: rust.slice(start, end) }
}

export const compareResponses = (origin: CapturedResponse, rust: CapturedResponse, normalizers: Normalizer[] = []): Difference[] => {
    const statusDifference = origin.status === rust.status ? [] : [{ field: 'status', origin: String(origin.status), rust: String(rust.status) }]

    const originHeaders = toHeaderMap(origin.headers, normalizers)
    const rustHeaders = toHeaderMap(rust.headers, normalizers)
    const headerDifferences = [...new Set([...originHeaders.keys(), ...rustHeaders.keys()])]
        .filter((name) => originHeaders.get(name) !== rustHeaders.get(name))
        .map((name) => ({ field: `header ${name}`, origin: originHeaders.get(name) ?? '(없음)', rust: rustHeaders.get(name) ?? '(없음)' }))

    const originBody = origin.isBinary ? origin.body : normalizeText(origin.body, normalizers)
    const rustBody = rust.isBinary ? rust.body : normalizeText(rust.body, normalizers)
    const bodyDifference = originBody === rustBody ? [] : [{ field: 'body', ...sliceAroundDifference(originBody, rustBody) }]

    return [...statusDifference, ...headerDifferences, ...bodyDifference]
}

export type TableRows = ReadonlyMap<string, string[]>

export const compareTables = (origin: TableRows, rust: TableRows, normalizers: Normalizer[] = []): Difference[] =>
    [...new Set([...origin.keys(), ...rust.keys()])].flatMap((table) => {
        const originRows = (origin.get(table) ?? []).map((row) => normalizeText(row, normalizers)).join('\n')
        const rustRows = (rust.get(table) ?? []).map((row) => normalizeText(row, normalizers)).join('\n')
        if (originRows === rustRows) return []
        return [{ field: `table ${table}`, ...sliceAroundDifference(originRows, rustRows) }]
    })
