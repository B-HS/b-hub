import { Glob } from 'bun'

const ROUTE_FILES = new Glob('**/route.ts')
const GROUP_PATTERN = /^\(.+\)$/
const PARAMETER_PATTERN = /^\[(?!\.\.\.)(.+)\]$/
const REST_PATTERN = /^\[\.\.\.(.+)\]$/
const OPTIONAL_REST_PATTERN = /^\[\[\.\.\.(.+)\]\]$/

type Segment = { kind: 'fixed' | 'parameter' | 'rest' | 'optionalRest'; name: string }
export type RouteParameters = Record<string, string | string[] | undefined>
export type NextRoute = { file: string; segments: Segment[] }

/** Next.js tries the kinds in this order. */
const PRECEDENCE = ['fixed', 'parameter', 'rest', 'optionalRest'] as const satisfies Segment['kind'][]

const readSegment = (part: string): Segment => {
    const [optionalRest, rest, parameter] = [OPTIONAL_REST_PATTERN, REST_PATTERN, PARAMETER_PATTERN].map((pattern) => pattern.exec(part)?.[1])
    if (optionalRest !== undefined) return { kind: 'optionalRest', name: optionalRest }
    if (rest !== undefined) return { kind: 'rest', name: rest }
    return parameter === undefined ? { kind: 'fixed', name: part } : { kind: 'parameter', name: parameter }
}

const compareRoutes = (left: NextRoute, right: NextRoute) => {
    const length = Math.max(left.segments.length, right.segments.length)
    const precedenceOf = ({ segments }: NextRoute, index: number) => PRECEDENCE.indexOf(segments[index]?.kind ?? 'fixed')
    return Array.from({ length }, (_, index) => precedenceOf(left, index) - precedenceOf(right, index)).find((order) => order !== 0) ?? 0
}

export const createRoutes = (files: string[]): NextRoute[] =>
    files
        .map((file) => ({
            file,
            segments: file
                .split('/')
                .slice(0, -1)
                .filter((part) => !GROUP_PATTERN.test(part))
                .map(readSegment),
        }))
        .toSorted(compareRoutes)

export const readRoutes = (directory: string) => createRoutes([...ROUTE_FILES.scanSync(directory)])

const matchRoute = ({ segments }: NextRoute, parts: string[]): RouteParameters | undefined => {
    const last = segments.at(-1)
    const hasRest = last?.kind === 'rest' || last?.kind === 'optionalRest'
    const single = hasRest ? segments.slice(0, -1) : segments
    if (hasRest ? parts.length < segments.length - Number(last.kind === 'optionalRest') : parts.length !== segments.length) return undefined
    if (single.some(({ kind, name }, index) => kind === 'fixed' && name !== parts[index])) return undefined
    const parameters = single.flatMap(({ kind, name }, index) => (kind === 'parameter' ? [[name, parts[index]] as const] : []))
    const rest = parts.slice(single.length)
    return { ...Object.fromEntries(parameters), ...(hasRest && rest.length > 0 ? { [last.name]: rest } : {}) }
}

const decodeAll = (parameters: RouteParameters): RouteParameters =>
    Object.fromEntries(
        Object.entries(parameters).map(([name, value]) => [
            name,
            Array.isArray(value) ? value.map((part) => decodeURIComponent(part)) : value && decodeURIComponent(value),
        ]),
    )

/** Finds the route of an address. It throws for broken escapes, which Next.js also answers with an error of the server. */
export const findRoute = (routes: NextRoute[], pathname: string) => {
    const parts = pathname.split('/').filter(Boolean)
    for (const route of routes) {
        const parameters = matchRoute(route, parts)
        if (parameters) return { route, parameters: decodeAll(parameters) }
    }
    return undefined
}
