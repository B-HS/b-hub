import { eq } from 'drizzle-orm'
import { closeDb, getDb, type Database } from '../db'
import { siteProfile } from '../db/schema'
import { SITE_PROFILE_ID } from '../service/domain/blog/site-settings'

const LOG_PREFIX = '[seed-site-profile]'

const SITE_PROFILE_SEED = {
    name: 'Hyunseok Byun',
    handle: '@B-HS',
    roleLabel: 'Frontend Developer',
    tagline: '잡식성 개발자',
    logBio: 'テッテレー',
    startedOn: '2023-04-01',
    location: 'South Korea @ Seoul',
} as const

export const createSiteProfileSeedRow = (now: Date) => ({ ...SITE_PROFILE_SEED, id: SITE_PROFILE_ID, createdAt: now, updatedAt: now })

export const seedSiteProfile = async (db: Database, { isDryRun, now }: { isDryRun: boolean; now: Date }) => {
    const existing = await db.select({ id: siteProfile.id }).from(siteProfile).where(eq(siteProfile.id, SITE_PROFILE_ID))
    const isMissing = existing.length === 0

    if (!isDryRun && isMissing) await db.insert(siteProfile).values(createSiteProfileSeedRow(now))

    return { isMissing, isInserted: !isDryRun && isMissing }
}

const run = async () => {
    const isDryRun = process.argv.includes('--dry-run')
    const { isMissing, isInserted } = await seedSiteProfile(getDb(), { isDryRun, now: new Date() })

    console.log(isMissing ? `${LOG_PREFIX} 프로필 행이 없습니다` : `${LOG_PREFIX} 프로필 행이 이미 있어 건너뜀`)
    if (isDryRun) console.log(`${LOG_PREFIX} [DRY-RUN] 추가하지 않았습니다`)
    if (isInserted) console.log(`${LOG_PREFIX} 추가 완료`)
    await closeDb()
}

if (import.meta.main) {
    run().catch(async (error) => {
        console.error(error)
        await closeDb()
        process.exit(1)
    })
}
