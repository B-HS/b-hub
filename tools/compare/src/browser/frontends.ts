import { Glob, spawn } from 'bun'
import { exists, mkdir, rm } from 'node:fs/promises'
import { resolve } from 'node:path'
import { CACHE_DIR, PROJECTS_DIR } from '../config'
import { getApp, getAppUrl, type AppName } from './apps'
import { GATEWAY_PORT } from './gateway'

const COPIES_DIR = resolve(CACHE_DIR, 'apps')
const LOGS_DIR = resolve(CACHE_DIR, 'browser')
const COPIED_FROM = '.copied-from'
const BUILT_FROM = '.built-from'
const WORKSPACE_PACKAGES = '{app,apps,packages}/*/node_modules'
const BUILD_DIR = '.next'
const KEPT_BUILD_DIR = '.next-built'
const NEXT_PROGRAM = 'node_modules/next/dist/bin/next'
const START_TIMEOUT_MS = 60_000
const START_POLL_MS = 100

/** The operating system refuses every connection that would leave this machine, whatever the program tries. */
export const LOCAL_ONLY = [
    'sandbox-exec',
    '-p',
    '(version 1)(allow default)(deny network-outbound)(allow network-outbound (remote ip "localhost:*"))(allow network-outbound (remote unix-socket))',
]

export const run = async (command: string[], options: { cwd?: string; env?: Record<string, string>; log?: string } = {}) => {
    const child = spawn(command, {
        cwd: options.cwd,
        env: options.env ?? { PATH: process.env.PATH ?? '', HOME: process.env.HOME ?? '' },
        stdout: options.log ? Bun.file(options.log) : 'pipe',
        stderr: options.log ? Bun.file(`${options.log}.error`) : 'inherit',
    })
    const output = child.stdout instanceof ReadableStream ? await new Response(child.stdout).text() : ''
    if ((await child.exited) !== 0) throw new Error(`실행 실패: ${command.slice(0, 4).join(' ')}${options.log ? ` (${options.log})` : ''}`)
    return output.trim()
}

const createEnvironment = (name: AppName, certificate: string) => ({
    PATH: process.env.PATH ?? '',
    HOME: CACHE_DIR,
    NODE_ENV: 'production',
    TZ: 'UTC',
    NEXT_TELEMETRY_DISABLED: '1',
    NODE_EXTRA_CA_CERTS: certificate,
    NODE_OPTIONS: `--import=${resolve(import.meta.dir, 'network-guard.ts')}`,
    GATEWAY_PORT: String(GATEWAY_PORT),
    NEXT_FONT_GOOGLE_MOCKED_RESPONSES: resolve(import.meta.dir, 'google-fonts.cjs'),
    ...getApp(name).environment,
})

const cloneDirectory = async (from: string, to: string) => {
    await rm(to, { recursive: true, force: true })
    await run(['cp', '-c', '-R', from, to])
}

const isFrom = async (marker: string, commit: string) => (await exists(marker)) && (await Bun.file(marker).text()) === commit

/** Copies what is committed. Environment files stay behind, and the project itself is never changed. */
const copyProject = async (name: AppName) => {
    const { directory, workspace } = getApp(name)
    const project = resolve(PROJECTS_DIR, directory)
    const copy = resolve(COPIES_DIR, directory)
    const commit = await run(['git', '-C', project, 'rev-parse', 'HEAD'])
    const marker = resolve(copy, COPIED_FROM)
    if (await isFrom(marker, commit)) return { copy, commit }
    await rm(copy, { recursive: true, force: true })
    await mkdir(copy, { recursive: true })
    const archive = resolve(COPIES_DIR, `${name}.tar`)
    await run(['git', '-C', project, 'archive', '--output', archive, 'HEAD', '--', '.', ':(exclude,glob)**/.env*'])
    await run(['tar', '-x', '-f', archive, '-C', copy])
    const nested = workspace ? await Array.fromAsync(new Glob(WORKSPACE_PACKAGES).scan({ cwd: project, onlyFiles: false })) : []
    const installed = ['node_modules', ...nested]
    for (const directoryOfPackages of installed) await cloneDirectory(resolve(project, directoryOfPackages), resolve(copy, directoryOfPackages))
    await Bun.write(marker, commit)
    return { copy, commit }
}

const isServing = async (url: string) => {
    try {
        return (await fetch(url, { redirect: 'manual' })).status < 500
    } catch {
        return false
    }
}

/** Finds Next.js where the package manager put it, next to the app or at the top of its repository. */
const findNext = async (copy: string, served: string) => {
    const local = resolve(served, NEXT_PROGRAM)
    return (await exists(local)) ? local : resolve(copy, NEXT_PROGRAM)
}

/**
 * Builds the frontend like production does and serves it. The hub has to run already, because pages are rendered while building.
 * A running frontend renews its pages on disk, so every start begins with the untouched build.
 */
export const startFrontend = async (name: AppName, certificate: string) => {
    const { port, workspace = '.', preparations = [], bundle } = getApp(name)
    const { copy, commit } = await copyProject(name)
    const served = resolve(copy, workspace)
    const marker = resolve(served, BUILT_FROM)
    const env = createEnvironment(name, certificate)
    const next = [...LOCAL_ONLY, 'node', await findNext(copy, served)]
    const log = resolve(LOGS_DIR, `${name}.build.log`)
    if (!(await isFrom(marker, commit))) {
        for (const command of preparations) await run([...LOCAL_ONLY, ...command], { cwd: copy, env, log })
        if (!bundle) {
            await run([...next, 'build'], { cwd: served, env, log })
            await cloneDirectory(resolve(served, BUILD_DIR), resolve(served, KEPT_BUILD_DIR))
        }
        await Bun.write(marker, commit)
    }
    if (!bundle) await cloneDirectory(resolve(served, KEPT_BUILD_DIR), resolve(served, BUILD_DIR))
    const command = bundle
        ? [...LOCAL_ONLY, 'node', resolve(import.meta.dir, 'serve-function.ts'), resolve(copy, bundle), String(port)]
        : [...next, 'start', '--port', String(port), '--hostname', '127.0.0.1']
    const child = spawn(command, {
        cwd: served,
        env,
        stdout: Bun.file(resolve(LOGS_DIR, `${name}.log`)),
        stderr: Bun.file(resolve(LOGS_DIR, `${name}.error.log`)),
    })
    const deadline = Date.now() + START_TIMEOUT_MS
    while (!(await isServing(`http://127.0.0.1:${port}/`))) {
        if (child.exitCode !== null) throw new Error(`${name} 이 시작 중 종료됐습니다. .cache/browser/${name}.error.log 를 확인하세요`)
        if (Date.now() > deadline) throw new Error(`${name} 시작 시간 초과`)
        await Bun.sleep(START_POLL_MS)
    }
    return {
        url: getAppUrl(name),
        stop: async () => {
            child.kill()
            await child.exited
        },
    }
}
