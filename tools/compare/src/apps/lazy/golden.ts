import { defineGolden } from '../../golden/types'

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
]
