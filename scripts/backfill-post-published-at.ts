import { and, count, eq, isNull, sql } from 'drizzle-orm'
import { closeDb, getDb, type Database } from '../db'
import { posts } from '../db/schema'

const LOG_PREFIX = '[backfill-post-published-at]'

const createBackfillCondition = () => and(eq(posts.isPublished, true), isNull(posts.publishedAt))

export const backfillPostPublishedAt = async (db: Database, { isDryRun }: { isDryRun: boolean }) => {
    const condition = createBackfillCondition()
    const [{ targetCount }] = await db.select({ targetCount: count() }).from(posts).where(condition)
    if (isDryRun || targetCount === 0) return { targetCount, updatedCount: 0 }

    const [result] = await db
        .update(posts)
        .set({ publishedAt: sql`${posts.createdAt}` })
        .where(condition)

    return { targetCount, updatedCount: result.affectedRows }
}

const run = async () => {
    const isDryRun = process.argv.includes('--dry-run')
    const { targetCount, updatedCount } = await backfillPostPublishedAt(getDb(), { isDryRun })

    console.log(`${LOG_PREFIX} published_at 이 비어 있는 발행 글 ${targetCount}건`)
    console.log(isDryRun ? `${LOG_PREFIX} [DRY-RUN] 갱신하지 않았습니다` : `${LOG_PREFIX} published_at = created_at 갱신 완료 ${updatedCount}건`)
    await closeDb()
}

if (import.meta.main) {
    run().catch(async (error) => {
        console.error(error)
        await closeDb()
        process.exit(1)
    })
}
