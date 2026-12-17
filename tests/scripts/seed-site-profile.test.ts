import { describe, expect, test } from 'bun:test'
import { drizzle } from 'drizzle-orm/mysql-proxy'
import * as schema from '../../db/schema'
import type { Database } from '../../db'
import { siteProfileSchema } from '../../dto/blog/site-settings'
import { createSiteProfileSeedRow, seedSiteProfile } from '../../scripts/seed-site-profile'

type RecordedQuery = { sql: string; params: unknown[] }

const NOW = new Date('2026-12-17T10:00:00.000Z')
const NOW_BOUND = '2026-12-17 10:00:00.000'
const SELECT_SQL = 'select `id` from `site_profile` where `site_profile`.`id` = ?'

const createRecordingDb = (hasRow: boolean) => {
    const queries: RecordedQuery[] = []
    const db = drizzle(
        async (sqlText, params) => {
            queries.push({ sql: sqlText, params })
            if (sqlText.startsWith('select')) return { rows: hasRow ? [[1]] : [] }
            return { rows: [{ affectedRows: 1, insertId: 0 }] }
        },
        { schema, mode: 'default' },
    ) as unknown as Database

    return { db, queries }
}

describe('createSiteProfileSeedRow', () => {
    test('계약의 시드 값을 id 1 로 만들고 저장 검증을 통과한다', () => {
        const row = createSiteProfileSeedRow(NOW)
        const { id, createdAt, updatedAt, ...profile } = row

        expect([id, createdAt, updatedAt]).toEqual([1, NOW, NOW])
        expect(profile).toEqual({
            name: 'Hyunseok Byun',
            handle: '@B-HS',
            roleLabel: 'Frontend Developer',
            tagline: '잡식성 개발자',
            logBio: 'テッテレー',
            startedOn: '2023-04-01',
            location: 'South Korea @ Seoul',
        })
        expect(siteProfileSchema.parse(profile)).toEqual(profile)
    })
})

describe('seedSiteProfile', () => {
    test('--dry-run 이면 행 존재만 확인하고 INSERT 하지 않는다', async () => {
        const { db, queries } = createRecordingDb(false)

        const result = await seedSiteProfile(db, { isDryRun: true, now: NOW })

        expect(result).toEqual({ isMissing: true, isInserted: false })
        expect(queries).toEqual([{ sql: SELECT_SQL, params: [1] }])
    })

    test('행이 없으면 INSERT 한다', async () => {
        const { db, queries } = createRecordingDb(false)

        const result = await seedSiteProfile(db, { isDryRun: false, now: NOW })

        expect(result).toEqual({ isMissing: true, isInserted: true })
        expect(queries).toHaveLength(2)
        expect(queries[1].sql.startsWith('insert into `site_profile`')).toBe(true)
        expect(queries[1].params).toEqual([
            1,
            'Hyunseok Byun',
            '@B-HS',
            'Frontend Developer',
            '잡식성 개발자',
            'テッテレー',
            '2023-04-01',
            'South Korea @ Seoul',
            NOW_BOUND,
            NOW_BOUND,
        ])
    })

    test('행이 있으면 건드리지 않는다(여러 번 실행해도 결과가 같다)', async () => {
        const { db, queries } = createRecordingDb(true)

        const result = await seedSiteProfile(db, { isDryRun: false, now: NOW })

        expect(result).toEqual({ isMissing: false, isInserted: false })
        expect(queries).toEqual([{ sql: SELECT_SQL, params: [1] }])
    })
})
