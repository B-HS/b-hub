import { resolve } from 'node:path'
import { Glob } from 'bun'
import type { GoldenFunction } from './types'

export const GOLDEN_DIR = resolve(import.meta.dir, '../../golden')

/** Files that this command cannot make again, with what does. */
const MADE_ELSEWHERE: ReadonlyMap<string, string> = new Map([['trip/unused-uploads', 'DB 가 있어야 한다. src/apps/trip/golden-uploads.ts 로 만든다']])

/** Names the files with results. The other files there are inputs. */
export const listGoldenFiles = () => [...new Glob('*/*.json').scanSync(GOLDEN_DIR)].map((file) => file.replace(/\.json$/, '')).toSorted()

/** Finds files that nothing describes. Nobody would notice when these no longer agree with the original. */
export const findUndescribed = (files: string[], functions: Readonly<Record<string, Pick<GoldenFunction, 'name'>[]>>) => {
    const described = new Set(Object.entries(functions).flatMap(([app, goldens]) => goldens.map(({ name }) => `${app}/${name}`)))
    return files.filter((file) => !described.has(file) && !MADE_ELSEWHERE.has(file))
}
