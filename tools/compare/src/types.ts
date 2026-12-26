import type { Actor } from './session'

export type Saved = Readonly<Record<string, string>>

export type RequestSpec = {
    method?: string
    path: string
    headers?: Record<string, string>
    /** Headers that only the new hub gets, where both do not accept the same ones. */
    rustHeaders?: Record<string, string>
    actor?: Actor
    json?: unknown
    body?: string
    form?: Record<string, string>
    createForm?: () => FormData
}

export type CapturedResponse = {
    status: number
    headers: [string, string][]
    body: string
    isBinary: boolean
    picture?: Uint8Array
}

export type Normalizer = { pattern: RegExp; label: string }

export type CompareCase = {
    name: string
    request: RequestSpec | ((saved: Saved) => RequestSpec)
    normalize?: Normalizer[]
    additions?: string[]
    extraStatements?: { count: number; reason: string }
    ignoredTables?: string[]
    ignoredRequests?: RegExp
    intended?: { status: number; reason: string }
    pictureTolerance?: number
    save?: (response: CapturedResponse) => Saved
}

export type UpstreamFixture = {
    match: RegExp
    status?: number
    headers?: Record<string, string>
    body: string | Uint8Array<ArrayBuffer>
    /** Keeps the answer back until this is done, so that something else can happen in the meantime. */
    hold?: () => Promise<void>
    /** Keeps the request waiting, so that others can overtake it. */
    delayMs?: number
    /** Whether the storage does what it was asked to before it answers like this, as when its own answer gets lost. */
    isCarriedOut?: boolean
}

/** The new hub takes a turn for each scheduled job, gives it back, and records how the job went. */
export const JOB_STATEMENTS = { count: 6, reason: '한 번에 하나만 돌게 하고 결과를 기록한다' }

export type MongoSeed = Record<string, Record<string, unknown>[]>

export type MailboxSeed = {
    folder: string
    messages: { source: string; flags: string[]; receivedAt: string }[]
}[]

export type CompareSuite = {
    name: string
    mongo?: MongoSeed
    mailbox?: MailboxSeed
    cases: CompareCase[]
    upstream?: UpstreamFixture[]
}
