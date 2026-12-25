import type { Actor } from '../../session'

type Call = (...args: unknown[]) => unknown

/** What the functions of a consumer return, as far as scenarios use it. Hooks return what they would hand to React Query. */
type Returned = {
    queryFn: Call
    mutationFn: Call
    send: Call
    queries: { queryFn: Call }[]
}
type Member = { (...args: unknown[]): Returned; social: Call; getSession: Call }
export type ConsumerModule<Name extends string> = Readonly<Record<Name, Member>>

/** The parts of an answer that later steps need. */
export type Answer = {
    id?: string
    revision?: string
    version?: string
    data?: { id?: number | string; postId?: number; commentId?: number; revision?: string }
}

export type Consumer = {
    /** Changes who uses the consumer. Without a user nobody is signed in. */
    signIn: (actor?: Actor) => void
    /** Loads a module of the consumer that has at least the named functions. */
    load: <Name extends string>(path: string, ...names: Name[]) => Promise<ConsumerModule<Name>>
    /** Runs one thing a user does, and records what the consumer makes of the answer. */
    step: (name: string, action: () => unknown) => Promise<Answer | undefined>
}

export type Scenario = {
    directory: string
    origin: string
    replacesReact?: boolean
    /** What only the new hub returns, as the name of a step and the path of the field. */
    additions?: RegExp[]
    run: (consumer: Consumer) => Promise<void>
}

/** What the new hub adds to a session. */
export const SESSION_ADDITIONS = /세션\.value\.(?:data\.)?(?:permissions|timezone)$/
