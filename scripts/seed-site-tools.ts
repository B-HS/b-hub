import { inArray } from 'drizzle-orm'
import { closeDb, getDb, type Database } from '../db'
import { siteTools } from '../db/schema'
import type { SiteToolIcon } from '../lib/site-tool-icon'

const LOG_PREFIX = '[seed-site-tools]'
const SORT_ORDER_STEP = 10

const SITE_TOOL_SEEDS = [
    { slug: 'storage', label: '스토리지', href: 'https://storage.gumyo.net', icon: 'box' },
    { slug: 'mail', label: '개인 메일함', href: 'https://mail.gumyo.net', icon: 'mail' },
    { slug: 'deal', label: '핫딜 모음', href: 'https://deal.gumyo.net', icon: 'flame' },
    { slug: 'calendar', label: 'CalDAV 캘린더', href: 'https://calendar.gumyo.net', icon: 'calendar' },
    { slug: 'luck', label: '로또 번호 확인기', href: 'https://luck.gumyo.net', icon: 'clover' },
    { slug: 'badge', label: '뱃지 생성기', href: 'https://badge.hyns.dev', icon: 'image' },
    { slug: 'rirekisyo', label: '일본어 이력서/경력기술서 생성기', href: 'https://rirekisyo.gumyo.net', icon: 'file-text' },
] as const satisfies readonly { slug: string; label: string; href: string; icon: SiteToolIcon }[]

export const createSiteToolSeedRows = (now: Date) =>
    SITE_TOOL_SEEDS.map((seed, index) => ({
        ...seed,
        sortOrder: (index + 1) * SORT_ORDER_STEP,
        isHide: false,
        createdAt: now,
        updatedAt: now,
    }))

export const seedSiteTools = async (db: Database, { isDryRun, now }: { isDryRun: boolean; now: Date }) => {
    const rows = createSiteToolSeedRows(now)
    const existing = await db
        .select({ slug: siteTools.slug })
        .from(siteTools)
        .where(
            inArray(
                siteTools.slug,
                rows.map((row) => row.slug),
            ),
        )
    const existingSlugs = new Set(existing.map((row) => row.slug))
    const missingRows = rows.filter((row) => !existingSlugs.has(row.slug))

    if (!isDryRun && missingRows.length > 0) await db.insert(siteTools).values(missingRows)

    return {
        skippedSlugs: rows.filter((row) => existingSlugs.has(row.slug)).map((row) => row.slug),
        missingSlugs: missingRows.map((row) => row.slug),
        insertedCount: isDryRun ? 0 : missingRows.length,
    }
}

const formatSlugs = (slugs: string[]) => (slugs.length > 0 ? slugs.join(', ') : '-')

const run = async () => {
    const isDryRun = process.argv.includes('--dry-run')
    const { skippedSlugs, missingSlugs, insertedCount } = await seedSiteTools(getDb(), { isDryRun, now: new Date() })

    console.log(`${LOG_PREFIX} 이미 있어 건너뜀 ${skippedSlugs.length}개: ${formatSlugs(skippedSlugs)}`)
    console.log(`${LOG_PREFIX} 추가 대상 ${missingSlugs.length}개: ${formatSlugs(missingSlugs)}`)
    console.log(isDryRun ? `${LOG_PREFIX} [DRY-RUN] 추가하지 않았습니다` : `${LOG_PREFIX} 추가 완료 ${insertedCount}개`)
    await closeDb()
}

if (import.meta.main) {
    run().catch(async (error) => {
        console.error(error)
        await closeDb()
        process.exit(1)
    })
}
