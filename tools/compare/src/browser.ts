import { resolve } from 'node:path'
import { CACHE_DIR, type Side } from './config'
import { APP_NAMES, isAppName } from './browser/apps'
import { launchBrowser } from './browser/browser'
import { startEnvironment } from './browser/environment'
import { createStageDatabase, runScenario } from './browser/scenario'
import { SUITES } from './browser/scenarios'

/**
 * Drives the real frontends in a browser while they talk to the hub.
 * Usage: bun run browser [bblog|storage|calendar|mail ...] [--origin] [--only=part of a scenario name]
 */
const ORIGIN_FLAG = '--origin'
const ONLY_FLAG = '--only='

const args = process.argv.slice(2)
const side: Side = args.includes(ORIGIN_FLAG) ? 'origin' : 'rust'
const only = args.find((arg) => arg.startsWith(ONLY_FLAG))?.slice(ONLY_FLAG.length) ?? ''
const chosen = args.filter(isAppName)
const apps = chosen.length > 0 ? chosen : APP_NAMES

const environment = await startEnvironment(side, apps)
const database = createStageDatabase(side)
const browser = await launchBrowser()
const report: Record<string, Awaited<ReturnType<typeof runScenario>>[]> = {}

try {
    for (const { app, scenarios } of SUITES.filter((suite) => apps.includes(suite.app))) {
        const results = []
        for (const scenario of scenarios.filter(({ name, fixed }) => name.includes(only) && !(fixed && side === 'origin'))) {
            const result = await runScenario(browser, environment, database, app, scenario)
            results.push(result)
            if (result.problems.length > 0)
                process.stdout.write(`  [${app}] ${result.name}\n${result.problems.map((problem) => `    ${problem}\n`).join('')}`)
        }
        const failed = results.filter(({ problems }) => problems.length > 0).length
        const calls = results.reduce((total, result) => total + result.calls.length, 0)
        report[app] = results
        process.stdout.write(`${app}: 시나리오 ${results.length}개 중 실패 ${failed}개, hub 요청 ${calls}건\n`)
    }
} finally {
    await browser.close()
    database.close()
    await environment.stop()
}

await Bun.write(resolve(CACHE_DIR, `browser-${side}.json`), JSON.stringify(report, null, 4))
process.exit(Object.values(report).some((results) => results.some(({ problems }) => problems.length > 0)) ? 1 : 0)
