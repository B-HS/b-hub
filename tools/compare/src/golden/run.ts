import { resolve } from 'node:path'
import { GOLDEN_FUNCTIONS } from './index'
import type { GoldenCase } from './types'

/** Runs inside the folder of the original, after the modules of Next.js were replaced. */
const [appName = '', name = '', outputPath = ''] = process.argv.slice(2)
const golden = GOLDEN_FUNCTIONS[appName]?.find((candidate) => candidate.name === name)
if (!golden) throw new Error(`해당하는 함수가 없습니다: ${appName} ${name}`)

/** JSON would turn these into `null` or leave them out without a word. */
const assertWritable = (value: unknown): void => {
    if (typeof value === 'number' && !Number.isFinite(value)) throw new Error(`JSON 으로 적을 수 없는 숫자입니다: ${value}`)
    if (value instanceof Map || value instanceof Set || ArrayBuffer.isView(value) || typeof value === 'bigint' || typeof value === 'function') {
        throw new Error('JSON 으로 적을 수 없는 값입니다. call 에서 배열이나 글자로 바꾸세요')
    }
    if (typeof value === 'object' && value !== null) for (const child of Object.values(value)) assertWritable(child)
}

const exports = await import(resolve(process.cwd(), golden.file))

const evaluate = async (input: unknown): Promise<GoldenCase> => {
    // The function gets what a test will read, which is not always what was meant. `-0` becomes `0`, for example.
    const written: unknown = JSON.parse(JSON.stringify(input))
    const attempt = async () => {
        try {
            return { output: (await golden.call(exports, written as never)) ?? null }
        } catch (error) {
            return { error: error instanceof Error ? error.message : String(error) }
        }
    }
    const result = await attempt()
    assertWritable(result)
    return { input: written, ...result }
}

const cases: GoldenCase[] = []
for (const input of await golden.inputs()) {
    assertWritable(input)
    cases.push(await evaluate(input))
}
await Bun.write(outputPath, JSON.stringify(cases))
