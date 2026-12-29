import { describe, expect, test } from 'bun:test'
import * as Y from 'yjs'
import sample from '../../../../contract/memo/document.json'
import { SCHEMA_VERSION, createDocument, decode, encode, getBody, readDocument } from '../memo/document'
import { createClient } from './calendar'
import { useHub } from './server'

type Stored = { revision: number; schemaVersion: number; update: string; stateVector: string }
type Block = { id: string; type: string; text: string; isChecked?: boolean }
type Page = { id: string; snippet: string | null; documentRevision: number | null }

const MARKDOWN = Bun.file(new URL('../../../../contract/memo/document.md', import.meta.url))
const PAGES = '/api/memo/pages'
const id = () => crypto.randomUUID()

describe('편집기의 문서를 hub 에 저장하기', () => {
    const getHub = useHub()
    const call = createClient(getHub)
    const createPage = async (title: string) => (await call<Page>('POST', PAGES, { title })).data.id
    const open = async (pageId: string, document = new Y.Doc()) => {
        const stateVector = Buffer.from(Y.encodeStateVector(document)).toString('base64url')
        const { data } = await call<Stored>('GET', `${PAGES}/${pageId}/document?stateVector=${stateVector}`)
        Y.applyUpdate(document, decode(data.update))
        return { document, stored: data }
    }
    const send = (pageId: string, update: Uint8Array) =>
        call<{ revision: number }>('POST', `${PAGES}/${pageId}/document/updates`, { id: id(), schemaVersion: SCHEMA_VERSION, update: encode(update) })
    /** Finds the letters of a task. */
    const getTask = (document: Y.Doc, index: number) => {
        const list = getBody(document)
            .toArray()
            .find((node) => node instanceof Y.XmlElement && node.nodeName === 'taskList') as Y.XmlElement
        return list.get(index) as Y.XmlElement
    }

    test('편집기가 만든 문서가 그대로 돌아온다', async () => {
        const pageId = await createPage('표본')
        expect(await send(pageId, Y.encodeStateAsUpdate(createDocument(sample)))).toMatchObject({ status: 200, data: { revision: 1 } })
        const { document, stored } = await open(pageId)
        expect(stored).toMatchObject({ revision: 1, schemaVersion: SCHEMA_VERSION })
        expect(readDocument(document)).toEqual(readDocument(createDocument(sample)))
    })

    test('인터넷 없이 같은 항목을 고친 두 기기가 합쳐진다', async () => {
        const pageId = await createPage('여행 준비')
        await send(pageId, Y.encodeStateAsUpdate(createDocument(sample)))
        const [phone, laptop] = [(await open(pageId)).document, (await open(pageId)).document]
        const before = Y.encodeStateVector(phone)

        const letters = (getTask(laptop, 1).get(0) as Y.XmlElement).get(0) as Y.XmlText
        letters.insert(0, '큰 ')
        getTask(phone, 1).setAttribute('checked', true as never)
        await send(pageId, Y.encodeStateAsUpdate(phone, before))
        await send(pageId, Y.encodeStateAsUpdate(laptop, before))
        await Promise.all([open(pageId, phone), open(pageId, laptop)])

        expect(readDocument(phone)).toEqual(readDocument(laptop))
        const { data } = await call<Block[]>('GET', `${PAGES}/${pageId}/blocks`)
        expect(data.find(({ text }) => text === '큰 짐 싸기')).toMatchObject({ type: 'taskItem', isChecked: true })
        const markdown = (await call<{ markdown: string }>('GET', `${PAGES}/${pageId}/markdown`)).data.markdown
        expect(markdown).toContain('- [x] 큰 짐 싸기\n  - [ ] 충전기')
    })

    test('프로그램이 마크다운으로 쓴 것을 편집기가 그대로 읽는다', async () => {
        const { data: page } = await call<Page>('POST', PAGES, { title: '표본', markdown: await MARKDOWN.text() })
        const { document } = await open(page.id)
        const { content } = readDocument(document) as { content: { type: string }[] }
        expect(content.map(({ type }) => type)).toContainValues(['taskList', 'bulletList', 'table', 'callout', 'details', 'columnList', 'tabList'])

        const path = `${PAGES}/${page.id}/markdown`
        const { markdown } = (await call<{ markdown: string }>('GET', path)).data
        expect((await call<{ revision: number }>('PUT', path, { markdown })).data.revision).toBe(1)
        const replace = { find: '- [ ] 짐 싸기', with: '- [x] **큰** 짐 싸기' }
        expect((await call<{ revision: number }>('PATCH', path, { replace })).data.revision).toBe(2)
        const blocks = (await call<Block[]>('GET', `${PAGES}/${page.id}/blocks`)).data
        for (const { id } of blocks.filter(({ type }) => ['table', 'taskItem', 'callout', 'tab'].includes(type))) {
            await call('DELETE', `${PAGES}/${page.id}/blocks/${id}`)
        }
        await open(page.id, document)
        const types = (readDocument(document) as { content: { type: string }[] }).content.map(({ type }) => type)
        expect(types).not.toContainAnyValues(['taskList', 'table', 'callout', 'tabList'])
    })

    test('목록에 보일 글이 잠시 뒤에 따라온다', async () => {
        const pageId = await createPage('목록')
        await send(pageId, Y.encodeStateAsUpdate(createDocument(sample)))
        const snippet = await getHub().waitFor(async () => (await call<Page>('GET', `${PAGES}/${pageId}`)).data.snippet || undefined)
        expect(snippet).toStartWith('오사카 여행 준비 11월에 가족 모두와 간다.')
    })
})
