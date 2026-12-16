import { describe, expect, test, mock } from 'bun:test'
import { createToolService } from '../../../../service/domain/blog/tool'

const createRow = (overrides: Partial<{ id: number; slug: string; href: string; icon: string; sortOrder: number }> = {}) => ({
    id: 1,
    slug: 'storage',
    label: '스토리지',
    href: 'https://storage.gumyo.net',
    icon: 'box',
    sortOrder: 10,
    ...overrides,
})

const createService = (rows: ReturnType<typeof createRow>[]) => {
    const db = { getVisibleSiteTools: mock(() => Promise.resolve(rows)) }
    return { db, service: createToolService({ db }) }
}

describe('createToolService.listPublic', () => {
    test('DB 가 준 순서(sort_order · id 오름차순)를 그대로 지킨다', async () => {
        const rows = [
            createRow({ id: 3, slug: 'a', sortOrder: 0 }),
            createRow({ id: 1, slug: 'b', sortOrder: 10 }),
            createRow({ id: 2, slug: 'c', sortOrder: 10 }),
        ]
        const { db, service } = createService(rows)

        const tools = await service.listPublic()

        expect(tools.map((tool) => tool.id)).toEqual([3, 1, 2])
        expect(db.getVisibleSiteTools).toHaveBeenCalledTimes(1)
    })

    test('응답 항목은 SiteTool 6개 키만 가진다', async () => {
        const { service } = createService([createRow()])

        const [tool] = await service.listPublic()

        expect(tool).toEqual({ id: 1, slug: 'storage', label: '스토리지', href: 'https://storage.gumyo.net', icon: 'box', sortOrder: 10 })
    })

    test.each(['javascript:alert(1)', 'http://storage.gumyo.net', '/relative', 'not a url'])('https 가 아닌 href(%s) 행은 뺀다', async (href) => {
        const { service } = createService([createRow({ id: 1 }), createRow({ id: 2, href })])

        const tools = await service.listPublic()

        expect(tools.map((tool) => tool.id)).toEqual([1])
    })

    test('허용 목록에 없는 아이콘 이름의 행은 뺀다', async () => {
        const { service } = createService([createRow({ id: 1, icon: 'Box' }), createRow({ id: 2, icon: 'scroll-text' })])

        const tools = await service.listPublic()

        expect(tools.map((tool) => tool.id)).toEqual([2])
    })
})
