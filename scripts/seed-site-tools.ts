import { inArray } from 'drizzle-orm'
import { closeDb, getDb, type Database } from '../db'
import { siteTools } from '../db/schema'
import type { SiteToolIcon } from '../lib/site-tool-icon'
import type { SiteLinkSection } from '../lib/site-link-section'

const LOG_PREFIX = '[seed-site-tools]'
const SORT_ORDER_STEP = 10

type SiteLinkSeed = { slug: string; label: string; href: string; icon: SiteToolIcon }

const SITE_ABOUT_SEEDS = [
    { slug: 'github', label: '깃허브', href: 'https://github.com/B-HS', icon: 'github' },
    { slug: 'resume', label: '이력서', href: 'https://resume.gumyo.net', icon: 'scroll-text' },
    { slug: 'portfolio', label: '포트폴리오', href: 'https://pf.hyns.dev', icon: 'paperclip' },
    { slug: 'email', label: '이메일', href: 'mailto:hs@gumyo.net', icon: 'mail' },
] as const satisfies readonly SiteLinkSeed[]

const SITE_TOOL_SEEDS = [
    { slug: 'storage', label: '스토리지', href: 'https://storage.gumyo.net', icon: 'box' },
    { slug: 'mail', label: '개인 메일함', href: 'https://mail.gumyo.net', icon: 'mail' },
    { slug: 'deal', label: '핫딜 모음', href: 'https://deal.gumyo.net', icon: 'flame' },
    { slug: 'calendar', label: 'CalDAV 캘린더', href: 'https://calendar.gumyo.net', icon: 'calendar' },
    { slug: 'luck', label: '로또 번호 확인기', href: 'https://luck.gumyo.net', icon: 'clover' },
    { slug: 'badge', label: '뱃지 생성기', href: 'https://badge.hyns.dev', icon: 'image' },
    { slug: 'rirekisyo', label: '일본어 이력서/경력기술서 생성기', href: 'https://rirekisyo.gumyo.net', icon: 'file-text' },
] as const satisfies readonly SiteLinkSeed[]

const toSeedRows = (section: SiteLinkSection, seeds: readonly SiteLinkSeed[], now: Date) =>
    seeds.map((seed, index) => ({
        ...seed,
        section,
        sortOrder: (index + 1) * SORT_ORDER_STEP,
        isHide: false,
        createdAt: now,
        updatedAt: now,
    }))

export const createSiteToolSeedRows = (now: Date) => [...toSeedRows('tools', SITE_TOOL_SEEDS, now), ...toSeedRows('about', SITE_ABOUT_SEEDS, now)]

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
