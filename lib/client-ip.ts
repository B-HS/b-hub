import type { Context } from 'hono'

const UNKNOWN_CLIENT_IP = 'unknown'

export const getClientIp = (c: Context) => {
    const forwarded = c.req.header('x-forwarded-for')?.split(',')[0]?.trim()
    if (forwarded) return forwarded
    return c.req.header('x-real-ip') ?? UNKNOWN_CLIENT_IP
}
