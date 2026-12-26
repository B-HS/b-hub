import { resolve } from 'node:path'
import { spawn } from 'bun'
import { CACHE_DIR } from './config'
import { GOLDEN_DIR, findUndescribed, listGoldenFiles } from './golden/files'
import { GOLDEN_FUNCTIONS } from './golden/index'
import type { GoldenCase, GoldenFunction } from './golden/types'
import { LAZY_ORIGIN, RBMS_ORIGIN, SITES_ORIGIN, prepareOrigin, type OriginSource } from './origins'

const CHECK_FLAG = '--check'
const ORIGINS: Record<string, OriginSource> = {
    iidx: SITES_ORIGIN,
    lazy: LAZY_ORIGIN,
    luck: SITES_ORIGIN,
    rbms: RBMS_ORIGIN,
    shared: SITES_ORIGIN,
    trip: SITES_ORIGIN,
}

const args = process.argv.slice(2)
const isCheck = args.includes(CHECK_FLAG)
const [appName, ...names] = args.filter((arg) => arg !== CHECK_FLAG)
const appNames = appName ? [appName] : Object.keys(GOLDEN_FUNCTIONS)

const evaluate = async (app: string, { name }: GoldenFunction, directory: string): Promise<GoldenCase[]> => {
    const outputPath = resolve(CACHE_DIR, 'golden', app, `${name}.json`)
    const preloads = ['origin-preload.ts', 'origin/next-preload.ts'].flatMap((file) => ['--preload', resolve(import.meta.dir, file)])
    // Only Next.js apps have the modules that the second one replaces.
    const used = app === 'lazy' ? preloads.slice(0, 2) : preloads
    const child = spawn(['bun', '--no-env-file', ...used, resolve(import.meta.dir, 'golden/run.ts'), app, name, outputPath], {
        cwd: directory,
        // Nothing listens at this address, so a function that asks another server fails.
        env: { PATH: process.env.PATH ?? '', HOME: CACHE_DIR, TZ: 'UTC', NODE_ENV: 'production', UPSTREAM_ORIGIN: 'http://127.0.0.1:1' },
        stdout: 'inherit',
        stderr: 'inherit',
    })
    if ((await child.exited) !== 0) throw new Error(`${app} ${name} 의 결과를 만들지 못했습니다`)
    return Bun.file(outputPath).json()
}

/** One case in each line, so that a change shows which ones differ. */
const writeCases = (origin: { revision: string; file: string }, cases: GoldenCase[]) =>
    `{\n    "origin": ${JSON.stringify(origin)},\n    "cases": [\n${cases.map((entry) => `        ${JSON.stringify(entry)}`).join(',\n')}\n    ]\n}\n`

const changed: string[] = []
for (const app of appNames) {
    const [origin, functions] = [ORIGINS[app], GOLDEN_FUNCTIONS[app]]
    if (!origin || !functions) throw new Error(`해당하는 앱이 없습니다: ${app}`)
    const selected = functions.filter(({ name }) => names.length === 0 || names.includes(name))
    if (selected.length === 0) throw new Error(`해당하는 함수가 없습니다: ${names.join(', ')}`)
    const directory = await prepareOrigin(origin)
    for (const golden of selected) {
        const text = writeCases({ revision: origin.revision, file: golden.file }, await evaluate(app, golden, directory))
        const file = Bun.file(resolve(GOLDEN_DIR, app, `${golden.name}.json`))
        const isSame = (await file.exists()) && (await file.text()) === text
        if (!isSame) changed.push(`${app} ${golden.name}`)
        if (!isCheck && !isSame) await Bun.write(file, text)
        process.stdout.write(`${app} ${golden.name}: ${isSame ? '그대로' : isCheck ? '다름' : '저장함'}\n`)
    }
}
const undescribed = findUndescribed(listGoldenFiles(), GOLDEN_FUNCTIONS).filter((file) => appNames.some((app) => file.startsWith(`${app}/`)))
for (const file of undescribed) process.stdout.write(`${file}: 정의 없음\n`)
process.exit(isCheck && changed.length + undescribed.length > 0 ? 1 : 0)
