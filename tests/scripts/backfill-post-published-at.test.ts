import { describe, expect, test } from 'bun:test'
import { drizzle } from 'drizzle-orm/mysql-proxy'
import * as schema from '../../db/schema'
import type { Database } from '../../db'
import { backfillPostPublishedAt } from '../../scripts/backfill-post-published-at'

type RecordedQuery = { sql: string; params: unknown[] }

const createRecordingDb = ({ targetCount, affectedRows }: { targetCount: number; affectedRows: number }) => {
    const queries: RecordedQuery[] = []
    const db = drizzle(
        async (sqlText, params) => {
            queries.push({ sql: sqlText, params })
            if (sqlText.startsWith('select')) return { rows: [[targetCount]] }
            return { rows: [{ affectedRows, insertId: 0 }] }
        },
        { schema, mode: 'default' },
    ) as unknown as Database

    return { db, queries }
}

const EXPECTED_WHERE = 'where (`posts`.`isPublished` = ? and `posts`.`published_at` is null)'

describe('backfillPostPublishedAt', () => {
    test('--dry-run 이면 대상 수만 세고 UPDATE 하지 않는다', async () => {
        const { db, queries } = createRecordingDb({ targetCount: 3, affectedRows: 3 })

        const result = await backfillPostPublishedAt(db, { isDryRun: true })

        expect(result).toEqual({ targetCount: 3, updatedCount: 0 })
        expect(queries).toHaveLength(1)
        expect(queries[0].sql).toBe(`select count(*) from \`posts\` ${EXPECTED_WHERE}`)
        expect(queries[0].params).toEqual([true])
    })

    test('발행됐고 published_at 이 NULL 인 행만 published_at = created_at 으로 채운다', async () => {
        const { db, queries } = createRecordingDb({ targetCount: 3, affectedRows: 3 })

        const result = await backfillPostPublishedAt(db, { isDryRun: false })

        expect(result).toEqual({ targetCount: 3, updatedCount: 3 })
        expect(queries).toHaveLength(2)
        expect(queries[1].sql).toBe(`update \`posts\` set \`published_at\` = \`posts\`.\`created_at\` ${EXPECTED_WHERE}`)
        expect(queries[1].params).toEqual([true])
    })

    test('대상이 0건이면 UPDATE 하지 않는다(두 번째 실행도 결과가 같다)', async () => {
        const { db, queries } = createRecordingDb({ targetCount: 0, affectedRows: 0 })

        const result = await backfillPostPublishedAt(db, { isDryRun: false })

        expect(result).toEqual({ targetCount: 0, updatedCount: 0 })
        expect(queries).toHaveLength(1)
    })
})
