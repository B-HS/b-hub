import { beforeAll, describe, expect, test } from 'bun:test'
import { createCalls } from './mail-calls'
import { useHub } from './server'

const UPLOADS = '/api/mail/uploads'
const DAY = 24 * 60 * 60 * 1000

type Upload = { id: number; url?: string; userId?: string; filename: string; sizeBytes: number }
type Summary = { count: number; totalBytes: number }

const idsOf = (uploads: Upload[]) => uploads.map(({ id }) => id)

describe('올린 첨부', () => {
    const getHub = useHub()
    const { get, send, manage } = createCalls(getHub)
    const readSummary = async (query = '') => (await manage<Summary>(`/uploads/summary${query}`)).data

    beforeAll(async () => {
        const daysAgo = (days: number) => new Date(Date.now() - days * DAY)
        await getHub().sql`
            INSERT INTO mail_uploads (id, user_id, r2_key, is_inline, created_at) VALUES
                (11, 'compare-user-normal', 'mail/uploads/n/11', 0, ${daysAgo(29.9)}),
                (12, 'compare-user-other', 'mail/uploads/o/12', 1, ${daysAgo(30.1)})`
        await getHub().sql`
            INSERT INTO cloud_assets (user_id, s3_key, original_name, mime_type, size_bytes, file_hash, purpose) VALUES
                ('compare-user-normal', 'mail/uploads/n/11', '100%_보고서.pdf', 'application/pdf', 25000000, 'mail_11', 'mail'),
                ('compare-user-other', 'mail/uploads/o/12', 'a.png', 'image/png', 7, 'mail_12', 'mail')`
        await getHub().sql`UPDATE mail_uploads SET created_at = ${daysAgo(60)} WHERE id IN (1, 2)`
    })

    test('본인은 자기 것만 주소와 함께 본다', async () => {
        const { data, total, text } = await get<Upload[]>(UPLOADS)
        expect([total, idsOf(data)]).toEqual([2, [11, 1]])
        expect(data[0]).toMatchObject({ url: expect.stringContaining('mail/uploads/n/11'), mimeType: 'application/pdf', isInline: false })
        expect(Object.keys(data[0] ?? {}).toSorted()).toEqual(['createdAt', 'filename', 'id', 'isInline', 'mimeType', 'sizeBytes', 'url'])
        expect(text).not.toContain('admin')
        expect(idsOf((await get<Upload[]>(`${UPLOADS}?limit=1&page=2`)).data)).toEqual([1])
        expect((await get(`${UPLOADS}?limit=101`)).status).toBe(400)
        expect(await get(UPLOADS, 'editor')).toMatchObject({ status: 200, data: [], total: 0 })
    })

    test('관리자는 모두의 것을 보지만 저장소의 키와 주소는 보지 않는다', async () => {
        const { data, total, text } = await manage<Upload[]>('/uploads')
        expect([total, idsOf(data)]).toEqual([4, [11, 12, 2, 1]])
        expect(data[1]).toMatchObject({
            userId: 'compare-user-other',
            userEmail: 'other@example.test',
            filename: 'a.png',
            sizeBytes: 7,
            isInline: true,
        })
        expect(text).not.toContain('mail/uploads')
        expect(text).not.toContain('r2')
    })

    test.each([
        ['', [11, 12, 2, 1]],
        ['?sort=createdAt&order=asc', [1, 2, 12, 11]],
        ['?sort=size', [11, 12, 2, 1]],
        ['?sort=size&order=asc', [1, 2, 12, 11]],
        ['?q=%25_', [11]],
        ['?q=TXT', [2, 1]],
        ['?userId=compare-user-other', [12]],
        ['?olderThanDays=30', [12, 2, 1]],
        ['?olderThanDays=31&q=admin', [2]],
        ['?olderThanDays=3650', []],
    ])('목록과 합계의 조건이 같다: %s', async (query, expected) => {
        const { data } = await manage<Upload[]>(`/uploads${query}`)
        expect(idsOf(data)).toEqual(expected)
        const totalBytes = data.reduce((sum, { sizeBytes }) => sum + sizeBytes, 0)
        expect(await readSummary(query)).toEqual({ count: expected.length, totalBytes })
    })

    test.each(['olderThanDays=0', 'olderThanDays=3651', 'olderThanDays=many', 'userId='])('받지 않는 조건: %s', async (query) => {
        expect((await manage(`/uploads?${query}`)).status).toBe(400)
        expect((await manage(`/uploads/summary?${query}`)).status).toBe(400)
    })

    test('받지 않는 순서', async () => {
        for (const query of ['sort=name', 'sort=size;', 'order=up']) expect((await manage(`/uploads?${query}`)).status).toBe(400)
    })

    test('관리자가 지우면 저장소의 파일도 지운다', async () => {
        getHub().takeUpstreamRequests()
        expect(await manage('/uploads/12', 'DELETE')).toMatchObject({ status: 200, data: { id: 12 } })
        expect(getHub().takeUpstreamRequests()).toEqual(['DELETE /r2/compare-bucket/mail/uploads/o/12'])
        expect(await readSummary('?userId=compare-user-other')).toEqual({ count: 0, totalBytes: 0 })
        expect(await manage('/uploads/12', 'DELETE')).toMatchObject({ status: 404, code: 'MAIL_UPLOAD_NOT_FOUND' })
        expect(getHub().takeUpstreamRequests()).toEqual([])
    })

    test('본인이 지운 것은 목록에서 사라지고, 남의 것은 지우지 못한다', async () => {
        expect(await send('DELETE', `${UPLOADS}/2`)).toMatchObject({ status: 404, code: 'MAIL_UPLOAD_NOT_FOUND' })
        expect((await send('DELETE', `${UPLOADS}/11`)).status).toBe(200)
        expect(idsOf((await get<Upload[]>(UPLOADS)).data)).toEqual([1])
    })
})

describe('저장소가 실패할 때', () => {
    const getHub = useHub({ upstream: [{ match: /^DELETE \/r2\//, status: 500, body: '' }] })
    const { send, manage } = createCalls(getHub)

    test('행을 남긴다', async () => {
        const before = await getHub().readTables()
        expect(await manage('/uploads/2', 'DELETE')).toMatchObject({ status: 500, code: 'INTERNAL_ERROR' })
        expect(await send('DELETE', `${UPLOADS}/1`)).toMatchObject({ status: 500, code: 'INTERNAL_ERROR' })
        expect(getHub().takeUpstreamRequests()).toHaveLength(2)
        expect(await getHub().readTables()).toEqual(before)
    })
})
