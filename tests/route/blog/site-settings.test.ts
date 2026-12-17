import { describe, expect, mock, test } from 'bun:test'
import { Hono } from 'hono'
import { drizzle } from 'drizzle-orm/mysql-proxy'
import * as schema from '../../../db/schema'
import { composeBlog } from '../../../compose/blog'
import type { ComposeBlogArgs } from '../../../compose/types'
import { createSiteSettingsRoute } from '../../../route/blog/site-settings'

const SITE_PROFILE_DB_ROW = ['Hyunseok Byun', '@B-HS', 'Frontend Developer', '잡식성 개발자', 'テッテレー', '2023-04-01', 'South Korea @ Seoul']
const VISIBLE_LINK_ROWS = [
    [1, 'github', 'about', '깃허브', 'https://github.com/B-HS', 'github', 10],
    [2, 'storage', 'tools', '스토리지', 'https://storage.gumyo.net', 'box', 10],
    [3, 'mail-tool', 'tools', '메일', 'mailto:hs@gumyo.net', 'mail', 20],
]

const createApp = (profileRows: unknown[][]) => {
    const queries: string[] = []
    const proxyDb = drizzle(
        async (sqlText) => {
            queries.push(sqlText)
            return { rows: sqlText.includes('from `site_profile`') ? profileRows : VISIBLE_LINK_ROWS }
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
    app.route('/blog/site-settings', createSiteSettingsRoute({ siteSettingsService: composed.siteSettingsService }))
    return { app, queries }
}

describe('GET /blog/site-settings', () => {
    test('인증 없이 { profile, about, tools } 를 준다', async () => {
        const { app, queries } = createApp([SITE_PROFILE_DB_ROW])

        const res = await app.request('/blog/site-settings')

        expect(res.status).toBe(200)
        const body = await res.json()
        expect(body.success).toBe(true)
        expect(Object.keys(body.data)).toEqual(['profile', 'about', 'tools'])
        expect(body.data.profile).toEqual({
            name: 'Hyunseok Byun',
            handle: '@B-HS',
            roleLabel: 'Frontend Developer',
            tagline: '잡식성 개발자',
            logBio: 'テッテレー',
            startedOn: '2023-04-01',
            location: 'South Korea @ Seoul',
        })
        expect(body.data.about.map((link: { slug: string }) => link.slug)).toEqual(['github'])
        expect(body.data.tools.map((link: { slug: string }) => link.slug)).toEqual(['storage'])
        expect(JSON.stringify(body)).not.toContain('isHide')
        expect(queries.some((sql) => sql.includes('`site_tools`.`is_hide` = ?'))).toBe(true)
        expect(queries.every((sql) => !sql.includes('for update'))).toBe(true)
    })

    test('프로필 행이 없으면 profile 은 null 이다', async () => {
        const body = await (await createApp([]).app.request('/blog/site-settings')).json()

        expect(body.data.profile).toBeNull()
        expect(body.data.about).toHaveLength(1)
    })
})
