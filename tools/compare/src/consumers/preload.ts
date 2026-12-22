import { plugin } from 'bun'
import { browser, readCookies } from './state'

const identity = <T>(value: T) => value
const nothing = () => undefined
const queryClient = new Proxy({}, { get: () => nothing })

const useState = (initial: unknown) => {
    const index = browser.hookStates.push(typeof initial === 'function' ? initial() : initial) - 1
    const setState = (next: unknown) => {
        browser.hookStates[index] = typeof next === 'function' ? next(browser.hookStates[index]) : next
    }
    return [browser.hookStates[index], setState]
}

const MODULES: Record<string, Record<string, unknown>> = {
    'server-only': {},
    'next/headers': {
        cookies: async () => ({
            toString: () => browser.cookie,
            getAll: readCookies,
            get: (name: string) => readCookies().find((cookie) => cookie.name === name),
        }),
        headers: async () => new Headers({ origin: browser.origin, host: new URL(browser.origin).host }),
    },
    'next/cache': { updateTag: nothing, revalidateTag: nothing, revalidatePath: nothing },
    'next/navigation': { unstable_rethrow: nothing },
    'next/image': { default: nothing, getImageProps: () => ({ props: {} }) },
    '@tanstack/react-query': {
        queryOptions: identity,
        useQuery: identity,
        useInfiniteQuery: identity,
        useMutation: identity,
        useQueries: identity,
        useQueryClient: () => queryClient,
        QueryClient: class {},
    },
    ...(process.env.REPLACES_REACT ? { react: { cache: identity, useState, useRef: (current: unknown) => ({ current }), useEffect: nothing } } : {}),
}

plugin({
    name: 'consumer-modules',
    setup: (build) => {
        for (const [name, exports] of Object.entries(MODULES)) build.module(name, () => ({ exports, loader: 'object' }))
    },
})
