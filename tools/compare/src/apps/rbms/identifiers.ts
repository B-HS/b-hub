import { UUID_PATTERN, createIdentifierPattern } from '../requests'

/**
 * What a server makes up: rows have a prefix before the random part, and a token is stored as its hash.
 * The hashes of charts, courses and files are left out, because the game works them out as well and both sides have to give the same.
 */
export const RBMS_IDENTIFIERS = createIdentifierPattern(
    UUID_PATTERN,
    '[a-z]{1,8}_[0-9a-f]{30}',
    'rbms_[A-Za-z0-9_-]{43}',
    '(?<="token_hash":")[0-9a-f]{64}',
    // Accounts that sign up get an id that looks like the MD5 of a chart.
    '(?<="(?:account_)?id":")[0-9a-f]{32}',
    '(?![0-9a-f]{32}(?![0-9A-Za-z]))[A-Za-z0-9]{32}',
)
