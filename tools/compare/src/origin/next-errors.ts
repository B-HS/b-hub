const REDIRECT_PREFIX = 'NEXT_REDIRECT;'
const STATUS_PREFIX = 'NEXT_HTTP_ERROR_FALLBACK;'

const readDigest = (error: unknown) =>
    typeof error === 'object' && error !== null && 'digest' in error && typeof error.digest === 'string' ? error.digest : ''

/** Reads what `redirect` or `notFound` threw. Next.js turns those into an answer. */
export const toResponse = (error: unknown) => {
    const digest = readDigest(error)
    if (digest.startsWith(REDIRECT_PREFIX)) {
        const [, , ...rest] = digest.split(';')
        const status = Number(rest.at(-2))
        return new Response(null, { status, headers: { location: rest.slice(0, -2).join(';') } })
    }
    return digest.startsWith(STATUS_PREFIX) ? new Response(null, { status: Number(digest.slice(STATUS_PREFIX.length)) }) : undefined
}
