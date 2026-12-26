import { existsSync } from 'node:fs'
import { mkdir } from 'node:fs/promises'
import { resolve } from 'node:path'
import { spawn } from 'bun'
import { CACHE_DIR, PROJECTS_DIR } from './config'

const ORIGINS_DIR = resolve(CACHE_DIR, 'origins')
const COMPLETE_MARK = '.compare-ready'
const LEFT_OUT = ['node_modules', '.git', '.next', '.env', '.env.*', '*.db']

export type OriginSource = {
    /** Names the copy. */
    name: string
    /** The setting that says where the source is. */
    variable: string
    /** Used without that setting. */
    directory?: string
    /** The commit that the new hub is written against. A folder without a history is copied as it is. */
    revision: string
    /** The part of the repository that holds the package. */
    subdirectory?: string
}

/** The sites that share one Next.js app. */
export const SITES_ORIGIN: OriginSource = {
    name: 'sites',
    variable: 'SITES_ORIGIN_DIR',
    directory: resolve(PROJECTS_DIR, 'gumyo.net'),
    revision: 'df64040',
}

export const LAZY_ORIGIN: OriginSource = { name: 'lazy', variable: 'LAZY_ORIGIN_DIR', revision: 'fdfc4d5', subdirectory: 'server' }

export const RBMS_ORIGIN: OriginSource = { name: 'rbms', variable: 'RBMS_ORIGIN_DIR', revision: '5404662', subdirectory: 'web' }

const environment = { PATH: process.env.PATH ?? '', HOME: process.env.HOME ?? '' }

const run = async (command: string[], directory?: string) => {
    const child = spawn(command, { cwd: directory, env: environment, stdin: 'ignore', stdout: 'pipe', stderr: 'pipe' })
    const [output, errorOutput, exitCode] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited])
    if (exitCode !== 0) throw new Error(`${command.slice(0, 3).join(' ')} 실패(${exitCode}): ${errorOutput}`)
    return output.trim()
}

const findSource = ({ variable, directory }: OriginSource) => {
    const source = process.env[variable] ?? directory
    if (!source) throw new Error(`원본의 위치를 ${variable} 로 알려 주세요`)
    if (!existsSync(source)) throw new Error(`원본이 없습니다: ${source}`)
    return resolve(source)
}

/** The copy only has files of the commit, so the settings of a real server that lie beside them stay out of reach. */
const createArchive = async (source: string, { revision, subdirectory }: OriginSource, archive: string) => {
    if (existsSync(resolve(source, '.git'))) {
        await run(['git', '-C', source, 'archive', '--output', archive, `${revision}${subdirectory ? `:${subdirectory}` : ''}`])
        return
    }
    await run(['tar', ...LEFT_OUT.map((pattern) => `--exclude=${pattern}`), '-cf', archive, '-C', resolve(source, subdirectory ?? '.'), '.'])
}

export const findOriginDirectory = ({ name, revision }: OriginSource) => resolve(ORIGINS_DIR, `${name}-${revision}`)

const prepared = new Map<string, Promise<string>>()

const copyOrigin = async (origin: OriginSource) => {
    const directory = findOriginDirectory(origin)
    if (existsSync(resolve(directory, COMPLETE_MARK))) return directory
    await mkdir(directory, { recursive: true })
    const archive = `${directory}.tar`
    await createArchive(findSource(origin), origin, archive)
    await run(['tar', '-xf', archive, '-C', directory])
    await run(['bun', 'install', '--frozen-lockfile', '--ignore-scripts'], directory)
    await Bun.write(resolve(directory, COMPLETE_MARK), '')
    return directory
}

/** Copies the original and installs what it needs, once for each commit. */
export const prepareOrigin = async (origin: OriginSource) => {
    const directory = findOriginDirectory(origin)
    const preparation = prepared.get(directory) ?? copyOrigin(origin)
    prepared.set(directory, preparation)
    return preparation
}
