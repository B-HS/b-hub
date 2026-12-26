import { defineGolden } from '../../golden/types'

type Schema = { safeParse: (value: unknown) => { success: boolean; data?: unknown; error?: { issues: Array<{ message: string }> } } }

const MESSAGE_KEY = /^(validation|error)[.]/
const OTHER_MESSAGE = 'error.invalidInput'
/** Characters that JavaScript and Rust may not both take for white space, and some that change their length in small letters. */
const [NEXT_LINE = '', WIDE_SPACE = '', BYTE_ORDER_MARK = '', KELVIN = '', DOTTED_I = '', EMOJI = ''] = [
    0x85, 0x3000, 0xfeff, 0x212a, 0x130, 0x1f600,
].map((code) => String.fromCodePoint(code))

export const TRIP_VISITOR_GOLDEN = [
    defineGolden<unknown>({
        name: 'usernames',
        file: 'src/entities/trip/profile/profile.validate.ts',
        inputs: () => [
            'visitor',
            ' Visitor ',
            'a.b_c',
            '123',
            '...',
            'ab',
            '  ab  ',
            '',
            'a'.repeat(30),
            'A'.repeat(31),
            ' '.repeat(10) + 'a'.repeat(30),
            'a b',
            'a-b',
            'a@b.c',
            '이름입니다',
            '가나',
            `${WIDE_SPACE}wide${BYTE_ORDER_MARK}`,
            `${NEXT_LINE}next`,
            `${KELVIN}elvin`,
            `${DOTTED_I}stanbul`,
            DOTTED_I + 'a',
            EMOJI,
            EMOJI + 'a',
            EMOJI.repeat(15),
            EMOJI.repeat(16),
            'abc\n',
            'a\nb',
            null,
            3,
            ['abc'],
        ],
        call: ({ usernameChangeSchema }, value) => {
            const result = (usernameChangeSchema as unknown as Schema).safeParse(value)
            if (result.success) return { value: result.data }
            const message = result.error?.issues[0]?.message ?? ''
            return { issue: MESSAGE_KEY.test(message) ? message : OTHER_MESSAGE }
        },
    }),
]
