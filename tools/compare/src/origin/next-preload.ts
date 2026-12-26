import { plugin } from 'bun'
import { RequestCookies, importFromApp, type SetCookieInput } from './next-modules'
import { getNextState } from './next-state'

/** The language that the visitor uses. */
const LOCALE = process.env.ORIGIN_LOCALE ?? 'ko'

type Exports = Record<string, unknown>
const readExports = async (path: string) => {
    const module = await importFromApp<Exports & { default?: Exports }>(path)
    return { ...module.default, ...module }
}
const doNothing = () => undefined

const createCookieStore = () => {
    const { request, setCookies } = getNextState()
    const cookies = new RequestCookies(request.headers)
    return {
        get: (name: string) => cookies.get(name),
        getAll: (name?: string) => (name === undefined ? cookies.getAll() : cookies.getAll(name)),
        has: (name: string) => cookies.has(name),
        toString: () => cookies.toString(),
        set: (...input: SetCookieInput) => setCookies.push(input),
        delete: (name: string) => setCookies.push([{ name, value: '', path: '/', expires: new Date(0) }]),
    }
}

const runAfter = (task: unknown) => {
    getNextState().tasks.push(Promise.resolve(typeof task === 'function' ? task() : task))
}

const nextServer = await readExports('next/server.js')
const nextCache = await readExports('next/cache.js')

/**
 * Next.js answers these only inside its own server. Nothing is kept between requests, so every answer shows what is in the database.
 * Functions that are marked to be cached run like any other, because Bun ignores the mark.
 */
const MODULES: Record<string, Exports> = {
    'server-only': {},
    'next/server': { ...nextServer, connection: async () => undefined, after: runAfter },
    'next/headers': {
        headers: async () => getNextState().request.headers,
        cookies: async () => createCookieStore(),
        draftMode: async () => ({ isEnabled: false }),
    },
    'next/cache': {
        ...Object.fromEntries(Object.keys(nextCache).map((name) => [name, doNothing])),
        unstable_cache: (run: unknown) => run,
    },
    'next-intl/server': {
        getLocale: async () => LOCALE,
        getTranslations: async () => (key: string) => key,
        getRequestConfig: (config: unknown) => config,
        setRequestLocale: doNothing,
    },
}

plugin({
    name: 'next',
    setup: (build) => {
        for (const [name, exports] of Object.entries(MODULES)) build.module(name, () => ({ exports, loader: 'object' }))
    },
})
