import { spawn } from 'bun'
import { mkdir } from 'node:fs/promises'
import { resolve } from 'node:path'
import { CACHE_DIR, CRON_SECRET, ORIGIN_DIR, PROJECTS_DIR, SIDE_CONFIG, type Side } from '../config'
import { AI_UPSTREAM } from '../cases/ai'
import { authSuite } from '../cases/auth'
import { MAILBOX, MAIL_UPSTREAM } from '../cases/mail'
import { weatherSuite } from '../cases/weather'
import { connectMailAccounts, resetDatabases } from '../database'
import { resetMailboxes } from '../mailbox'
import { buildOrigin, startServer } from '../servers'
import { createSmtpServer } from '../smtp'
import { createUpstreamServer } from '../upstream'
import { APPS, UPLOAD_URL, type AppName } from './apps'
import { createCertificate } from './certificate'
import { LOCAL_ONLY, run, startFrontend } from './frontends'
import { UPLOAD_PORT, startGateway } from './gateway'
import { WEB_RESUME } from './web-resume'

const UPLOAD_SOURCE = 'deploy/upload-server'
const UPLOAD_DIR = resolve(CACHE_DIR, 'apps/upload-server')
const START_TIMEOUT_MS = 10_000
const START_POLL_MS = 100

/** Runs the program that received files for the original hub. It asks the hub for permission and stores the files in the stand-in. */
const startUploadServer = async () => {
    const { port, upstreamPort } = SIDE_CONFIG.origin
    await mkdir(UPLOAD_DIR, { recursive: true })
    const archive = resolve(CACHE_DIR, 'apps/upload-server.tar')
    await run(['git', '-C', ORIGIN_DIR, 'archive', '--output', archive, `HEAD:${UPLOAD_SOURCE}`])
    await run(['tar', '-x', '-f', archive, '-C', UPLOAD_DIR])
    await run(['bun', 'install', '--frozen-lockfile'], { cwd: UPLOAD_DIR, log: resolve(CACHE_DIR, 'browser/upload-server.install.log') })
    const child = spawn([...LOCAL_ONLY, 'bun', '--no-env-file', '--preload', resolve(import.meta.dir, '../origin-preload.ts'), 'index.ts'], {
        cwd: UPLOAD_DIR,
        env: {
            PATH: process.env.PATH ?? '',
            HOME: CACHE_DIR,
            PORT: String(UPLOAD_PORT),
            HUB_BASE_URL: `http://127.0.0.1:${port}`,
            UPLOAD_SERVER_SECRET: CRON_SECRET,
            UPSTREAM_ORIGIN: `http://127.0.0.1:${upstreamPort}`,
            R2_END_POINT: `http://127.0.0.1:${upstreamPort}/r2`,
            R2_ACCESS_KEY_ID: 'compare-r2-id',
            R2_SECRET_ACCESS_KEY: 'compare-r2-secret',
            R2_BUCKET: 'compare-bucket',
        },
        stdout: Bun.file(resolve(CACHE_DIR, 'browser/upload-server.log')),
        stderr: Bun.file(resolve(CACHE_DIR, 'browser/upload-server.error.log')),
    })
    const deadline = Date.now() + START_TIMEOUT_MS
    const isServing = async () => {
        try {
            return (await fetch(`http://127.0.0.1:${UPLOAD_PORT}/health`)).ok
        } catch {
            return false
        }
    }
    while (!(await isServing())) {
        if (child.exitCode !== null || Date.now() > deadline) throw new Error('업로드 서버를 시작하지 못했습니다')
        await Bun.sleep(START_POLL_MS)
    }
    return {
        stop: async () => {
            child.kill()
            await child.exited
        },
    }
}

const SEED_ADMIN_ID = 'compare-user-admin'
/** The policies of the frontends accept profile pictures from the hosts of Google and GitHub only. */
const SEED_PICTURE_ORIGIN = 'https://example.test/admin.png'
const PICTURE_ORIGIN = 'https://lh3.googleusercontent.com/admin.png'

const toSqlText = (value: unknown) => `'${JSON.stringify(value).replaceAll('\\', '\\\\').replaceAll("'", "\\'")}'`

const adjustSeed = (seed: string, ownerId: string) =>
    [
        seed.replaceAll(SEED_ADMIN_ID, ownerId).replaceAll(SEED_PICTURE_ORIGIN, PICTURE_ORIGIN),
        `UPDATE resumes SET data = ${toSqlText(WEB_RESUME)} WHERE type = 'web';`,
    ].join('\n')

/** The blog only shows the log of its owner, whose id is written in its code. */
const readOwnerId = async () => {
    const constants = await Bun.file(resolve(PROJECTS_DIR, APPS.bblog.directory, APPS.bblog.workspace, 'lib/constants.ts')).text()
    const ownerId = constants.match(/OWNER_USER_ID = '([^']+)'/)?.[1]
    if (!ownerId) throw new Error('bblog 의 소유자 ID 를 찾지 못했습니다')
    return ownerId
}

export const resetData = async () => {
    const ownerId = await readOwnerId()
    await Promise.all([resetDatabases((seed) => adjustSeed(seed, ownerId)), resetMailboxes(MAILBOX)])
    await connectMailAccounts()
}

export const startEnvironment = async (side: Side, names: AppName[]) => {
    const running: { stop: () => unknown }[] = []
    const stop = async () => {
        for (const { stop: stopOne } of running.toReversed()) await stopOne()
    }
    const keep = <T extends { stop: () => unknown }>(started: T) => {
        running.push(started)
        return started
    }

    try {
        const files = await createCertificate()
        await resetData()
        if (side === 'origin') await buildOrigin()
        const upstream = keep(
            createUpstreamServer(side, [...(authSuite.upstream ?? []), ...MAIL_UPSTREAM, ...AI_UPSTREAM, ...(weatherSuite.upstream ?? [])]),
        )
        keep(createSmtpServer(side, upstream.record))
        const environment = side === 'origin' ? { UPLOAD_SERVER_URL: `${UPLOAD_URL}/upload-blog-image` } : undefined
        const hub = keep(await startServer(side, side, { environment, runner: LOCAL_ONLY }))
        const gateway = keep(startGateway(side, files))
        if (side === 'origin') keep(await startUploadServer())
        for (const name of names) keep(await startFrontend(name, files.certificate))
        return { hub, upstream, gateway, stop }
    } catch (error) {
        await stop()
        throw error
    }
}

export type Environment = Awaited<ReturnType<typeof startEnvironment>>
