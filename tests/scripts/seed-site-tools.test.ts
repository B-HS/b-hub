import { describe, expect, test } from 'bun:test'
import { drizzle } from 'drizzle-orm/mysql-proxy'
import * as schema from '../../db/schema'
import type { Database } from '../../db'
import { SITE_TOOL_ICONS } from '../../lib/site-tool-icon'
import { createSiteToolSeedRows, seedSiteTools } from '../../scripts/seed-site-tools'

type RecordedQuery = { sql: string; params: unknown[] }

const NOW = new Date('2026-12-16T10:00:00.000Z')
const NOW_BOUND = '2026-12-16 10:00:00.000'
const TOOL_SLUGS = ['storage', 'mail', 'deal', 'calendar', 'luck', 'badge', 'rirekisyo']
const ABOUT_SLUGS = ['github', 'resume', 'portfolio', 'email']
const ALL_SLUGS = [...TOOL_SLUGS, ...ABOUT_SLUGS]
const SITE_TOOL_COLUMN_COUNT = 9

const createRecordingDb = (existingSlugs: string[]) => {
    const queries: RecordedQuery[] = []
    const db = drizzle(
        async (sqlText, params) => {
            queries.push({ sql: sqlText, params })
            if (sqlText.startsWith('select')) return { rows: existingSlugs.map((slug) => [slug]) }
            return { rows: [{ affectedRows: ALL_SLUGS.length - existingSlugs.length, insertId: 1 }] }
        },
        { schema, mode: 'default' },
    ) as unknown as Database

    return { db, queries }
}

describe('createSiteToolSeedRows', () => {
    test('bblog TOOL_LINKS 7개를 같은 순서 · 값으로 만든다', () => {
        const toolRows = createSiteToolSeedRows(NOW).filter((row) => row.section === 'tools')
        expect(toolRows.map(({ slug, label, href, icon }) => ({ slug, label, href, icon }))).toEqual([
            { slug: 'storage', label: '스토리지', href: 'https://storage.gumyo.net', icon: 'box' },
            { slug: 'mail', label: '개인 메일함', href: 'https://mail.gumyo.net', icon: 'mail' },
            { slug: 'deal', label: '핫딜 모음', href: 'https://deal.gumyo.net', icon: 'flame' },
            { slug: 'calendar', label: 'CalDAV 캘린더', href: 'https://calendar.gumyo.net', icon: 'calendar' },
            { slug: 'luck', label: '로또 번호 확인기', href: 'https://luck.gumyo.net', icon: 'clover' },
            { slug: 'badge', label: '뱃지 생성기', href: 'https://badge.hyns.dev', icon: 'image' },
            { slug: 'rirekisyo', label: '일본어 이력서/경력기술서 생성기', href: 'https://rirekisyo.gumyo.net', icon: 'file-text' },
        ])
    })

    test('bblog 소개 링크 4개를 about 으로 만든다', () => {
        const aboutRows = createSiteToolSeedRows(NOW).filter((row) => row.section === 'about')
        expect(aboutRows.map(({ slug, href, icon, sortOrder }) => ({ slug, href, icon, sortOrder }))).toEqual([
            { slug: 'github', href: 'https://github.com/B-HS', icon: 'github', sortOrder: 10 },
            { slug: 'resume', href: 'https://resume.gumyo.net', icon: 'scroll-text', sortOrder: 20 },
            { slug: 'portfolio', href: 'https://pf.hyns.dev', icon: 'paperclip', sortOrder: 30 },
            { slug: 'email', href: 'mailto:hs@gumyo.net', icon: 'mail', sortOrder: 40 },
        ])
    })

    test('sort_order 는 구역마다 10 단위, 숨김 없음, 생성 · 수정 시각은 now 다', () => {
        const rows = createSiteToolSeedRows(NOW)

        expect(rows.map((row) => row.sortOrder)).toEqual([10, 20, 30, 40, 50, 60, 70, 10, 20, 30, 40])
        expect(rows.every((row) => !row.isHide && row.createdAt === NOW && row.updatedAt === NOW)).toBe(true)
    })

    test('아이콘은 허용 목록 안이고 주소는 https(about 은 mailto 도) 다', () => {
        const allowedIcons: readonly string[] = SITE_TOOL_ICONS
        const allowedProtocols = (section: string) => (section === 'about' ? ['https:', 'mailto:'] : ['https:'])

        expect(
            createSiteToolSeedRows(NOW).every(
                (row) => allowedIcons.includes(row.icon) && allowedProtocols(row.section).includes(new URL(row.href).protocol),
            ),
        ).toBe(true)
    })
})

describe('seedSiteTools', () => {
    test('--dry-run 이면 slug 로 존재만 확인하고 INSERT 하지 않는다', async () => {
        const { db, queries } = createRecordingDb([])

        const result = await seedSiteTools(db, { isDryRun: true, now: NOW })

        expect(result).toEqual({ skippedSlugs: [], missingSlugs: ALL_SLUGS, insertedCount: 0 })
        expect(queries).toHaveLength(1)
        expect(queries[0].sql).toBe('select `slug` from `site_tools` where `site_tools`.`slug` in (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)')
        expect(queries[0].params).toEqual(ALL_SLUGS)
    })

    test('없는 slug 만 INSERT 한다', async () => {
        const { db, queries } = createRecordingDb(['storage', 'deal'])

        const result = await seedSiteTools(db, { isDryRun: false, now: NOW })

        expect(result).toEqual({
            skippedSlugs: ['storage', 'deal'],
            missingSlugs: ['mail', 'calendar', 'luck', 'badge', 'rirekisyo', ...ABOUT_SLUGS],
            insertedCount: 9,
        })
        expect(queries).toHaveLength(2)
        expect(queries[1].sql.startsWith('insert into `site_tools`')).toBe(true)
        expect(queries[1].params).toHaveLength(9 * SITE_TOOL_COLUMN_COUNT)
        expect(queries[1].params.slice(0, SITE_TOOL_COLUMN_COUNT)).toEqual([
            'mail',
            'tools',
            '개인 메일함',
            'https://mail.gumyo.net',
            'mail',
            20,
            false,
            NOW_BOUND,
            NOW_BOUND,
        ])
    })

    test('11개가 모두 있으면 INSERT 하지 않는다(여러 번 실행해도 결과가 같다)', async () => {
        const { db, queries } = createRecordingDb(ALL_SLUGS)

        const result = await seedSiteTools(db, { isDryRun: false, now: NOW })

        expect(result).toEqual({ skippedSlugs: ALL_SLUGS, missingSlugs: [], insertedCount: 0 })
        expect(queries).toHaveLength(1)
    })
})
