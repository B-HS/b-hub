import type { Normalizer } from './types'

const RECENT_WINDOW_MS = 5 * 60 * 1000
const ISO_TIMESTAMP_PATTERN = /\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{1,3})?Z/g
const EPOCH_MS_PATTERN = /(?<![\d.])1[789]\d{11}(?!\d)/g

const isRecent = (timestamp: number, now: number) => Math.abs(timestamp - now) <= RECENT_WINDOW_MS

export const normalizeText = (text: string, normalizers: Normalizer[] = [], now = Date.now()) => {
    const withoutRandom = normalizers.reduce((current, { pattern, label }) => current.replace(pattern, () => `<${label}>`), text)
    return withoutRandom
        .replace(ISO_TIMESTAMP_PATTERN, (value) => (isRecent(Date.parse(value), now) ? '<now>' : value))
        .replace(EPOCH_MS_PATTERN, (value) => (isRecent(Number(value), now) ? '<now-ms>' : value))
}
