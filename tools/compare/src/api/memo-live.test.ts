import { expect, test } from 'bun:test'
import * as Y from 'yjs'
import sample from '../../../../contract/memo/document.json'
import { SCHEMA_VERSION, createDocument, decode, encode, readDocument } from '../memo/document'
import { createSessionCookie, type Actor } from '../session'
import { createClient } from './calendar'
import { useHub } from './server'

type LiveEvent = { name: string; data: { seq?: number; pageId?: string; update?: string; state?: string | null } }

const EVENTS = '/api/memo/events'
const id = () => crypto.randomUUID()

/** Collects what arrives until it is closed. */
const listen = async (url: string, actor: Actor) => {
    const controller = new AbortController()
    const response = await fetch(url, { headers: { cookie: createSessionCookie(actor) }, signal: controller.signal })
    const events: LiveEvent[] = []
    const read = async () => {
        const decoder = new TextDecoder()
        const rest = { text: '' }
        for await (const chunk of response.body ?? []) {
            const parts = `${rest.text}${decoder.decode(chunk, { stream: true })}`.split('\n\n')
            rest.text = parts.pop() ?? ''
            const found = parts.map((part) => /^event: (?<name>.+)\ndata: (?<data>.+)$/.exec(part)?.groups).filter((groups) => groups !== undefined)
            events.push(...found.map(({ name = '', data = '' }) => ({ name, data: JSON.parse(data) })))
        }
    }
    const reading = read().catch(() => undefined)
    return {
        response,
        events,
        close: async () => {
            controller.abort()
            await reading
        },
    }
}

const getHub = useHub()
const call = createClient(getHub)

test('한 기기에서 쓴 글이 열어 둔 다른 기기에 바로 보인다', async () => {
    const pageId = (await call<{ id: string }>('POST', '/api/memo/pages', { title: '여행' })).data.id
    const { baseUrl, waitFor } = getHub()
    const laptop = await listen(`${baseUrl}${EVENTS}?pages=${pageId}`, 'user')
    const stranger = await listen(`${baseUrl}${EVENTS}?pages=${pageId}`, 'admin')
    expect(laptop.response.headers.get('content-type')).toStartWith('text/event-stream')
    await waitFor(async () => laptop.events.length > 0 && stranger.events.length > 0)

    const written = createDocument(sample)
    const update = encode(Y.encodeStateAsUpdate(written))
    await call('POST', `/api/memo/pages/${pageId}/document/updates`, { id: id(), schemaVersion: SCHEMA_VERSION, update })
    await call('POST', '/api/memo/presence', { clientId: id(), pageId, state: 'AAAA' })
    await waitFor(async () => laptop.events.some(({ name }) => name === 'presence'))
    const shown = new Y.Doc()
    const [document] = laptop.events.filter(({ name }) => name === 'document')
    Y.applyUpdate(shown, decode(document?.data.update ?? ''))
    expect(readDocument(shown)).toEqual(readDocument(written))
    expect(laptop.events.map(({ name }) => name).slice(0, 3)).toEqual(['changed', 'document', 'changed'])
    expect(stranger.events.map(({ name }) => name)).toEqual(['changed'])
    await Promise.all([laptop.close(), stranger.close()])
})
