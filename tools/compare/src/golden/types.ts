type Exports = Record<string, (...input: unknown[]) => unknown>

/** A function of the original whose results the new hub has to repeat. It must not need a database or a request. */
export type GoldenFunction = {
    /** Names the file with the results. */
    name: string
    /** The file of the original that exports it. */
    file: string
    /** The inputs as they are written down, so that a test in another language can read them. */
    inputs: () => unknown[] | Promise<unknown[]>
    call: (exports: Exports, input: never) => unknown
}

/** Keeps the type of the input, which only the description itself knows. */
export const defineGolden = <Input>(
    golden: Omit<GoldenFunction, 'inputs' | 'call'> & {
        inputs: () => Input[] | Promise<Input[]>
        call: (exports: Exports, input: Input) => unknown
    },
): GoldenFunction => golden

export type GoldenCase = { input: unknown; output?: unknown; error?: string }
