import { expect, test } from 'bun:test'
import { BLOG_ORIGIN } from './request'
import { useHub } from './server'

const IMAGE = '11111111-1111-4111-8111-111111111111'

const getHub = useHub({ upstream: [{ match: /^DELETE \/r2\//, status: 500, body: '' }] })

test('저장소에서 지우지 못하면 그림의 행을 남긴다', async () => {
    const before = await getHub().readTables()
    const response = await getHub().request(`/api/blog/admin/images/${IMAGE}?force=true`, { method: 'DELETE', actor: 'editor', origin: BLOG_ORIGIN })
    expect([response.status, response.json]).toMatchObject([500, { error: { code: 'INTERNAL_ERROR' } }])
    expect(getHub().takeUpstreamRequests()).toContain(`DELETE /r2/compare-bucket/${IMAGE}.webp`)
    expect(await getHub().readTables()).toEqual(before)
})
