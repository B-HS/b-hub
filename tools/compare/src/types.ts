import type { Side } from './config'
import type { Actor } from './session'

/** A function that the browser calls through Next.js instead of an address of its own. */
export type ServerAction = { file: string; name: string; args: unknown[] }

export type Saved = Readonly<Record<string, string>>

export type RequestSpec<Visitor extends string = Actor> = {
    method?: string
    path: string
    headers?: Record<string, string>
    /** Headers that only the new hub gets, where both do not accept the same ones. */
    rustHeaders?: Record<string, string>
    actor?: Visitor
    json?: unknown
    body?: string
    form?: Record<string, string>
    createForm?: () => FormData
    /** What the original is asked for instead of the path, which then only names the address of the new hub. */
    action?: ServerAction
    /** What the new hub gets instead, where the original was called in another way. A path here is that of the hub itself. */
    rust?: Partial<Omit<RequestSpec<Visitor>, 'rust' | 'rustHeaders' | 'action'>>
}

export type CapturedResponse = {
    status: number
    headers: [string, string][]
    body: string
    isBinary: boolean
    picture?: Uint8Array
}

export type Normalizer = { pattern: RegExp; label: string }

export type CompareCase<Visitor extends string = Actor> = {
    name: string
    request: RequestSpec<Visitor> | ((saved: Saved) => RequestSpec<Visitor>)
    normalize?: Normalizer[]
    additions?: string[]
    /** Fields and headers of the original that the new hub leaves out on purpose. */
    omissions?: string[]
    /** Differences that are meant to be there. Any other value in the same place is still reported. */
    knownDifferences?: { field: string; origin: string; rust: string; reason: string }[]
    /** Makes of the answer of the new hub what the original writes, where the same comes in something else around it. */
    readHubAnswer?: (response: CapturedResponse) => CapturedResponse
    extraStatements?: { count: number; reason: string }
    ignoredTables?: string[]
    /** Fields of an answer whose values differ every time, by their whole paths. */
    ignoredFields?: RegExp
    ignoredRequests?: RegExp
    intended?: { status: number; reason: string }
    pictureTolerance?: number
    save?: (response: CapturedResponse) => Saved
}

export type UpstreamFixture = {
    match: RegExp
    status?: number
    headers?: Record<string, string>
    /** A function gets the body of the request, for answers that depend on it. */
    body: string | Uint8Array<ArrayBuffer> | ((request: string) => string)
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

export type CompareSuite<Visitor extends string = Actor> = {
    name: string
    mongo?: MongoSeed
    mailbox?: MailboxSeed
    cases: CompareCase<Visitor>[]
    upstream?: UpstreamFixture[]
    /** Files with the sample data of this suite, instead of that of the app. */
    seeds?: Record<Side, string[]>
    /** A table whose rows look like this while something is still going on after an answer. */
    unfinished?: { table: string; pattern: RegExp }
}
