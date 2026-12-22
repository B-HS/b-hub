import { parse, type DefaultTreeAdapterMap } from 'parse5'

type Node = DefaultTreeAdapterMap['node']
type Piece = { isText: boolean; content: string }

const GENERATED_STYLE_MARK = 'id="hono-css"'
const IGNORED_NODES = new Set(['#comment', '#documentType'])

const collapse = (text: string) => text.replaceAll(/\s+/g, ' ').trim()

const sortQuery = (value: string) => {
    if (!value.startsWith('/') || !value.includes('?')) return value
    const start = value.indexOf('?')
    const query = [...new URLSearchParams(value.slice(start + 1))].toSorted(([left], [right]) => left.localeCompare(right))
    return `${value.slice(0, start)}?${new URLSearchParams(query)}`
}

const listPieces = (node: Node, isStyleIgnored: boolean): Piece[] => {
    if (IGNORED_NODES.has(node.nodeName)) return []
    if (node.nodeName === '#text' && 'value' in node) return [{ isText: true, content: node.value }]
    const children = 'childNodes' in node ? node.childNodes.flatMap((child) => listPieces(child, isStyleIgnored)) : []
    if (!('tagName' in node)) return children
    if (isStyleIgnored && node.tagName === 'style') return []
    const attributes = node.attrs
        .filter(({ name, value }) => !(name === 'placeholder' && value === '') && !(isStyleIgnored && name === 'class'))
        .map(({ name, value }) => `${name}="${sortQuery(collapse(value))}"`)
        .toSorted()
    return [{ isText: false, content: `<${[node.tagName, ...attributes].join(' ')}>` }, ...children, { isText: false, content: `</${node.tagName}>` }]
}

export const isMarkup = (body: string) => /^\s*(?:<!doctype html>\s*)?<html/i.test(body)

/** Lists the elements and texts of a page, without what browsers ignore. */
export const describeMarkup = (body: string, isStyleIgnored: boolean) =>
    listPieces(parse(body), isStyleIgnored)
        .reduce<Piece[]>((pieces, piece) => {
            const last = pieces.at(-1)
            if (!last?.isText || !piece.isText) return [...pieces, piece]
            return [...pieces.slice(0, -1), { isText: true, content: last.content + piece.content }]
        }, [])
        .map(({ content }) => collapse(content))
        .filter((content) => content !== '')

export const hasGeneratedStyle = (body: string) => body.includes(GENERATED_STYLE_MARK)
