import { resolve } from 'node:path'
import { spawn } from 'bun'
import { CACHE_DIR, PROJECTS_DIR, SIDES, SIDE_CONFIG, type Side } from './config'
import { AI_UPSTREAM } from './cases/ai'
import { MAILBOX, MAIL_UPSTREAM, VOLATILE_MAIL } from './cases/mail'
import { SCENARIOS } from './consumers/scenarios'
import type { StepResult } from './consumers/run'
import { connectMailAccounts, resetDatabases } from './database'
import { MISSING, compareValues, type Difference } from './diff'
import { resetMailboxes } from './mailbox'
import { buildOrigin, startServer } from './servers'
import { createSmtpServer } from './smtp'
import type { Normalizer } from './types'
import { createUpstreamServer } from './upstream'

/** Texts that people read, but no consumer depends on. */
const FREE_TEXTS = [/^계정 확인 실패\.value\.data\.error$/, /^AI 잘못된 질문\.error\./]
/** Hooks of better-auth, which only work inside React. The functions behind them are called directly. */
const LIBRARY_HOOKS = /#use(?:BetterAuth)?Session$/
const VALIDATION_ERROR = 'VALIDATION_ERROR'
const VOLATILE: Normalizer[] = [
    ...VOLATILE_MAIL,
    { pattern: /[0-9a-f]{64}/g, label: 'token' },
    { pattern: /(?<=\b(?:about|tools)-)[0-9a-f]{8}\b/g, label: 'random' },
    { pattern: /\?X-Amz-[^"]*/g, label: 'signature' },
    { pattern: /(?<=state=)[^&"]+/g, label: 'state' },
    { pattern: /(?<=code_challenge=)[^&"]+/g, label: 'challenge' },
    { pattern: /http:\/\/127\.0\.0\.1:\d+/g, label: 'address' },
]

type Report = { results: StepResult[]; uncalled: string[] }

const useConsumer = async (name: string, side: Side): Promise<Report> => {
    const apiUrl = `http://127.0.0.1:${SIDE_CONFIG[side].port}`
    const child = spawn(
        ['bun', '--no-env-file', '--preload', resolve(import.meta.dir, 'consumers/preload.ts'), resolve(import.meta.dir, 'consumers/run.ts')],
        {
            cwd: import.meta.dir,
            env: {
                PATH: process.env.PATH ?? '',
                HOME: CACHE_DIR,
                TZ: 'UTC',
                CONSUMER: name,
                CONSUMERS_DIR: PROJECTS_DIR,
                API_URL: apiUrl,
                NEXT_PUBLIC_API_URL: apiUrl,
                NEXT_PUBLIC_API_BASE_URL: apiUrl,
                NEXT_PUBLIC_UPLOAD_SERVER_URL: 'https://upload.example.test',
                NEXT_PUBLIC_BETTER_AUTH_URL: apiUrl,
                BETTER_AUTH_URL: apiUrl,
                ...(SCENARIOS[name]?.replacesReact ? { REPLACES_REACT: '1' } : {}),
            },
            stdout: 'pipe',
            stderr: 'pipe',
        },
    )
    const [output, errors, exitCode] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited])
    if (exitCode !== 0) throw new Error(`${name} (${side}) 실행 실패\n${errors}`)
    return JSON.parse(output.slice(output.indexOf('{"results"')))
}

const isInvalidInput = ({ error }: StepResult) => typeof error === 'object' && error !== null && 'code' in error && error.code === VALIDATION_ERROR
const isFreeText = (result: StepResult, field: string) =>
    FREE_TEXTS.some((pattern) => pattern.test(field)) || (isInvalidInput(result) && field === `${result.name}.error.message`)

const isAddition = (name: string, { field, origin }: Difference) =>
    origin === MISSING && (SCENARIOS[name]?.additions ?? []).some((pattern) => pattern.test(field))

const useOnBothSides = async (name: string) => {
    await resetDatabases()
    await Promise.all([resetMailboxes(MAILBOX), connectMailAccounts()])
    const upstreams = SIDES.map((side) => createUpstreamServer(side, [...AI_UPSTREAM, ...MAIL_UPSTREAM]))
    const mailServers = SIDES.map((side, index) => createSmtpServer(side, upstreams[index]?.record ?? (() => undefined)))
    const servers = await Promise.all([startServer('origin'), startServer('rust')])
    try {
        const [origin, rust] = await Promise.all([useConsumer(name, 'origin'), useConsumer(name, 'rust')])
        const differences = rust.results.flatMap((result, index) =>
            compareValues(result.name, origin.results[index], result, VOLATILE)
                .filter((difference) => !isFreeText(result, difference.field) && !isAddition(name, difference))
                .map((difference) => ({ step: result.name, ...difference })),
        )
        return { origin, rust, differences }
    } finally {
        for (const server of mailServers) server.stop()
        await Promise.all([...servers.map((server) => server.stop()), ...upstreams.map((upstream) => upstream.stop())])
    }
}

const names = Object.keys(SCENARIOS).filter((name) => process.argv.length <= 2 || process.argv.includes(name))
await buildOrigin()
const reports: Record<string, Awaited<ReturnType<typeof useOnBothSides>>> = {}
for (const name of names) {
    const report = await useOnBothSides(name)
    reports[name] = report
    const refused = report.rust.results.filter(({ error }) => error !== undefined).length
    process.stdout.write(
        `${name}: 동작 ${report.rust.results.length}개 중 다른 것 ${new Set(report.differences.map(({ step }) => step)).size}개 (양쪽 모두 거절 ${refused}개), 부르지 않은 함수 ${report.rust.uncalled.length}개\n`,
    )
}
await Bun.write(resolve(CACHE_DIR, 'consumers.json'), JSON.stringify(reports, null, 4))
const isComplete = ({ differences, rust }: (typeof reports)[string]) =>
    differences.length === 0 && rust.uncalled.every((name) => LIBRARY_HOOKS.test(name))
process.exit(Object.values(reports).every(isComplete) ? 0 : 1)
