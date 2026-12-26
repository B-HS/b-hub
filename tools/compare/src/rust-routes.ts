import { existsSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { REPOSITORY_DIR } from './config'
import type { Endpoint } from './endpoints'

const SOURCE_DIR = resolve(REPOSITORY_DIR, 'src')
const PERMISSIONS_PATH = resolve(REPOSITORY_DIR, 'docs/memory/endpoint-permissions.md')
const METHODS = new Set(['get', 'post', 'put', 'patch', 'delete', 'head', 'options'])
/** Stands for routes whose handler decides about the method, as those of CalDAV do. */
export const ANY_METHOD = '*'
/** Tests that are too long for the file of what they test. */
const TEST_FILE = '/tests.rs'
/** Names such a file, which can be at the top of the one that it tests. */
const TEST_MODULE_PATTERN = /#\[cfg\(test\)\]\s*(?:pub )?mod \w+;/g
/** These add no routes. */
const OTHER_CALLS = new Set(['layer', 'route_layer', 'with_state', 'fallback', 'method_not_allowed_fallback'])

/** A route together with the place in the code that registers it. */
export type RustRoute = Endpoint & { place: string }
type Call = { name: string; args: string[]; position: number }
type Source = { path: string; text: string }
type Chain = { source: Source; functionName: string; variable: string | undefined; calls: Call[] }

/** Leaves out tests and comments, which may contain examples of routes. */
const readSource = async (path: string): Promise<Source> => {
    const text = (await Bun.file(path).text()).replaceAll(TEST_MODULE_PATTERN, '')
    const [code = ''] = text.split('#[cfg(test)]')
    return { path, text: code.replaceAll(/^\s*\/\/.*$/gm, '') }
}

/** Reads what is between a parenthesis and its counterpart, separated by commas. */
const readArguments = (text: string, start: number) => {
    const args: string[] = []
    let [depth, begin, index] = [0, start + 1, start]
    for (; index < text.length; index += 1) {
        const char = text[index] ?? ''
        if (char === '"') {
            index += 1
            while (text[index] !== '"') index += text[index] === '\\' ? 2 : 1
        } else if ('([{'.includes(char)) depth += 1
        else if (')]}'.includes(char)) depth -= 1
        if (depth === 0 || (depth === 1 && char === ',')) {
            args.push(text.slice(begin, index).trim())
            begin = index + 1
        }
        if (depth === 0) break
    }
    return { args: args.filter(Boolean), end: index + 1 }
}

/** Reads calls that follow each other, as in `.route(a).merge(b)`. */
const readCalls = (text: string, start: number): Call[] => {
    const match = /^\s*\.(\w+)\s*\(/.exec(text.slice(start))
    if (!match) return []
    const { args, end } = readArguments(text, start + match[0].length - 1)
    return [{ name: match[1] ?? '', args, position: start }, ...readCalls(text, end)]
}

const readChains = (source: Source): Chain[] =>
    [...source.text.matchAll(/(?:let (\w+)(?::[^=]*)? = )?Router::new\(\)/g)].map((match) => ({
        source,
        functionName: [...source.text.slice(0, match.index).matchAll(/\bfn (\w+)/g)].at(-1)?.[1] ?? '',
        variable: match[1],
        calls: readCalls(source.text, match.index + match[0].length),
    }))

const readText = (argument: string | undefined, { source }: Chain) => {
    const text = /^"([^"]*)"$/.exec(argument ?? '')?.[1]
    if (text === undefined) throw new Error(`${source.path}: 경로를 문자열로 적어야 읽을 수 있습니다: ${argument}`)
    return text
}

/** Finds the methods in `get(show).layer(limit).post(create)`, whatever the handlers are called. */
const readMethods = (handlers: string | undefined) => {
    const text = (handlers ?? '').replace(/^(?:\w+::)+/, '')
    const [first = ''] = /^\w+/.exec(text) ?? []
    const names = readCalls(`.${text}`, 0).map(({ name }) => name)
    const methods = names.filter((name) => METHODS.has(name)).map((name) => name.toUpperCase())
    return METHODS.has(first) && !names.includes('fallback') ? methods : [...methods, ANY_METHOD]
}

const findModule = (name: string, { path }: Source) => {
    const directories = [dirname(path), SOURCE_DIR]
    const found = directories.flatMap((directory) => [resolve(directory, `${name}.rs`), resolve(directory, name, 'mod.rs')]).find(existsSync)
    if (!found) throw new Error(`${path}: ${name} 모듈을 찾지 못했습니다`)
    return found
}

/** Reads the chains of a function, which a module may take over from one below it. */
const readFunction = async (functionName: string, path: string): Promise<Chain[]> => {
    const source = await readSource(path)
    const chains = readChains(source).filter((chain) => chain.functionName === functionName)
    if (chains.length > 0) return chains
    const origin = new RegExp(`pub use (\\w+)::${functionName};`).exec(source.text)?.[1]
    if (!origin) throw new Error(`${path}: ${functionName} 함수에서 라우터를 찾지 못했습니다`)
    return readFunction(functionName, findModule(origin, source))
}

const readRouter = async (chain: Chain, siblings: Chain[], prefix: string): Promise<RustRoute[]> => {
    /** Reads another router, and what is added to it right there. */
    const readTarget = async (target = '', prefix: string): Promise<RustRoute[]> => {
        const [name = ''] = /^\w+/.exec(target) ?? []
        const variable = siblings.find((sibling) => sibling.variable !== undefined && sibling.variable === name)
        const [call = '', module, functionName] = /^(\w+)::(\w+)(?=\()/.exec(target) ?? []
        if (!variable && !(module && functionName)) throw new Error(`${chain.source.path}: 어느 라우터인지 알 수 없습니다: ${target}`)
        const end = variable ? name.length : readArguments(target, call.length).end
        const added: Chain = { ...chain, calls: readCalls(target, end) }
        const routes = await Promise.all([
            variable ? readRouter(variable, siblings, prefix) : readRouterOf(functionName ?? '', findModule(module ?? '', chain.source), prefix),
            readRouter(added, siblings, prefix),
        ])
        return routes.flat()
    }
    const routes = await Promise.all(
        chain.calls.map(async ({ name, args: [first, second], position }): Promise<RustRoute[]> => {
            const place = `${chain.source.path}:${position}`
            if (name === 'route') return readMethods(second).map((method) => ({ method, path: `${prefix}${readText(first, chain)}`, place }))
            if (name === 'nest') return readTarget(second, `${prefix}${readText(first, chain)}`)
            if (name === 'merge') return readTarget(first, prefix)
            if (OTHER_CALLS.has(name)) return []
            throw new Error(`${chain.source.path}: ${name} 로 더한 경로는 읽지 못합니다`)
        }),
    )
    return routes.flat()
}

const readRouterOf = async (functionName: string, path: string, prefix: string): Promise<RustRoute[]> => {
    const chains = await readFunction(functionName, path)
    const main = chains.find(({ variable }) => variable === undefined)
    if (!main) throw new Error(`${path}: ${functionName} 이 돌려주는 라우터를 찾지 못했습니다`)
    return readRouter(main, chains, prefix)
}

/** Reads every route that the code of the new hub registers. */
export const readRustRoutes = async () => readRouterOf('router', resolve(SOURCE_DIR, 'routes/mod.rs'), '')

/** Counts what looks like a route, to notice those that {@link readRustRoutes} does not find. */
export const countRouteCalls = async () => {
    const paths = await Array.fromAsync(new Bun.Glob('**/*.rs').scan({ cwd: SOURCE_DIR, absolute: true }))
    const sources = await Promise.all(paths.filter((path) => !path.endsWith(TEST_FILE)).map(readSource))
    return sources.flatMap(({ text }) => text.match(/\.(?:route|route_service|nest_service)\s*\(/g) ?? []).length
}

export type DocumentedEndpoint = Endpoint & { access: string }

/** Reads who may use the endpoints that the original has as well. */
export const readDocumentedEndpoints = async (): Promise<DocumentedEndpoint[]> => {
    const table = await Bun.file(PERMISSIONS_PATH).text()
    return [...table.matchAll(/^\| `(\S+) (\S+)` \| (.+) \|$/gm)].map(([, method = '', path = '', access = '']) => ({ method, path, access }))
}

/** Writes the address of an endpoint without the names of its parameters, which differ between the code and the documents. */
export const toRoutePattern = (path: string) =>
    path
        .replaceAll(/\{\*\w+\}/g, '*')
        .replaceAll(/\{\w+\}|:\w+/g, ':')
        .replace(/(?<=.)\/$/, '')
