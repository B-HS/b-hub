import { describe, expect, test, mock } from 'bun:test'
import { Hono } from 'hono'
import { createToolRoute } from '../../../route/blog/tool'
import { createToolService } from '../../../service/domain/blog/tool'

const SITE_TOOL_ROWS = [
    { id: 1, slug: 'storage', label: '스토리지', href: 'https://storage.gumyo.net', icon: 'box', sortOrder: 10 },
    { id: 2, slug: 'mail', label: '개인 메일함', href: 'https://mail.gumyo.net', icon: 'mail', sortOrder: 20 },
]

const createApp = (rows = SITE_TOOL_ROWS) => {
    const db = { getVisibleSiteTools: mock(() => Promise.resolve(rows)) }
    const app = new Hono()
    app.route('/blog/tools', createToolRoute({ toolService: createToolService({ db }) }))
    return { app, db }
}

describe('GET /blog/tools', () => {
    test('인증 없이 { tools } 봉투로 공개 TOOLS 를 반환한다', async () => {
        const { app, db } = createApp()

        const res = await app.request('/blog/tools')

        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.success).toBe(true)
        expect(Object.keys(body.data)).toEqual(['tools'])
        expect(body.data.tools).toEqual(SITE_TOOL_ROWS)
        expect(Object.keys(body.data.tools[0])).toEqual(['id', 'slug', 'label', 'href', 'icon', 'sortOrder'])
        expect(db.getVisibleSiteTools).toHaveBeenCalledTimes(1)
    })

    test('TOOLS 가 없으면 빈 배열이다', async () => {
        const { app } = createApp([])

        const body = await (await app.request('/blog/tools')).json()

        expect(body.data).toEqual({ tools: [] })
    })

    test('https 가 아닌 주소 · 허용 목록 밖 아이콘의 행은 응답에 싣지 않는다', async () => {
        const { app } = createApp([
            ...SITE_TOOL_ROWS,
            { id: 3, slug: 'evil', label: 'XSS', href: 'javascript:alert(1)', icon: 'box', sortOrder: 30 },
            { id: 4, slug: 'odd', label: 'Odd', href: 'https://odd.gumyo.net', icon: 'rocket', sortOrder: 40 },
        ])

        const body = await (await app.request('/blog/tools')).json()

        expect(body.data.tools.map((tool: { id: number }) => tool.id)).toEqual([1, 2])
    })

    test('DB 오류는 500 봉투로 끝난다', async () => {
        const db = { getVisibleSiteTools: mock(() => Promise.reject(new TypeError('connection lost'))) }
        const app = new Hono()
        app.route('/blog/tools', createToolRoute({ toolService: createToolService({ db }) }))

        const res = await app.request('/blog/tools')

        expect(res.status).toBe(500)
        const body = await res.json()
        expect(body.success).toBe(false)
    })
})
