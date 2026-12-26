import type { Normalizer } from './types'

const MINUTE_MS = 60 * 1000
const DAY_MS = 24 * 60 * MINUTE_MS
const RECENT_WINDOW_MS = 5 * MINUTE_MS
const LIFETIMES = [
    { label: 'now', offset: 0 },
    { label: 'now+10m', offset: 10 * MINUTE_MS },
    { label: 'now+1h', offset: 60 * MINUTE_MS },
    { label: 'now+7d', offset: 7 * DAY_MS },
    { label: 'now+30d', offset: 30 * DAY_MS },
    { label: 'now+90d', offset: 90 * DAY_MS },
] as const
const ISO_TIMESTAMP_PATTERN = /\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{1,3})?Z/g

const describeInstant = (timestamp: number, now: number) => {
    const lifetime = LIFETIMES.find(({ offset }) => Math.abs(timestamp - now - offset) <= RECENT_WINDOW_MS)
    return lifetime && `<${lifetime.label}>`
}

export const normalizeText = (text: string, normalizers: Normalizer[] = [], now = Date.now()) => {
    const withoutRandom = normalizers.reduce((current, { pattern, label }) => current.replace(pattern, () => `<${label}>`), text)
    return withoutRandom.replace(ISO_TIMESTAMP_PATTERN, (value) => describeInstant(Date.parse(value), now) ?? value)
}

export const normalizeNumber = (value: number, now = Date.now()) => describeInstant(value, now) ?? value
