import { defineGolden } from '../../golden/types'
import { createToken } from './visitors'

const SECRET = 'golden-secret'
const FAR_FUTURE = 4102444800
const LIFETIME_IN_SECONDS = 30 * 24 * 60 * 60
const MAX_ID_LENGTH = 255

type User = { sub: string; login: string }
type Entry = Record<string, unknown>
type Profile = { environments: Entry[]; customRecipes: Entry[] }

const encode = (value: unknown) => Buffer.from(JSON.stringify(value)).toString('base64url')
const signContent = (content: string, secret = SECRET) => `${content}.${new Bun.CryptoHasher('sha256', secret).update(content).digest('base64url')}`
const signParts = (header: unknown, claims: unknown) => signContent(`${encode(header)}.${encode(claims)}`)

const HEADER = { alg: 'HS256', typ: 'JWT' }
const CLAIMS = { sub: '1', login: 'octo', exp: FAR_FUTURE }
const VALID = signParts(HEADER, CLAIMS)

const environment = (fields: Entry): Entry => ({ environments: [{ recipeId: 'go', ...fields }], customRecipes: [] })
const recipe = (fields: Entry): Entry => ({ environments: [], customRecipes: [{ recipeId: 'my-tool', recipe: {}, ...fields }] })
const ids = (name: 'environments' | 'customRecipes', values: string[]): Entry => ({
    environments: [],
    customRecipes: [],
    [name]: values.map((recipeId) => ({ recipeId, recipe: {} })),
})

export const LAZY_GOLDEN = [
    defineGolden<unknown>({
        name: 'stable-json',
        file: 'src/lib/json.ts',
        inputs: () => [
            { b: 1, a: [{ d: null, c: true }], 한글: '값', B: 2 },
            { '10': 'a', '9': 'b', '\u{20000}': 1, '\u{FFFD}': 2 },
            { whole: 1, half: 0.5, large: 1e21, small: 1e-7 },
            { text: '따옴표 " 와 \\ 와 \n 와 \u{1} 와 \u{2028}' },
            [],
            null,
        ],
        call: ({ stableStringify }, value) => stableStringify?.(value),
    }),
    defineGolden<User & { exp: number }>({
        name: 'signed-token',
        file: 'src/lib/jwt.ts',
        inputs: () => [
            { sub: '1', login: 'octo', exp: FAR_FUTURE },
            { sub: '1001', login: '이름 "따옴표" \\ \n \u{1} \u{1F600} <&>', exp: FAR_FUTURE },
            { sub: '', login: '', exp: LIFETIME_IN_SECONDS },
        ],
        call: async ({ signAuthToken }, { sub, login, exp }) => {
            const now = Date.now
            Date.now = () => (exp - LIFETIME_IN_SECONDS) * 1000 + 999
            try {
                return await signAuthToken?.(SECRET, { sub, login })
            } finally {
                Date.now = now
            }
        },
    }),
    defineGolden<string>({
        name: 'verified-token',
        file: 'src/lib/jwt.ts',
        inputs: () => [
            VALID,
            createToken({ sub: '1001', login: '이름' }, { secret: SECRET, expiresAt: FAR_FUTURE }),
            createToken({ sub: '1', login: 'octo' }, { secret: 'another', expiresAt: FAR_FUTURE }),
            createToken({ sub: '1', login: 'octo' }, { secret: SECRET, expiresAt: 1 }),
            signParts({ typ: 'JWT', alg: 'HS256' }, { ...CLAIMS, more: true }),
            signParts({ alg: 'HS256' }, CLAIMS),
            signParts({ alg: 'none', typ: 'JWT' }, CLAIMS),
            signParts({ alg: 'HS512', typ: 'JWT' }, CLAIMS),
            signParts({ typ: 'JWT' }, CLAIMS),
            signParts(HEADER, { ...CLAIMS, sub: 1 }),
            signParts(HEADER, { ...CLAIMS, login: null }),
            signParts(HEADER, { sub: '1', exp: FAR_FUTURE }),
            signParts(HEADER, { ...CLAIMS, exp: 'never' }),
            signParts(HEADER, 'text'),
            signContent('a.b'),
            signContent(encode(CLAIMS)),
            `${VALID.slice(0, -2)}AA`,
            VALID.slice(0, VALID.lastIndexOf('.') + 1),
            VALID.slice(0, VALID.lastIndexOf('.')),
            `${VALID}.x`,
            ` ${VALID}`,
            '..',
            '',
        ],
        call: ({ verifyAuthToken }, token) => verifyAuthToken?.(SECRET, token),
    }),
    defineGolden<unknown>({
        name: 'profile-input',
        file: 'src/dto/profile.dto.ts',
        inputs: () => [
            {
                environments: [{ recipeId: 'node-nvm', pinnedVersion: null, customPath: null, enabled: true }],
                customRecipes: [{ recipeId: 'my-tool', recipe: { id: 'my-tool' } }],
            },
            { environments: [], customRecipes: [] },
            { environments: [], customRecipes: [], more: 1 },
            environment({}),
            environment({ pinnedVersion: '', customPath: ' ', enabled: false, updatedAt: null }),
            environment({ enabled: null }),
            environment({ enabled: 'true' }),
            environment({ enabled: 1 }),
            environment({ pinnedVersion: 1 }),
            environment({ customPath: [] }),
            environment({ recipeId: '' }),
            environment({ recipeId: ' ' }),
            environment({ recipeId: 1 }),
            environment({ recipeId: null }),
            environment({ recipeId: '가'.repeat(MAX_ID_LENGTH) }),
            recipe({ recipe: { list: [1, 0.5, null, { a: [] }], 한글: '값', whole: 1.0 } }),
            recipe({ recipe: [] }),
            recipe({ recipe: null }),
            recipe({ recipe: 'text' }),
            recipe({ recipeId: '' }),
            ids('environments', ['go', 'go']),
            ids('customRecipes', ['go', 'go']),
            ids('environments', ['a', 'A', 'a ', 'á', 'ａ']),
            ids('customRecipes', ['a', 'A', 'a ', 'á', 'ａ']),
            { environments: [{ recipeId: 'go' }], customRecipes: [{ recipeId: 'go', recipe: {} }] },
            { environments: [] },
            { customRecipes: [] },
            { environments: null, customRecipes: [] },
            { environments: {}, customRecipes: [] },
            { environments: ['go'], customRecipes: [] },
            { environments: [['go']], customRecipes: [] },
            { environments: [], customRecipes: [{ recipeId: 'my-tool' }] },
            [],
            [[], []],
            null,
            'text',
            1,
        ],
        call: ({ profileUpdateSchema }, input) => {
            const schema = profileUpdateSchema as unknown as { safeParse: (value: unknown) => { data?: Profile } }
            const { data } = schema.safeParse(input)
            if (!data) return null
            return {
                environments: data.environments.map(({ recipeId, pinnedVersion, customPath, enabled }) => ({
                    recipeId,
                    pinnedVersion: pinnedVersion ?? null,
                    customPath: customPath ?? null,
                    enabled: enabled ?? true,
                })),
                customRecipes: data.customRecipes,
            }
        },
    }),
]
