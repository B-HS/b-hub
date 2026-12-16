import { describe, expect, mock, test } from 'bun:test'
import { Hono } from 'hono'
import { drizzle } from 'drizzle-orm/mysql-proxy'
import * as schema from '../../../db/schema'
import { composeBlog } from '../../../compose/blog'
import type { ComposeBlogArgs } from '../../../compose/types'
import { createSiteLinkRoute } from '../../../route/blog/site-link'
import { createToolRoute } from '../../../route/blog/tool'

const SECTION_CONDITION_SQL = '`site_tools`.`section` = ?'
const HIDE_CONDITION_SQL = '`site_tools`.`is_hide` = ?'

const SITE_TOOL_ROWS = [
    { id: 1, slug: 'github', section: 'about', label: '깃허브', href: 'https://github.com/B-HS', icon: 'github', sortOrder: 10, isHide: false },
    { id: 2, slug: 'email', section: 'about', label: '이메일', href: 'mailto:hs@gumyo.net', icon: 'mail', sortOrder: 20, isHide: false },
    { id: 3, slug: 'secret', section: 'about', label: '숨김', href: 'https://secret.example.com', icon: 'link', sortOrder: 30, isHide: true },
    { id: 4, slug: 'storage', section: 'tools', label: '스토리지', href: 'https://storage.gumyo.net', icon: 'box', sortOrder: 10, isHide: false },
    { id: 5, slug: 'hidden-tool', section: 'tools', label: '숨김 툴', href: 'https://hidden.example.com', icon: 'box', sortOrder: 20, isHide: true },
]

const createApp = () => {
    const proxyDb = drizzle(
        async (sqlText, params) => {
            const isSectionFiltered = sqlText.includes(SECTION_CONDITION_SQL)
            const isHideFiltered = sqlText.includes(HIDE_CONDITION_SQL)
            const rows = SITE_TOOL_ROWS.filter((row) => !isHideFiltered || !row.isHide).filter(
                (row) => !isSectionFiltered || row.section === params[1],
            )
            const hasSectionColumn = sqlText.includes('`section`, ')
            return {
                rows: rows.map((row) =>
                    hasSectionColumn
                        ? [row.id, row.slug, row.section, row.label, row.href, row.icon, row.sortOrder]
                        : [row.id, row.slug, row.label, row.href, row.icon, row.sortOrder],
                ),
            }
        },
        { schema, mode: 'default' },
    )
    const composed = composeBlog({
        db: proxyDb as unknown as ComposeBlogArgs['db'],
        env: {} as ComposeBlogArgs['env'],
        storageService: { getUrl: mock((key: string) => key) } as unknown as ComposeBlogArgs['storageService'],
        imageProcessor: {} as ComposeBlogArgs['imageProcessor'],
    })
    const app = new Hono()
    app.route('/blog/site-links', createSiteLinkRoute({ siteLinkService: composed.siteLinkService }))
    app.route('/blog/tools', createToolRoute({ toolService: composed.toolService }))
    return app
}

describe('GET /blog/site-links', () => {
    test('인증 없이 { about, tools } 로 숨기지 않은 링크만 준다', async () => {
        const res = await createApp().request('/blog/site-links')

        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.success).toBe(true)
        expect(Object.keys(body.data)).toEqual(['about', 'tools'])
        expect(body.data.about.map((link: { slug: string }) => link.slug)).toEqual(['github', 'email'])
        expect(body.data.tools.map((link: { slug: string }) => link.slug)).toEqual(['storage'])
        expect(JSON.stringify(body)).not.toContain('isHide')
    })
})

describe('GET /blog/tools (기존 계약)', () => {
    test('소개 링크가 섞이지 않고 모양이 그대로다', async () => {
        const body = await (await createApp().request('/blog/tools')).json()

        expect(Object.keys(body.data)).toEqual(['tools'])
        expect(body.data.tools).toEqual([
            { id: 4, slug: 'storage', label: '스토리지', href: 'https://storage.gumyo.net', icon: 'box', sortOrder: 10 },
        ])
    })
})
