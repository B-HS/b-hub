import { describe, expect, test } from 'bun:test'
import { createBlogClient } from './blog-client'
import { useHub } from './server'

type Link = { id: number; slug: string; label: string; href: string; icon: string; sortOrder: number; isHide: boolean }
type Settings = { version: string; profile: Record<string, unknown>; about: Link[]; tools: Link[] }
type InvalidLink = Link & { section: string; reason: string }

const SETTINGS = '/admin/site-settings'
const LINKS = '/admin/site-links'
const MAX_REMOVED_LINKS = 100

const toInput = ({ id, label, href, icon, isHide }: Link) => ({ id, label, href, icon, isHide })

const useSettings = () => {
    const getHub = useHub()
    const { asEditor, send } = createBlogClient(getHub)
    const read = async () => (await asEditor<Settings & { invalid: InvalidLink[] }>('GET', SETTINGS)).data
    /** What the form of the blog sends when nothing was changed. */
    const readForm = async () => {
        const { version, profile, about, tools } = await read()
        return { version, profile, about: about.map(toInput), tools: tools.map(toInput) }
    }
    const readIds = async () => {
        const rows: { id: number }[] = await getHub().sql`SELECT id FROM site_tools ORDER BY id`
        return rows.map(({ id }) => id)
    }
    return { getHub, asEditor, send, read, readForm, readIds, save: async (json: unknown) => asEditor<Settings>('PUT', SETTINGS, json) }
}

describe('규칙에 맞지 않는 링크', () => {
    const { getHub, asEditor, send, read, readForm, readIds, save } = useSettings()

    test('따로 모아 이유와 함께 준다', async () => {
        const { invalid, about, tools } = await read()
        expect(invalid).toEqual([
            {
                id: 4,
                slug: 'tools-insecure',
                section: 'tools',
                label: '안전하지 않은 주소',
                href: 'http://gumyo.net',
                icon: 'link',
                sortOrder: 40,
                isHide: false,
                reason: 'href',
            },
            {
                id: 5,
                slug: 'tools-icon',
                section: 'tools',
                label: '없는 아이콘',
                href: 'https://gumyo.net',
                icon: 'rocket',
                sortOrder: 50,
                isHide: false,
                reason: 'icon',
            },
        ])
        expect([...about, ...tools].map(({ id }) => id)).toEqual([6, 7, 2, 1, 3])
    })

    test('두 저장 뒤에도 남고, 저장한 응답의 모양과 판이 그대로다', async () => {
        const saved = await save(await readForm())
        expect(saved.status).toBe(200)
        expect(Object.keys(saved.data).toSorted()).toEqual(['about', 'profile', 'tools', 'version'])
        expect(saved.data.version).toBe((await read()).version)

        const links = (await asEditor<Settings>('GET', LINKS)).data
        expect(Object.keys(links).toSorted()).toEqual(['about', 'tools', 'version'])
        const kept = { version: links.version, about: links.about.map(toInput), tools: links.tools.filter(({ id }) => id !== 3).map(toInput) }
        const replaced = await asEditor<Settings>('PUT', LINKS, kept)
        expect(replaced.status).toBe(200)
        expect(replaced.data).toEqual((await asEditor<Settings>('GET', LINKS)).data)
        expect(await readIds()).toEqual([1, 2, 4, 5, 6, 7])
    })

    test('숨긴 링크를 고쳐도 숨긴 채로 남는다', async () => {
        await getHub().sql`UPDATE site_tools SET is_hide = 1 WHERE id = 5`
        const form = await readForm()
        const hidden = (await read()).invalid.find(({ id }) => id === 5)
        expect(hidden).toMatchObject({ slug: 'tools-icon', isHide: true })
        const saved = await save({ ...form, tools: [...form.tools, hidden && { ...toInput(hidden), icon: 'link' }] })
        expect(saved.data.tools.at(-1)).toMatchObject({ id: 5, isHide: true })
        const { data } = await send<{ tools: Link[] }>('GET', '/site-links')
        expect(data.tools.map(({ id }) => id)).not.toContain(5)
        await getHub().sql`UPDATE site_tools SET is_hide = 0, icon = 'rocket' WHERE id = 5`
    })

    test('번호를 적은 것만 지우고, 고친 것은 다른 링크와 함께 나온다', async () => {
        const form = await readForm()
        const fixed = { id: 5, label: '고친 아이콘', href: 'https://gumyo.net', icon: 'link', isHide: false }
        const saved = await save({ ...form, tools: [...form.tools, fixed], removeInvalidIds: [4, 999] })
        expect(saved.status).toBe(200)
        expect(saved.data.tools.at(-1)).toMatchObject({ id: 5, slug: 'tools-icon', label: '고친 아이콘' })
        expect(await readIds()).toEqual([1, 2, 5, 6, 7])
        expect((await read()).invalid).toEqual([])
    })

    test('남기면서 지우라고 하거나 너무 많이 적으면 400 이다', async () => {
        const before = await getHub().readTables()
        const form = await readForm()
        expect(await save({ ...form, removeInvalidIds: [999, 1] })).toMatchObject({
            status: 400,
            fields: [{ path: 'removeInvalidIds[1]', reason: 'invalid_value' }],
        })
        expect(await save({ ...form, removeInvalidIds: Array.from({ length: MAX_REMOVED_LINKS + 1 }, (_, index) => index) })).toMatchObject({
            status: 400,
            fields: [{ path: 'removeInvalidIds', reason: 'too_long', limit: MAX_REMOVED_LINKS }],
        })
        expect(await save({ ...form, removeInvalidIds: ['4'] })).toMatchObject({
            status: 400,
            fields: [{ path: 'removeInvalidIds[0]', reason: 'invalid_type' }],
        })
        expect(await getHub().readTables()).toEqual(before)
    })
})

describe('내 내용으로 덮어쓰기', () => {
    const { getHub, readForm, readIds, read, save } = useSettings()

    test('다른 곳에서 지운 링크를 새로 넣고, 남의 변경을 덮어쓴다', async () => {
        const form = await readForm()
        await getHub().sql`DELETE FROM site_tools WHERE id = 1`
        await getHub().sql`INSERT INTO site_tools (id, slug, section, label, href, icon, created_at, updated_at)
            VALUES (80, 'other', 'tools', '남이 넣은 것', 'https://example.test', 'link', NOW(), NOW())`
        const before = await getHub().readTables()
        expect(await save(form)).toMatchObject({ status: 409, code: 'BLOG_SITE_LINK_CONFLICT' })
        const { version } = await read()
        expect(await save({ ...form, version })).toMatchObject({ status: 409, code: 'BLOG_SITE_LINK_CONFLICT' })
        expect(await getHub().readTables()).toEqual(before)

        const forced = await save({ ...form, force: true })
        expect(forced.status).toBe(200)
        expect(forced.data.tools.map(({ label }) => label)).toEqual(form.tools.map(({ label }) => label))
        const added = forced.data.tools.find(({ label }) => label === '메일')
        expect(added?.id).toBeGreaterThan(80)
        expect(await readIds()).toEqual([2, 3, 4, 5, 6, 7, added?.id ?? 0])
        expect((await save({ ...(await readForm()), version: forced.data.version })).status).toBe(200)
    })

    test('두 구역에 같은 번호가 있으면 덮어쓸 때도 400 이다', async () => {
        const form = await readForm()
        const [first] = form.about
        expect(await save({ ...form, tools: [...form.tools, first && { ...first, href: 'https://example.test' }], force: true })).toMatchObject({
            status: 400,
            fields: [{ path: `tools[${form.tools.length}].id`, reason: 'invalid_value' }],
        })
    })

    test('같은 판으로 동시에 저장하면 하나만 된다', async () => {
        const form = await readForm()
        const names = ['첫째', '둘째']
        const answers = await Promise.all(names.map(async (name) => save({ ...form, profile: { ...form.profile, name } })))
        expect(answers.map(({ status }) => status).toSorted()).toEqual([200, 409])
    })
})
