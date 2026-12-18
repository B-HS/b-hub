import type { Context } from 'hono'
import { createAppError } from './error'
import type { HonoVariables } from './hono-types'

type AuthUser = HonoVariables['user']

type RateLimitResult = { allowed: boolean; limit: number; remaining: number; resetAt: number }

export type CheckLimitFn = (key: string, path: string) => RateLimitResult | Promise<RateLimitResult>

export const enforceRateLimit = async (c: Context, checkLimit: CheckLimitFn, key: string, path: string) => {
    const result = await checkLimit(key, path)
    c.header('X-RateLimit-Limit', String(result.limit))
    c.header('X-RateLimit-Remaining', String(result.remaining))
    c.header('X-RateLimit-Reset', String(result.resetAt))
    if (!result.allowed) throw createAppError('RATE_LIMIT_EXCEEDED')
}

export const withRateLimit =
    (deps: { checkLimit: CheckLimitFn; pathKey?: string }) =>
    (handler: (c: Context, user: AuthUser) => Promise<Response>) =>
    async (c: Context, user: AuthUser) => {
        await enforceRateLimit(c, deps.checkLimit, user.id, deps.pathKey ?? c.req.path)
        return handler(c, user)
    }
