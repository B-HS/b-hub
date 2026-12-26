import { resolve } from 'node:path'
import { defineGolden } from '../../golden/types'

type Schema = { safeParse: (body: unknown) => { error?: { issues: { path: PropertyKey[] }[] } } }

const ACCOUNT = { api_version: 1, id: 'new_player', password: 'local-password-1', email: 'new@example.com', name: 'New' }
const SIGN_IN = { api_version: 1, id: 'kuro_neko', password: 'x', email: null, name: null }

const IDS = ['a', 'A-_9', 'a'.repeat(64), 'a'.repeat(65), '', 'a b', 'á', 'ａ', 'guest', 'GuesT', 'guests', '한글', 'a\n', 'a\u{200b}', 1, null]
const PASSWORDS = [
    '1234567',
    '12345678',
    '비밀번호12',
    '비밀번호1234',
    '\u{1f600}'.repeat(4),
    '\u{1f600}'.repeat(3),
    'a'.repeat(128),
    'a'.repeat(129),
    '',
    1,
    null,
]
const EMAILS = [
    ...['a@b.co', 'A.b+c_d-e@Ex-ample.co.kr', "o'neil@example.com", 'a@b.c', 'a@b', '@b.co', 'a@', 'a b@c.de', '.a@b.co', 'a.@b.co', 'a..b@c.de'],
    ...[
        'a@-b.co',
        'a@b-.co',
        'a@b..co',
        'a@b.co.',
        '한@b.co',
        'a@한.kr',
        'a@b.한국',
        ' a@b.co',
        'a@b.co ',
        'a@b.co\n',
        '"a"@b.co',
        'a@[127.0.0.1]',
        'a@b.c1',
        '',
    ],
    ...[`${'a'.repeat(243)}@example.com`, `${'a'.repeat(244)}@example.com`, 1, null],
]
const NAMES = ['', 'a', '\u{1f600}'.repeat(32), '\u{1f600}'.repeat(33), 'a'.repeat(64), 'a'.repeat(65), 1, null]
const VERSIONS = [0, 1, 1.5, 2, -1, '1', null]
const BODIES = [{}, null, [], 'text', 1]

const without = (body: Record<string, unknown>, name: string) => Object.fromEntries(Object.entries(body).filter(([key]) => key !== name))

const createVariants = (schema: string, body: Record<string, unknown>) =>
    [
        ...IDS.map((id) => ({ ...body, id })),
        ...PASSWORDS.map((password) => ({ ...body, password })),
        ...EMAILS.map((email) => ({ ...body, email })),
        ...NAMES.map((name) => ({ ...body, name })),
        ...VERSIONS.map((api_version) => ({ ...body, api_version })),
        ...Object.keys(body).map((name) => without(body, name)),
        { ...body, unknown: { nested: true } },
        ...BODIES,
    ].map((variant) => ({ schema, body: variant }))

type AppError = { message: string; statusCode: number }
type ErrorFunctions = { createAppError: (code: string) => AppError }

const readErrorCodes = async () => {
    const { ERROR_CODE }: { ERROR_CODE: Record<string, string> } = await import(resolve(process.cwd(), 'src/server/lib/error-code.ts'))
    return Object.values(ERROR_CODE)
}

/** Which field of an account the original refuses first, or `null` if it accepts everything. */
export const RBMS_ACCOUNT_GOLDEN = [
    defineGolden({
        name: 'account-input',
        file: 'src/server/dto/auth.ts',
        inputs: () => [
            ...createVariants('accountSchema', ACCOUNT),
            ...createVariants('loginSchema', SIGN_IN),
            ...createVariants('sessionLoginSchema', SIGN_IN),
            ...[{ label: '' }, { label: 'a'.repeat(64) }, { label: 'a'.repeat(65) }, { label: 1 }, { label: null }, {}].map((body) => ({
                schema: 'tokenIssueSchema',
                body,
            })),
        ],
        call: (exports, { schema, body }) => {
            const { error } = (exports as unknown as Record<string, Schema>)[schema]?.safeParse(body) ?? {}
            return error ? error.issues[0]?.path.map(String).join('.') || 'body' : null
        },
    }),
    defineGolden({
        name: 'error-code',
        file: 'src/server/lib/error.ts',
        inputs: readErrorCodes,
        call: (exports, code) => {
            const { message, statusCode } = (exports as unknown as ErrorFunctions).createAppError(code)
            return { message, status: statusCode }
        },
    }),
]
