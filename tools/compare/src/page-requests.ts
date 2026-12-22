import { AUTH_SECRET } from './config'
import type { Actor } from './session'
import type { CompareCase, Normalizer } from './types'

const USER_IDS = {
    admin: 'compare-user-admin',
    user: 'compare-user-normal',
    other: 'compare-user-other',
    editor: 'compare-user-editor',
    operator: 'compare-user-operator',
} as const satisfies Partial<Record<Actor, string>>
type PageActor = keyof typeof USER_IDS

export const createCsrfToken = (actor: PageActor) => new Bun.CryptoHasher('sha256', AUTH_SECRET).update(USER_IDS[actor]).digest('hex')

/** Differences between the pages that come from the framework of the original. */
export const PAGE_NORMALIZERS: Normalizer[] = [
    { pattern: /(?<=hub_reveal=)[^;]+/g, label: 'secret' },
    { pattern: /(?<=(?:Path=[^;]+|HttpOnly);)(?: Secure;)?(?= SameSite=Lax$)/g, label: 'secure' },
    { pattern: /(?<=name="returnTo" value="[^"?]*)\?[^"]*/g, label: 'filters' },
    { pattern: /(?<="token":")[0-9a-f]{64}/g, label: 'token' },
]

export const openPage = (name: string, path: string, actor?: PageActor, extra: Partial<CompareCase> = {}): CompareCase => ({
    name,
    request: { path, ...(actor ? { actor } : {}) },
    normalize: PAGE_NORMALIZERS,
    ...extra,
})

export const submitForm = (
    name: string,
    path: string,
    fields: Record<string, string>,
    actor: PageActor,
    extra: Partial<CompareCase> = {},
): CompareCase => ({
    name,
    request: { method: 'POST', path, actor, form: { _csrf: createCsrfToken(actor), ...fields } },
    normalize: PAGE_NORMALIZERS,
    ...extra,
})
