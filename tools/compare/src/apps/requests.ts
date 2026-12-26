import type { Normalizer } from '../types'

const HOSTS_PER_SUBNET = 250

/** Gives every request an address of its own, so that no limit is reached unless a case sends the same address again. */
export const createClientHeaders = (index: number) => ({
    'x-forwarded-for': `198.51.${Math.floor(index / HOSTS_PER_SUBNET)}.${(index % HOSTS_PER_SUBNET) + 1}`,
    'user-agent': 'browser',
})

export const UUID_PATTERN = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}'

/** Matches only whole values, so that a part of something longer is never taken for an identifier. */
export const createIdentifierPattern = (...patterns: string[]) => new RegExp(`(?<![A-Za-z0-9_-])(?:${patterns.join('|')})(?![A-Za-z0-9_-])`, 'g')

/** What the answer about a session shows of the row in the original. The new hub does not show it to scripts. */
export const SESSION_VALUES: Normalizer[] = [
    { pattern: /(?<="session":\{[^{}]*"id":")[^"]+/g, label: 'session id' },
    { pattern: /(?<="token":")[A-Za-z0-9]{32}(?=")/g, label: 'token' },
]

/** What better-auth makes up without using it again. The identifier of a session stays, since it is also in the database. */
export const BETTER_AUTH_VALUES: Normalizer[] = [
    { pattern: /(?<=session_token=(?:[A-Za-z0-9]{32}|<id \d+>)\.)[^;\s]+/g, label: 'signature' },
    { pattern: /(?<="password":")[0-9a-f]{32}:[0-9a-f]{128}(?=")/g, label: 'password' },
]
