import { ACTOR_SESSION_TOKEN, SESSION_COOKIE_NAME, createSignedCookieValue } from '../session'
import { installBrowserFetch } from './fetch'
import { SCENARIOS } from './scenarios'
import type { Answer } from './scenarios/types'
import { browser } from './state'

export type StepResult = { name: string; value?: unknown; error?: unknown }

const { API_URL, CONSUMER = '' } = process.env
const scenario = SCENARIOS[CONSUMER]
if (!API_URL || !scenario) throw new Error('API_URL 과 CONSUMER 가 필요합니다')

browser.apiUrl = API_URL
browser.origin = scenario.origin
installBrowserFetch()

const describeError = (error: unknown) => {
    if (!(error instanceof Error)) return error
    return { ...error, name: error.name, message: error.message }
}

const isAnswer = (value: unknown): value is Answer => typeof value === 'object' && value !== null

const results: StepResult[] = []
const uncalled = new Set<string>()

/** What the consumers expect from a browser besides requests. */
const location = { origin: scenario.origin, href: scenario.origin, host: new URL(scenario.origin).host }
const link = { href: '', download: '', click: () => undefined }
class UploadRequest {
    upload = {}
    status = 200
    responseText = JSON.stringify({ success: true })
    onload = () => undefined
    open() {}
    send() {
        this.onload()
    }
}
Object.assign(globalThis, { window: { location }, document: { createElement: () => link }, XMLHttpRequest: UploadRequest })

await scenario.run({
    signIn: (actor) => {
        browser.cookie = actor ? `${SESSION_COOKIE_NAME}=${createSignedCookieValue(ACTOR_SESSION_TOKEN[actor])}` : ''
    },
    load: async (path, ...names) => {
        const module = await import(`${process.env.CONSUMERS_DIR}/${scenario.directory}/${path}`)
        const missing = names.filter((name) => !(name in module))
        if (missing.length > 0) throw new Error(`${path} 에 ${missing.join(', ')} 이(가) 없습니다`)
        const functions = Object.entries(module).filter(([name, value]) => typeof value === 'function' && /^[a-z]/.test(name))
        for (const [name] of functions) uncalled.add(`${path}#${name}`)
        return new Proxy(module, {
            get: (target, name) => {
                uncalled.delete(`${path}#${String(name)}`)
                return Reflect.get(target, name)
            },
        })
    },
    step: async (name, action) => {
        try {
            const value = await action()
            results.push({ name, value: value ?? null })
            return isAnswer(value) ? value : undefined
        } catch (error) {
            results.push({ name, error: describeError(error) })
            return undefined
        }
    },
})

await Bun.write(Bun.stdout, JSON.stringify({ results, uncalled: [...uncalled] }))
process.exit(0)
