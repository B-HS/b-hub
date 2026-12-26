import { describe, expect, test } from 'bun:test'
import { CRON_SECRET } from '../config'
import type { UpstreamFixture } from '../types'
import { GOOGLE_DRIVE, addFile, openObject, readData, readFile, storeObject } from './drive'
import { useHub, type Hub } from './server'

const MONTH_MINUTES = 60 * 24 * 31
const DAY_MINUTES = 60 * 25
const SECRET = { authorization: `Bearer ${CRON_SECRET}` }

const EVICT = 'drive/evict-r2'
const OLD_FILE = { tiers: 'L1,L3', minutesAgo: MONTH_MINUTES }

const ask = async (hub: Hub, job: string, query = '') => hub.request(`/api/jobs/${job}${query}`, { method: 'POST', headers: SECRET })
/** Starts a job or a dry run, which has to succeed. */
const createStart =
    (getHub: () => Hub) =>
    async (job: string, query = '') => {
        const response = await ask(getHub(), job, query)
        expect([job, response.status]).toEqual([job, 200])
        return readData<unknown>(response)
    }

describe('파일을 옮기고 지우는 작업', () => {
    const getHub = useHub({ upstream: GOOGLE_DRIVE })
    const start = createStart(getHub)

    test.each([
        [EVICT, 'evicted', OLD_FILE],
        ['drive/auto-promote', 'promoted', { tiers: 'L3', views: 5 }],
        ['drive/clean-uploads', 'cleaned', { tiers: 'L1', status: 'uploading', token: 'left', minutesAgo: DAY_MINUTES }],
    ] as const)('%s: 미리 보기는 수만 알려 주고, 실행하면 그만큼 처리한다', async (job, field, file) => {
        const others = job === EVICT ? { missingOnGoogleDrive: 0 } : {}
        const base = { [EVICT]: 4000, 'drive/auto-promote': 4100, 'drive/clean-uploads': 4200 }[job]
        const before = readData<{ result: Record<string, number> }>(await ask(getHub(), job, '?dryRun=true')).result[field]
        const keys = await Promise.all([1, 2, 3].map((index) => addFile(getHub(), { ...file, id: base + index, googleId: `gd-${base + index}` })))
        if (file.tiers !== 'L3') for (const key of keys) await storeObject(key, 'content')
        const total = (before ?? 0) + keys.length
        const tables = await getHub().readTables()
        getHub().takeUpstreamRequests()

        expect(await start(job, '?dryRun=true')).toEqual({ dryRun: true, result: { [field]: total, ...others } })
        expect(await getHub().readTables()).toEqual(tables)
        expect(getHub().takeUpstreamRequests()).toHaveLength(job === EVICT ? total : 0)

        expect(await start(job)).toEqual({ dryRun: false, result: { [field]: total, ...others } })
        expect(await start(job, '?dryRun=true')).toEqual({ dryRun: true, result: { [field]: 0, ...others } })
        for (const key of keys) expect([key, (await openObject(key)).status]).toEqual([key, field === 'promoted' ? 200 : 404])
    })
})

describe('Google Drive 에 없는 파일 내리기', () => {
    const upstream: UpstreamFixture[] = [
        { match: /^GET .*files\/gd-gone\?fields/, status: 404, body: '{}' },
        { match: /^GET .*files\/gd-trash\?fields/, body: JSON.stringify({ size: '1', trashed: true }) },
        { match: /^GET .*files\/gd-short\?fields/, body: JSON.stringify({ size: '0', trashed: false }) },
        ...GOOGLE_DRIVE,
    ]
    const getHub = useHub({ upstream })
    const start = createStart(getHub)

    test('저장소에 남기고 수를 따로 알려 준다', async () => {
        const kept = ['gone', 'trash', 'short']
        const add = async (name: string, index: number) => {
            const key = await addFile(getHub(), { ...OLD_FILE, id: 4300 + index, googleId: `gd-${name}` })
            await storeObject(key, 'content')
            return key
        }
        const keys = await Promise.all([...kept, 'there'].map(add))
        const result = { evicted: 1, missingOnGoogleDrive: kept.length }
        expect(await start(EVICT, '?dryRun=true')).toEqual({ dryRun: true, result })
        expect(await start(EVICT)).toEqual({ dryRun: false, result })
        const states = await Promise.all(keys.map(async (key) => (await openObject(key)).status))
        expect(states).toEqual([200, 200, 200, 404])
        expect((await readFile(getHub(), 4300)).storage_tiers).toBe('L1,L3')
    })

    test('Google 이 답하지 않으면 지우지 않고, 미리 보기는 실패한다', async () => {
        const key = await addFile(getHub(), { ...OLD_FILE, id: 4310, googleId: 'gd-unclear' })
        await storeObject(key, 'content')
        upstream.unshift({ match: /^GET .*files\/gd-unclear\?fields/, status: 500, body: '{}' })
        expect((await ask(getHub(), EVICT, '?dryRun=true')).status).toBeGreaterThanOrEqual(500)
        expect(await start(EVICT)).toMatchObject({ result: { evicted: 0 } })
        upstream.shift()
        expect((await openObject(key)).status).toBe(200)
        expect(await start(EVICT)).toMatchObject({ result: { evicted: 1 } })
    })
})

describe('Google Drive 에 연결되지 않은 서버', () => {
    const getHub = useHub({ environment: { GOOGLE_CLIENT_ID: '', GOOGLE_CLIENT_SECRET: '' } })

    test('아무것도 내리지 않고 실패로 끝난다', async () => {
        const key = await addFile(getHub(), { ...OLD_FILE, id: 4320, googleId: 'gd-4320' })
        await storeObject(key, 'content')
        for (const query of ['?dryRun=true', '']) {
            const { status, json } = await ask(getHub(), EVICT, query)
            expect([status, json]).toMatchObject([503, { error: { code: 'SERVICE_NOT_CONFIGURED' } }])
        }
        expect((await openObject(key)).status).toBe(200)
        const [run]: { status: string }[] = await getHub().sql`SELECT status FROM job_run WHERE name = 'evict-r2'`
        expect(run?.status).toBe('failed')
    })
})
