import { expect, test } from 'bun:test'
import * as Y from 'yjs'
import sample from '../../../../contract/memo/document.json'
import { createDocument, decode, readDocument } from './document'

const STORED = Bun.file(new URL('../../../../contract/memo/document.yjs.txt', import.meta.url))

/** Removes what was left out, which is `null` for the editor. */
const clean = (value: unknown): unknown => {
    if (Array.isArray(value)) return value.map(clean)
    if (typeof value !== 'object' || value === null) return value
    const entries = Object.entries(value).filter(([, entry]) => entry !== null)
    return Object.fromEntries(entries.map(([name, entry]) => [name, clean(entry)]))
}

test('편집기가 만드는 문서와 저장한 표본이 같다', async () => {
    const stored = new Y.Doc()
    Y.applyUpdate(stored, decode(await STORED.text()))
    expect(clean(readDocument(stored))).toEqual(clean(sample))
    expect(clean(readDocument(createDocument(sample)))).toEqual(clean(sample))
})
