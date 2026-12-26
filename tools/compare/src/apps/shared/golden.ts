import { defineGolden } from '../../golden/types'

/** These functions belong to the language, so it does not matter which file is loaded. */
const FILE = 'src/shared/lib/image-file.ts'
const WHITE_SPACE = [
    0x9, 0xa, 0xb, 0xc, 0xd, 0x20, 0x85, 0xa0, 0x1680, 0x180e, 0x2000, 0x200a, 0x200b, 0x2028, 0x2029, 0x202f, 0x205f, 0x3000, 0xfeff,
]
/** Escapes of JSON for each of these. */
const ESCAPED = [0x0, 0x8, 0x9, 0xa, 0xb, 0xc, 0xd, 0x1f, 0x22, 0x5c, 0x2f, 0x7f, 0x2028, 0x2029]
    .map((code) => `${String.fromCharCode(92)}u${code.toString(16).padStart(4, '0')}`)
    .join('')

export const SHARED_GOLDEN = [
    defineGolden<string>({
        name: 'json-text',
        file: FILE,
        inputs: () => [
            '[0,-0,-0.0,1.0,-1.0,1e3,1.50,100000000000000000000,1e20,1e21,123456789012345678901234,1.5e300,5e-324]',
            '[0.1,0.000001,0.0000012,1e-7,-1.25e-9,123.456,0.30000000000000004,1.7976931348623157e308,1408307491801679.2,214644441846758.12,5e-324,-0.5]',
            `[${[-1074, -791, -44, -24, 89, 1023].map((exponent) => 2 ** exponent).join()}]`,
            '[9007199254740991,9007199254740992,9007199254740993,18446744073709551615,-9223372036854775808]',
            '{"b":1,"10":2,"a":{"2":[],"1":{}},"2":3,"02":4,"0":5,"-1":6,"4294967294":7,"4294967295":8,"1.5":9,"+3":10}',
            '{"\u{20000}":1,"\u{fffd}":2,"가":3,"B":4,"b":5,"":6}',
            `["${ESCAPED}","한글 \u{1f600}"]`,
            '{"a":1,"b":2,"a":3}',
            '[null,true,false,"",{},[]]',
        ],
        call: (_, input) => {
            const sortKeys = (value: unknown): unknown => {
                if (Array.isArray(value)) return value.map(sortKeys)
                if (value === null || typeof value !== 'object') return value
                const entries = Object.entries(value).toSorted(([left], [right]) => (left < right ? -1 : 1))
                return Object.fromEntries(entries.map(([key, entry]) => [key, sortKeys(entry)]))
            }
            const value: unknown = JSON.parse(input)
            return { text: JSON.stringify(value), sorted: JSON.stringify(sortKeys(value)) }
        },
    }),
    defineGolden<number>({
        name: 'round',
        file: FILE,
        inputs: () => [
            ...[0, 0.5, 1.5, 2.5, -0.5, -1.5, -2.5, 0.49999999999999994, -0.49999999999999994, -0.5000000000000001, 1.4999999999999998],
            ...[-1e-20, 4503599627370495.5, -4503599627370495.5, 4503599627370497, 9007199254740991, -9007199254740991, 1e300, 1234.5678, -1234.5678],
        ],
        call: (_, input) => Math.round(input),
    }),
    defineGolden<string>({
        name: 'integer',
        file: FILE,
        inputs: () => [
            '0',
            '-0',
            '3',
            '3.0',
            '-3.0',
            '3e2',
            '3.5',
            '1e-3',
            '9007199254740991',
            '9007199254740992',
            '-9007199254740991.0',
            '1e21',
            '18446744073709551615',
        ],
        call: (_, input) => {
            const value: unknown = JSON.parse(input)
            return Number.isSafeInteger(value) ? value : null
        },
    }),
    defineGolden<string>({
        name: 'text',
        file: FILE,
        inputs: () => [
            ...WHITE_SPACE.map((code) => String.fromCodePoint(code)).map((space) => `${space}a${space}b${space}`),
            '',
            ' \u{feff}\n ',
            '가\u{1f600}',
        ],
        call: (_, input) => ({ trimmed: input.trim(), length: input.length }),
    }),
]
