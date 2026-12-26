import { resolve } from 'node:path'

/** The options of a cookie or its name, value and options, as Next.js takes them. */
export type SetCookieInput = unknown[]

type RequestCookies = { get: (name: string) => unknown; getAll: (name?: string) => unknown[]; has: (name: string) => boolean; toString: () => string }
type ResponseCookies = { set: (...input: SetCookieInput) => unknown }

/** Loads a module of the app in whose folder this process runs. */
export const importFromApp = async <Module>(path: string): Promise<Module> => import(resolve(process.cwd(), 'node_modules', path))

export const { RequestCookies, ResponseCookies } = await importFromApp<{
    RequestCookies: new (headers: Headers) => RequestCookies
    ResponseCookies: new (headers: Headers) => ResponseCookies
}>('next/dist/compiled/@edge-runtime/cookies/index.js')
