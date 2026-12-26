import type { Side } from '../config'
import type { DatabaseReader } from '../database'
import type { Difference } from '../diff'
import type { RunningServer } from '../servers'
import type { CompareSuite, Normalizer } from '../types'

export const APP_NAMES = ['hub', 'luck', 'lazy', 'iidx', 'trip', 'rbms'] as const
export type AppName = (typeof APP_NAMES)[number]
export const isAppName = (name: string): name is AppName => APP_NAMES.some((candidate) => candidate === name)

/**
 * What the comparison has to know about a server that moves into the hub.
 * A side is the place where a server runs, with a port and a database of its own. The implementation is what runs there,
 * which is the original on both sides while it is compared with itself.
 */
export type CompareApp = {
    name: AppName
    suites: CompareSuite<string>[]
    /** Gets the original ready to run. */
    prepare: () => Promise<void>
    /** Gives every side fresh sample data. */
    reset: (implementations: Record<Side, Side>, seeds?: CompareSuite<string>['seeds']) => Promise<void>
    startServer: (implementation: Side, side: Side) => Promise<RunningServer>
    createReader: (implementation: Side, side: Side) => DatabaseReader
    /** The headers of a request that somebody sends who is signed in. */
    signIn: (visitor: string, implementation: Side) => Record<string, string>
    /** Where the new hub serves an address of the original. */
    toHubPath: (path: string) => string
    /** Headers that every request has unless it brings its own, such as a new address for each so that no limit is reached. */
    createHeaders?: (index: number) => Record<string, string>
    /** Values that differ in every run and mean nothing. */
    normalize?: Normalizer[]
    /** Values that a server makes up but uses again later. They are compared by the order in which they appear. */
    identifiers?: RegExp
    /** Whether a difference between the answers is meant to be there in every case. */
    isIntended?: (difference: Difference) => boolean
    /** How many more statements a request may take in the new hub than in the original, where nothing else is said. */
    extraStatements?: { count: number; reason: string }
    /** Whether `5` and `5.0` differ, because a program reads the answers that takes only one of them. */
    areNumberFormsCompared?: boolean
}
