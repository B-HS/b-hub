type User = { sub: string; login: string }

export const SECRET = 'compare-only-lazy-secret-5d0f6a2c91b84e37'
const EXPIRES_AT = Date.UTC(2036) / 1000
const encode = (value: unknown) => Buffer.from(JSON.stringify(value)).toString('base64url')

export const createToken = ({ sub, login }: User, { secret = SECRET, expiresAt = EXPIRES_AT } = {}) => {
    const content = `${encode({ alg: 'HS256', typ: 'JWT' })}.${encode({ sub, login, exp: expiresAt })}`
    return `${content}.${new Bun.CryptoHasher('sha256', secret).update(content).digest('base64url')}`
}

export const OWNER: User = { sub: '1001', login: 'owner' }
export const VISITORS: ReadonlyMap<string, User> = new Map([
    ['owner', OWNER],
    ['newcomer', { sub: '2002', login: 'newcomer' }],
])
