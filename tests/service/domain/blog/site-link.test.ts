import { describe, expect, mock, test } from 'bun:test'
import { createSiteLinkService, createSiteLinkVersion, type SiteLinkWriteStore } from '../../../../service/domain/blog/site-link'
import type { SiteLinkReplaceInput } from '../../../../dto/blog/site-link'

type Row = Awaited<ReturnType<SiteLinkWriteStore['listSiteLinks']>>[number]
type Input = SiteLinkReplaceInput['tools'][number]

const NOW = new Date('2026-12-17T09:00:00.000Z')

const createRow = (overrides: Partial<Row> & Pick<Row, 'id'>): Row => ({
    slug: `tools-${overrides.id}`,
    section: 'tools',
    label: `Tool ${overrides.id}`,
    href: `https://tool-${overrides.id}.example.com`,
    icon: 'box',
    sortOrder: overrides.id * 10,
    isHide: false,
    ...overrides,
})

const BASE_ROWS = [
    createRow({ id: 1, section: 'about', slug: 'github', label: '깃허브', href: 'https://github.com/B-HS', icon: 'github', sortOrder: 10 }),
    createRow({ id: 2, section: 'about', slug: 'email', label: '이메일', href: 'mailto:hs@gumyo.net', icon: 'mail', sortOrder: 20 }),
    createRow({ id: 3, sortOrder: 10 }),
    createRow({ id: 4, sortOrder: 20, isHide: true }),
]

const toInput = (row: Row): Input => ({ id: row.id, label: row.label, href: row.href, icon: row.icon as Input['icon'], isHide: row.isHide })

const createFakeDb = (initialRows: Row[]) => {
    let rows = initialRows.map((row) => ({ ...row }))
    let nextId = 100
    const updates: { id: number; values: Parameters<SiteLinkWriteStore['updateSiteLink']>[1] }[] = []
    const deletes: number[][] = []
    const inserts: Parameters<SiteLinkWriteStore['insertSiteLinks']>[0][] = []
    const sorted = () => [...rows].sort((left, right) => left.sortOrder - right.sortOrder || left.id - right.id)

    const store: SiteLinkWriteStore = {
        deleteSiteLinks: async (ids) => {
            deletes.push(ids)
            rows = rows.filter((row) => !ids.includes(row.id))
        },
        updateSiteLink: async (id, values) => {
            updates.push({ id, values })
            rows = rows.map((row) => (row.id === id ? { ...row, ...values } : row))
        },
        insertSiteLinks: async (values) => {
            inserts.push(values)
            rows = [...rows, ...values.map(({ createdAt: _c, updatedAt: _u, ...value }) => ({ ...value, id: nextId++ }))]
        },
        listSiteLinks: async () => sorted(),
    }
    const db = {
        getVisibleSiteLinks: mock(async () => sorted().filter((row) => !row.isHide)),
        listSiteLinks: mock(async () => sorted()),
        runLockedSiteLinkWrite: mock(async <T>(write: (locked: Row[], writeStore: SiteLinkWriteStore) => Promise<T>) => write(sorted(), store)),
    }
    return { db, updates, deletes, inserts }
}

const createService = (rows = BASE_ROWS) => {
    const fake = createFakeDb(rows)
    let suffix = 0
    const service = createSiteLinkService({ db: fake.db, now: () => NOW, createSlugSuffix: () => `abcd000${++suffix}` })
    return { ...fake, service }
}

const createRequest = (overrides: Partial<SiteLinkReplaceInput> = {}): SiteLinkReplaceInput => ({
    version: createSiteLinkVersion(BASE_ROWS),
    about: BASE_ROWS.filter((row) => row.section === 'about').map(toInput),
    tools: BASE_ROWS.filter((row) => row.section === 'tools').map(toInput),
    ...overrides,
})

describe('createSiteLinkService.listPublic', () => {
    test('구역별로 나누고 숨김 행은 싣지 않는다', async () => {
        const { service } = createService()

        const result = await service.listPublic()

        expect(result.about.map((link) => link.id)).toEqual([1, 2])
        expect(result.tools.map((link) => link.id)).toEqual([3])
        expect(Object.keys(result.about[0])).toEqual(['id', 'slug', 'label', 'href', 'icon', 'sortOrder'])
    })

    test('mailto 는 about 에서만 통과하고 tools 에 있으면 뺀다', async () => {
        const { service } = createService([...BASE_ROWS, createRow({ id: 5, href: 'mailto:x@example.com', sortOrder: 30 })])

        const result = await service.listPublic()

        expect(result.about.map((link) => link.href)).toContain('mailto:hs@gumyo.net')
        expect(result.tools.map((link) => link.id)).toEqual([3])
    })
})

describe('createSiteLinkService.getAdmin', () => {
    test('숨김을 포함한 전체와 version 을 준다', async () => {
        const { service } = createService()

        const result = await service.getAdmin()

        expect(result.tools.map((link) => [link.id, link.isHide])).toEqual([
            [3, false],
            [4, true],
        ])
        expect(result.version).toBe(createSiteLinkVersion(BASE_ROWS))
    })

    test('version 은 내용이 바뀌면 달라지고 행 순서와는 무관하다', () => {
        const version = createSiteLinkVersion(BASE_ROWS)

        expect(createSiteLinkVersion([...BASE_ROWS].reverse())).toBe(version)
        expect(createSiteLinkVersion(BASE_ROWS.map((row) => (row.id === 3 ? { ...row, label: 'changed' } : row)))).not.toBe(version)
        expect(createSiteLinkVersion(BASE_ROWS.map((row) => (row.id === 3 ? { ...row, isHide: true } : row)))).not.toBe(version)
    })
})

describe('createSiteLinkService.replaceAll', () => {
    test('그대로 다시 보내면 아무 행도 쓰지 않는다', async () => {
        const { service, updates, deletes, inserts } = createService()

        const result = await service.replaceAll(createRequest())

        expect([updates, deletes, inserts]).toEqual([[], [], []])
        expect(result.version).toBe(createSiteLinkVersion(BASE_ROWS))
    })

    test('id null 은 구역 slug 와 (순서 + 1) * 10 으로 새로 만든다', async () => {
        const { service, inserts } = createService()
        const request = createRequest()

        const result = await service.replaceAll({
            ...request,
            about: [...request.about, { id: null, label: '포트폴리오', href: 'https://pf.hyns.dev', icon: 'paperclip', isHide: false }],
        })

        expect(inserts).toEqual([
            [
                {
                    section: 'about',
                    label: '포트폴리오',
                    href: 'https://pf.hyns.dev',
                    icon: 'paperclip',
                    isHide: false,
                    sortOrder: 30,
                    slug: 'about-abcd0001',
                    createdAt: NOW,
                    updatedAt: NOW,
                },
            ],
        ])
        expect(result.about.map((link) => link.slug)).toEqual(['github', 'email', 'about-abcd0001'])
    })

    test('라벨을 고치면 그 행만 updated_at 과 함께 쓴다', async () => {
        const { service, updates } = createService()
        const request = createRequest()

        await service.replaceAll({ ...request, tools: [{ ...request.tools[0], label: '새 이름' }, request.tools[1]] })

        expect(updates).toEqual([
            {
                id: 3,
                values: {
                    section: 'tools',
                    label: '새 이름',
                    href: 'https://tool-3.example.com',
                    icon: 'box',
                    isHide: false,
                    sortOrder: 10,
                    updatedAt: NOW,
                },
            },
        ])
    })

    test('요청에 없는 행은 지운다', async () => {
        const { service, deletes, updates } = createService()
        const request = createRequest()

        const result = await service.replaceAll({ ...request, tools: [request.tools[1]] })

        expect(deletes).toEqual([[3]])
        expect(updates.map(({ id, values }) => [id, values.sortOrder])).toEqual([[4, 10]])
        expect(result.tools.map((link) => link.id)).toEqual([4])
    })

    test('순서를 바꾸면 sort_order 가 달라진 행만 쓴다', async () => {
        const { service, updates } = createService()
        const request = createRequest()

        await service.replaceAll({ ...request, about: [request.about[1], request.about[0]] })

        expect(updates.map(({ id, values }) => [id, values.sortOrder])).toEqual([
            [2, 10],
            [1, 20],
        ])
    })

    test('숨김을 바꾸면 is_hide 를 쓴다', async () => {
        const { service, updates } = createService()
        const request = createRequest()

        await service.replaceAll({ ...request, tools: [request.tools[0], { ...request.tools[1], isHide: false }] })

        expect(updates.map(({ id, values }) => [id, values.isHide])).toEqual([[4, false]])
    })

    test('구역을 옮기면 section 과 새 구역 순서로 쓴다', async () => {
        const { service, updates } = createService()
        const request = createRequest()

        const result = await service.replaceAll({ ...request, about: [...request.about, request.tools[0]], tools: [request.tools[1]] })

        expect(updates.map(({ id, values }) => [id, values.section, values.sortOrder])).toEqual([
            [3, 'about', 30],
            [4, 'tools', 10],
        ])
        expect(result.about.map((link) => link.id)).toEqual([1, 2, 3])
    })

    test('빈 배열이면 그 구역을 모두 지운다', async () => {
        const { service, deletes } = createService()

        await service.replaceAll(createRequest({ tools: [] }))

        expect(deletes).toEqual([[3, 4]])
    })

    test('version 이 다르면 409 이고 아무것도 쓰지 않는다', async () => {
        const { service, updates, deletes, inserts } = createService()

        await expect(service.replaceAll(createRequest({ version: 'stale' }))).rejects.toMatchObject({
            code: 'BLOG_SITE_LINK_CONFLICT',
            statusCode: 409,
        })
        expect([updates, deletes, inserts]).toEqual([[], [], []])
    })

    test('DB 에 없는 id 는 409 다', async () => {
        const { service, updates, deletes } = createService()
        const request = createRequest()

        await expect(service.replaceAll({ ...request, tools: [...request.tools, { ...request.tools[0], id: 99 }] })).rejects.toMatchObject({
            code: 'BLOG_SITE_LINK_CONFLICT',
        })
        expect([updates, deletes]).toEqual([[], []])
    })

    test('두 구역에 같은 id 가 두 번 나오면 400 이고 잠그지 않는다', async () => {
        const { service, db } = createService()
        const request = createRequest()

        await expect(service.replaceAll({ ...request, about: [...request.about, request.tools[0]] })).rejects.toMatchObject({
            code: 'VALIDATION_ERROR',
            statusCode: 400,
        })
        expect(db.runLockedSiteLinkWrite).not.toHaveBeenCalled()
    })
})
