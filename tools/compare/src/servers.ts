import { spawn } from 'bun'
import { mkdir, rm, symlink } from 'node:fs/promises'
import { resolve } from 'node:path'
import { CACHE_DIR, ORIGIN_DIR, RUST_BINARY, SIDE_CONFIG, createServerEnv, type Side } from './config'
import { READY_PATH } from './platform'

const ORIGIN_RUN_DIR = resolve(CACHE_DIR, 'origin')
const ORIGIN_BUNDLE = resolve(ORIGIN_RUN_DIR, 'api/hub.js')
const EXPORTED_APP = /fetch: (\w+)\.fetch(?=,?\s*\})/
const START_TIMEOUT_MS = 20_000
const START_POLL_MS = 50
const STOP_TIMEOUT_MS = 5000

export const buildOrigin = async () => {
    await rm(ORIGIN_RUN_DIR, { recursive: true, force: true })
    await mkdir(ORIGIN_RUN_DIR, { recursive: true })
    await Promise.all(['node_modules', 'public'].map((name) => symlink(resolve(ORIGIN_DIR, name), resolve(ORIGIN_RUN_DIR, name))))
    const child = spawn(['bun', 'build', resolve(ORIGIN_DIR, 'index.ts'), '--outfile', ORIGIN_BUNDLE, '--target', 'bun', '--format', 'esm'], {
        cwd: ORIGIN_RUN_DIR,
        env: { PATH: process.env.PATH ?? '', HOME: CACHE_DIR },
        stdout: 'ignore',
        stderr: 'inherit',
    })
    if ((await child.exited) !== 0) throw new Error('원본 번들 생성 실패')
    const bundle = await Bun.file(ORIGIN_BUNDLE).text()
    if (!EXPORTED_APP.test(bundle)) throw new Error('원본 번들에서 앱을 찾지 못했습니다')
    await Bun.write(ORIGIN_BUNDLE, bundle.replace(EXPORTED_APP, 'fetch: $1.fetch, routes: $1.routes'))
}

const SERVER_COMMAND = {
    origin: ['bun', '--preload', resolve(import.meta.dir, 'origin-preload.ts'), resolve(import.meta.dir, 'origin-server.ts')],
    rust: [RUST_BINARY],
} as const satisfies Record<Side, string[]>

const isServing = async (url: string) => {
    try {
        return (await fetch(url)).ok
    } catch {
        return false
    }
}

type ServerOptions = {
    environment?: Record<string, string>
    /** A command that runs the server, such as a sandbox. */
    runner?: string[]
}

export const startServer = async (kind: Side, side: Side = kind, { environment = {}, runner = [] }: ServerOptions = {}) =>
    launchServer(side, {
        command: [...runner, ...SERVER_COMMAND[kind]],
        directory: ORIGIN_RUN_DIR,
        environment: { ...createServerEnv(side), ORIGIN_BUNDLE, ...environment },
    })

/** Runs the new hub without the original one. */
export const startHub = async (side: Side, environment: Record<string, string> = {}) => {
    await mkdir(CACHE_DIR, { recursive: true })
    return launchServer(side, { command: [RUST_BINARY], directory: CACHE_DIR, environment: { ...createServerEnv(side), ...environment } })
}

export type ServerLaunch = {
    command: string[]
    directory: string
    /** All of its settings. Those of this process are not passed on. */
    environment: Record<string, string>
    /** An address that answers once the server can be used. */
    readyPath?: string
}

export type RunningServer = { baseUrl: string; stop: () => Promise<void> }

export const launchServer = async (
    side: Side,
    { command, directory, environment, readyPath = READY_PATH.hub }: ServerLaunch,
): Promise<RunningServer> => {
    const baseUrl = `http://127.0.0.1:${SIDE_CONFIG[side].port}`
    const readyUrl = `${baseUrl}${readyPath}`
    if (await isServing(readyUrl)) throw new Error(`${side} 포트에 이전 서버가 남아 있습니다: ${baseUrl}`)
    const logs = { stdout: Bun.file(resolve(CACHE_DIR, `${side}.log`)), stderr: Bun.file(resolve(CACHE_DIR, `${side}.error.log`)) }
    // A server writes over the lines of an earlier one, which would leave the end of a longer log.
    await Promise.all(Object.values(logs).map(async (log) => Bun.write(log, '')))
    const child = spawn(command, { cwd: directory, env: environment, ...logs })
    const deadline = Date.now() + START_TIMEOUT_MS
    while (!(await isServing(readyUrl))) {
        if (child.exitCode !== null) throw new Error(`${side} 서버가 시작 중 종료됐습니다. .cache/${side}.error.log 를 확인하세요`)
        if (Date.now() > deadline) throw new Error(`${side} 서버 시작 시간 초과`)
        await Bun.sleep(START_POLL_MS)
    }

    const stop = async () => {
        child.kill()
        // An original may still wait for something that never comes.
        await Promise.race([child.exited, Bun.sleep(STOP_TIMEOUT_MS)])
        if (child.exitCode === null) child.kill('SIGKILL')
        await child.exited
    }

    return { baseUrl, stop }
}
