import { describe, expect, test } from 'bun:test'
import {
    GOOGLE_DRIVE,
    OWNER,
    UPLOAD_SERVER,
    addFile,
    addFolder,
    listIds,
    makeOld,
    openObject,
    prepare,
    readData,
    readError,
    readFile,
    readOutcome,
    readTotal,
    report,
    setQuota,
    storeObject,
    uploadDirectly,
    type Item,
    type Prepared,
} from './drive'
import { CONSOLE_ORIGIN } from './request'
import { useHub, type Hub } from './server'

const ASSETS = '/api/drive/assets'
const CLEAN = '/api/drive/lifecycle/clean-uploads'
const DAY_MINUTES = 24 * 60
const MEGABYTE = 1024 * 1024
/** What the sample data of the user takes up. Uploads that never finished are not part of it. */
const SAMPLE_BYTES = 6060
const BLOCKED = ['exe', 'bat', 'cmd', 'scr', 'msi', 'pif', 'vbs', 'js', 'ps1', 'sh', 'com', 'jar', 'dll', 'wsf', 'hta', 'cpl', 'reg']

type Quota = { used: number; total: number; remaining: number; limits: { maxFileBytes: number; blockedExtensions: string[] } }
type KindUsage = { kind: string; count: number; sizeBytes: number }

const readQuota = async (hub: Hub) => readData<Quota>(await hub.request('/api/drive/quota', { actor: 'user' }))

describe('사용량', () => {
    const getHub = useHub()

    test('끝난 파일과 하루 안의 업로드만 센다', async () => {
        expect(await readQuota(getHub())).toMatchObject({ used: SAMPLE_BYTES, total: 10_000, remaining: 10_000 - SAMPLE_BYTES })
        const files = [
            { status: 'ready', minutesAgo: DAY_MINUTES * 100, size: 1 },
            { status: 'preparing', minutesAgo: DAY_MINUTES - 1, size: 2 },
            { status: 'uploading', minutesAgo: DAY_MINUTES - 1, size: 4 },
            { status: 'preparing', minutesAgo: DAY_MINUTES + 1, size: 100 },
            { status: 'uploading', minutesAgo: DAY_MINUTES + 1, size: 200 },
            { status: 'failed', minutesAgo: 0, size: 400 },
        ]
        for (const [index, file] of files.entries()) await addFile(getHub(), { id: 500 + index, ...file })
        const quota = await readQuota(getHub())
        expect([quota.used, quota.remaining]).toEqual([SAMPLE_BYTES + 7, 10_000 - SAMPLE_BYTES - 7])
    })

    test('종류별 사용량의 합이 한도 조회와 같고, 개수가 목록과 같다', async () => {
        const read = async (query = '', actor: 'user' | 'other' = 'user') => {
            const response = await getHub().request(`/api/drive/usage${query}`, { actor })
            expect(response.status).toBe(200)
            return readData<KindUsage[]>(response)
        }
        const add = (rows: KindUsage[], field: 'count' | 'sizeBytes') => rows.reduce((sum, row) => sum + row[field], 0)
        const countListed = async (query = '') => readTotal(await getHub().request(`${ASSETS}${query}`, { actor: 'user' }))
        const everything = await read()
        expect(add(everything, 'sizeBytes')).toBe((await readQuota(getHub())).used)
        expect(add(everything, 'count')).toBe(await countListed())
        expect(everything.find(({ kind }) => kind === 'video')).toEqual({ kind: 'video', count: 1, sizeBytes: 3000 })
        expect(await read('?folderId=compare-folder-photos')).toEqual([{ kind: 'image', count: 1, sizeBytes: 2000 }])
        expect(add(await read('?folderId=root'), 'count')).toBe(await countListed('?folderId=root'))
        expect(await read('?folderId=compare-folder-docs')).toEqual([])
        expect(await read('', 'other')).toEqual([])
        const foreign = await getHub().request('/api/drive/usage?folderId=compare-folder-admin', { actor: 'user' })
        expect([foreign.status, readError(foreign).code]).toEqual([404, 'DRIVE_FOLDER_NOT_FOUND'])
    })

    test('하루가 지난 업로드는 자리를 차지하지 않는다', async () => {
        await setQuota(getHub(), (await readQuota(getHub())).used + 10)
        const over = await prepare(getHub(), { sizeBytes: 11 })
        expect([over.status, readError(over).code]).toEqual([413, 'DRIVE_QUOTA_EXCEEDED'])
        expect((await prepare(getHub(), { sizeBytes: 10 })).status).toBe(200)
    })

    test('같은 파일을 다시 준비하면 먼저 준비한 크기를 빼고 센다', async () => {
        const { used } = await readQuota(getHub())
        await setQuota(getHub(), used)
        expect((await prepare(getHub(), { sizeBytes: 11 })).status).toBe(413)
        expect((await readQuota(getHub())).used).toBe(used - 10)
        await addFile(getHub(), { id: 520, status: 'failed', size: 1000, hash: 'failed' })
        const failed = await prepare(getHub(), { sizeBytes: 11, fileHash: 'failed' })
        expect([failed.status, readError(failed).code]).toEqual([413, 'DRIVE_QUOTA_EXCEEDED'])
        expect((await prepare(getHub(), { sizeBytes: 10, fileHash: 'failed' })).status).toBe(200)
    })

    test('서버로 바로 올릴 때도 자리가 있어야 한다', async () => {
        await setQuota(getHub(), (await readQuota(getHub())).used + 3)
        const before = await listIds(getHub())
        getHub().takeUpstreamRequests()
        const refused = await uploadDirectly(getHub(), new File(['four'], 'four.txt', { type: 'text/plain' }))
        expect([refused.status, readError(refused).code]).toEqual([413, 'DRIVE_QUOTA_EXCEEDED'])
        expect([await listIds(getHub()), getHub().takeUpstreamRequests()]).toEqual([before, []])
        const fits = await uploadDirectly(getHub(), new File(['3ch'], 'three.txt', { type: 'text/plain' }))
        expect([fits.status, (await readQuota(getHub())).remaining]).toEqual([200, 0])
    })

    test('실제 크기가 다르면 그 파일을 빼고 다시 센다', async () => {
        await setQuota(getHub(), (await readQuota(getHub())).used + 20)
        const fits = readData<Prepared>(await prepare(getHub(), { sizeBytes: 5, fileHash: 'grows' }))
        const finish = { fileHash: 'grows', storageTiers: 'L1' }
        expect((await report(getHub(), fits, 'complete', { ...finish, sizeBytes: 20 })).status).toBe(200)
        await setQuota(getHub(), (await readQuota(getHub())).used + 20)
        const grows = readData<Prepared>(await prepare(getHub(), { sizeBytes: 5, fileHash: 'too large' }))
        const refused = await report(getHub(), grows, 'complete', { ...finish, fileHash: 'too large', sizeBytes: 21 })
        expect([refused.status, readError(refused).code]).toEqual([413, 'DRIVE_QUOTA_EXCEEDED'])
        expect(await readFile(getHub(), grows.assetId)).toMatchObject({ upload_status: 'failed', upload_token: null })
    })
})

describe('하루가 지나 자리를 잃은 업로드', () => {
    const getHub = useHub()
    const SIZE = 3930
    const prepareLate = async (fileHash: string) => {
        const prepared = readData<Prepared>(await prepare(getHub(), { fileHash, sizeBytes: SIZE }))
        await makeOld(getHub(), prepared.assetId)
        return prepared
    }
    const finish = async (prepared: Prepared, fileHash: string) => {
        await storeObject(prepared.s3Key, 'content')
        return report(getHub(), prepared, 'complete', { fileHash, storageTiers: 'L1', sizeBytes: SIZE })
    }

    test('다른 파일이 자리를 채웠으면 끝낼 수 없다', async () => {
        const late = await prepareLate('late')
        expect((await readQuota(getHub())).used).toBe(SAMPLE_BYTES)
        const next = readData<Prepared>(await prepare(getHub(), { fileHash: 'next', sizeBytes: SIZE }))
        expect((await finish(next, 'next')).status).toBe(200)
        const refused = await finish(late, 'late')
        expect([refused.status, readError(refused).code]).toEqual([413, 'DRIVE_QUOTA_EXCEEDED'])
        expect((await readQuota(getHub())).remaining).toBeGreaterThanOrEqual(0)
        expect((await openObject(late.s3Key)).status).toBe(404)
        await getHub().request(`${ASSETS}/${next.assetId}`, { method: 'DELETE', actor: 'user' })
    })

    test('자리가 있으면 끝낼 수 있고, 동시에 끝내도 한도를 넘지 않는다', async () => {
        const names = ['one', 'two', 'three']
        const uploads: Prepared[] = []
        // Each one reserves almost everything that is left until it is old.
        for (const name of names) uploads.push(await prepareLate(name))
        const answers = await Promise.all(uploads.map((prepared, index) => finish(prepared, names[index] ?? '')))
        expect(answers.map(({ status }) => status).toSorted()).toEqual([200, 413, 413])
        expect((await readQuota(getHub())).used).toBe(SAMPLE_BYTES + SIZE)
    })

    test('저장하지 못한 업로드는 자리가 없어도 실패로 끝난다', async () => {
        await setQuota(getHub(), 1_000_000)
        const prepared = await prepareLate('failed')
        await setQuota(getHub(), 1)
        const answer = await report(getHub(), prepared, 'complete', { fileHash: 'failed', storageTiers: '' })
        expect([answer.status, readData<{ uploadStatus: string }>(answer).uploadStatus]).toEqual([200, 'failed'])
    })
})

describe('기록에 없는 저장소의 파일', () => {
    const getHub = useHub({ upstream: GOOGLE_DRIVE })

    test('파일을 지우면 함께 지운다', async () => {
        const uploads = [
            { id: 620, status: 'uploading', tiers: '' },
            { id: 621, status: 'preparing', tiers: '' },
            { id: 622, tiers: 'L3', googleId: 'gd-622' },
        ]
        const keys = await Promise.all(uploads.map((file) => addFile(getHub(), file)))
        for (const key of keys) await storeObject(key, 'left')
        const outcome = await readOutcome(getHub(), 'delete', { assetIds: uploads.map(({ id }) => id) })
        expect(outcome.done.length).toBe(uploads.length)
        for (const key of keys) expect([key, (await openObject(key)).status]).toEqual([key, 404])
    })

    test('같은 파일을 다시 올릴 때도 지운다', async () => {
        const key = await addFile(getHub(), { id: 625, status: 'preparing', tiers: '', hash: 'again' })
        await storeObject(key, 'left')
        expect((await prepare(getHub(), { fileHash: 'again' })).status).toBe(200)
        expect((await openObject(key)).status).toBe(404)
    })
})

describe('올리는 동안 지운 파일', () => {
    const getHub = useHub({
        upstream: [{ match: /^DELETE \/r2\/compare-bucket\/stuck/, status: 500, body: '' }, ...GOOGLE_DRIVE],
    })
    const remove = async (id: number) => getHub().request(`${ASSETS}/${id}`, { method: 'DELETE', actor: 'user' })
    const begin = async (fileHash: string) => {
        const prepared = readData<Prepared>(await prepare(getHub(), { fileHash }))
        expect((await report(getHub(), prepared, 'status', { status: 'uploading' })).status).toBe(200)
        return prepared
    }
    const takeDeletions = () =>
        getHub()
            .takeUpstreamRequests()
            .flatMap((request) => /^DELETE .*files\/([\w-]+)/.exec(request)?.[1] ?? [])

    test('바로 사라지고, 다 올라오면 저장소와 Google Drive 에서도 지운다', async () => {
        const { used } = await readQuota(getHub())
        const upload = await begin('cancelled')
        const { assetId } = upload
        const steps = [
            () => remove(assetId),
            () => getHub().request(`${ASSETS}/${assetId}`, { actor: 'user' }),
            () => getHub().request(`${ASSETS}/${assetId}/download`, { actor: 'user' }),
            () => getHub().request(`${ASSETS}/${assetId}/download-url`, { actor: 'user' }),
            () => getHub().request(`${ASSETS}/${assetId}`, { method: 'PATCH', actor: 'user', json: { originalName: 'a' } }),
            () => getHub().request(`${ASSETS}/${assetId}`, { method: 'PATCH', actor: 'user', json: { isPublic: true } }),
            () => getHub().request(`/api/drive/admin/assets/${assetId}`, { method: 'DELETE', actor: 'admin', origin: CONSOLE_ORIGIN }),
        ]
        expect((await remove(assetId)).status).toBe(200)
        for (const step of steps) {
            const answer = await step()
            expect([answer.status, readError(answer).code]).toEqual([404, 'DRIVE_ASSET_NOT_FOUND'])
        }
        expect((await readOutcome(getHub(), 'move', { assetIds: [assetId], targetFolderId: null })).done).toEqual([])
        const listed = readData<Item[]>(await getHub().request(`${ASSETS}?limit=100`, { actor: 'user' }))
        const everything = await getHub().request('/api/drive/admin/assets?limit=100', { actor: 'admin', origin: CONSOLE_ORIGIN })
        expect([...listed, ...readData<Item[]>(everything)].map(({ id }) => id)).not.toContain(assetId)
        expect((await readQuota(getHub())).used).toBe(used)
        const again = await prepare(getHub(), { fileHash: 'cancelled' })
        expect(again.status).toBe(200)

        await storeObject(upload.s3Key, 'content')
        expect((await report(getHub(), upload, 'gdrive-token')).status).toBe(401)
        getHub().takeUpstreamRequests()
        const refused = await report(getHub(), upload, 'complete', { storageTiers: 'L1,L3', gdriveFileId: 'gd-cancelled' })
        expect([refused.status, readError(refused).code]).toEqual([404, 'DRIVE_ASSET_NOT_FOUND'])
        expect([(await openObject(upload.s3Key)).status, takeDeletions()]).toEqual([404, ['gd-cancelled']])
        expect(await listIds(getHub())).not.toContain(assetId)
        expect((await report(getHub(), readData<Prepared>(again), 'complete', { storageTiers: 'L1' })).status).toBe(200)
    })

    test('폴더와 함께 지워도 같다', async () => {
        await addFolder(getHub(), 'cancelled')
        const key = await addFile(getHub(), { id: 640, status: 'uploading', tiers: '', token: 'token-640', folderId: 'cancelled' })
        expect((await getHub().request('/api/drive/folders/cancelled', { method: 'DELETE', actor: 'user' })).status).toBe(200)
        await storeObject(key, 'content')
        const upload = { assetId: 640, uploadToken: 'token-640', s3Key: key, uploadStatus: '', uploadUrl: '' }
        expect((await report(getHub(), upload, 'complete', { storageTiers: 'L1' })).status).toBe(404)
        expect([(await openObject(key)).status, (await listIds(getHub())).includes(640)]).toEqual([404, false])
    })

    test('끝났다는 연락이 없거나 지우지 못하면 하루 뒤에 정리한다', async () => {
        const silent = await begin('silent')
        const token = 'token-900'
        const stuck = await addFile(getHub(), { id: 900, key: 'stuck/900', status: 'uploading', tiers: '', token })
        for (const id of [silent.assetId, 900]) expect((await remove(id)).status).toBe(200)
        await storeObject(silent.s3Key, 'content')
        const upload = { assetId: 900, uploadToken: token, s3Key: stuck, uploadStatus: '', uploadUrl: '' }
        expect((await report(getHub(), upload, 'complete', { storageTiers: 'L1' })).status).toBe(404)
        await getHub().request(CLEAN, { headers: UPLOAD_SERVER })
        const left = [silent.assetId, 900]
        expect((await listIds(getHub())).filter((id) => left.includes(id)).toSorted()).toEqual(left.toSorted())
        expect((await openObject(silent.s3Key)).status).toBe(200)
        for (const id of left) await makeOld(getHub(), id)
        await getHub().request(CLEAN, { headers: UPLOAD_SERVER })
        expect((await listIds(getHub())).filter((id) => left.includes(id))).toEqual([900])
        expect((await openObject(silent.s3Key)).status).toBe(404)
    })

    test('기록에 없는 Google Drive 의 파일만 지운다', async () => {
        await addFile(getHub(), { id: 901, tiers: 'L3', googleId: 'gd-kept' })
        const upload = { assetId: 9999, uploadToken: 'token', s3Key: '', uploadStatus: '', uploadUrl: '' }
        getHub().takeUpstreamRequests()
        for (const [assetId, gdriveFileId, status] of [
            [9999, 'gd-lost', 404],
            [901, 'gd-other', 401],
            [901, 'gd-kept', 401],
            [9999, 'gd-kept', 404],
        ] as const)
            expect((await report(getHub(), { ...upload, assetId }, 'complete', { storageTiers: 'L3', gdriveFileId })).status).toBe(status)
        expect(takeDeletions()).toEqual(['gd-lost', 'gd-other'])
        expect((await readFile(getHub(), 901)).storage_tiers).toBe('L3')
    })
})

describe('끊긴 업로드 정리', () => {
    const getHub = useHub({
        upstream: [{ match: /^DELETE \/r2\/compare-bucket\/stuck/, status: 500, body: '' }, ...GOOGLE_DRIVE],
    })

    test('비밀 값이 없으면 401 이다', async () => {
        for (const method of ['GET', 'POST'])
            for (const headers of [undefined, { authorization: 'Bearer wrong' }])
                expect((await getHub().request(CLEAN, { method, actor: 'admin', headers })).status).toBe(401)
    })

    test('하루가 지난 것만 저장소의 파일과 함께 지운다', async () => {
        const before = await listIds(getHub())
        const old = DAY_MINUTES + 1
        const broken = await addFile(getHub(), { id: 600, status: 'uploading', token: 'token-600', tiers: '', minutesAgo: old })
        await addFile(getHub(), { id: 601, status: 'preparing', token: 'token-601', tiers: '', minutesAgo: old })
        await addFile(getHub(), { id: 602, status: 'failed', tiers: '', minutesAgo: old, googleId: 'gd-602' })
        await addFile(getHub(), { id: 603, status: 'uploading', token: 'token-603', tiers: '', minutesAgo: 20 })
        await addFile(getHub(), { id: 604, status: 'preparing', token: 'token-604', tiers: '', minutesAgo: DAY_MINUTES - 1 })
        await addFile(getHub(), { id: 605, status: 'ready', minutesAgo: old })
        await addFile(getHub(), { id: 606, status: 'uploading', token: 'token-606', tiers: '', minutesAgo: old, key: 'stuck/606' })
        await storeObject(broken, 'half')
        getHub().takeUpstreamRequests()

        const cleaned = await getHub().request(CLEAN, { method: 'POST', headers: UPLOAD_SERVER })
        // Two uploads of the sample data broke off as well.
        expect([cleaned.status, readData<unknown>(cleaned)]).toEqual([200, { cleaned: 5 }])
        expect(await listIds(getHub())).toEqual([...before.filter((id) => ![4, 8].includes(id)), 603, 604, 605, 606])
        expect((await openObject(broken)).status).toBe(404)
        expect(getHub().takeUpstreamRequests()).toContain('DELETE /www.googleapis.com/drive/v3/files/gd-602?supportsAllDrives=true')
        expect(await readFile(getHub(), 603)).toMatchObject({ upload_token: 'token-603' })
        const again = await getHub().request(CLEAN, { headers: UPLOAD_SERVER })
        expect(readData<unknown>(again)).toEqual({ cleaned: 0 })
    })

    test('지우지 못해 남은 업로드도 끝낼 수 없다', async () => {
        const late = { assetId: 606, uploadToken: 'token-606', s3Key: '', uploadStatus: '', uploadUrl: '' }
        expect((await report(getHub(), late, 'complete', { storageTiers: 'L1' })).status).toBe(401)
        const running = { ...late, assetId: 603, uploadToken: 'token-603' }
        expect((await report(getHub(), running, 'complete', { storageTiers: 'L1' })).status).toBe(200)
    })

    test('하루가 지난 전송은 목록에서 빠지고 같은 파일을 다시 올릴 수 있다', async () => {
        const files = [
            { id: 610, minutesAgo: DAY_MINUTES + 1, hash: 'gone' },
            { id: 611, minutesAgo: DAY_MINUTES - 1, hash: 'running' },
        ]
        for (const file of files) await addFile(getHub(), { ...file, name: `${file.hash}.bin`, status: 'uploading', tiers: '' })
        const key = (await readFile(getHub(), 610)).s3_key
        await storeObject(key, 'half')
        const listed = readData<Item[]>(await getHub().request(`${ASSETS}?uploadStatus=uploading`, { actor: 'user' }))
        expect(listed.map(({ id }) => id)).toEqual([611])

        expect((await prepare(getHub(), { fileHash: 'gone' })).status).toBe(200)
        expect(await listIds(getHub())).not.toContain(610)
        expect((await openObject(key)).status).toBe(404)
        const running = await prepare(getHub(), { fileHash: 'running' })
        expect([running.status, readError(running)]).toMatchObject([409, { code: 'DRIVE_DUPLICATE_FILE', existing: { assetId: 611 } }])
    })
})

describe('업로드 준비', () => {
    const getHub = useHub({
        environment: { MAX_UPLOAD_SIZE_BYTES: '5000', UPLOAD_SERVER_URL: 'https://upload.example.test/upload-blog-image' },
    })

    test('한도와 받지 않는 확장자를 알린다', async () => {
        const { limits } = await readQuota(getHub())
        expect(limits).toEqual({ maxFileBytes: 5000, blockedExtensions: BLOCKED })
    })

    test('상한과 같은 크기는 되고 1바이트 크면 413 이다', async () => {
        await setQuota(getHub(), 1_000_000)
        const prepared = await prepare(getHub(), { sizeBytes: 5000, fileHash: 'largest' })
        expect(readData<Prepared>(prepared)).toMatchObject({ uploadStatus: 'preparing', uploadUrl: 'https://upload.example.test/upload' })
        const large = await prepare(getHub(), { sizeBytes: 5001, fileHash: 'too large' })
        expect([large.status, readError(large).code]).toEqual([413, 'DRIVE_FILE_TOO_LARGE'])
        expect((await prepare(getHub(), { sizeBytes: 0 })).status).toBe(400)
    })

    test('형식이 비면 확장자로 정한다', async () => {
        for (const [originalName, expected] of [
            ['보고서.hwp', 'application/x-hwp'],
            ['server.log', 'text/plain'],
            ['Cargo.toml', 'application/toml'],
            ['이름 없는 형식.xyz', 'application/octet-stream'],
            ['README', 'application/octet-stream'],
        ] as const) {
            const response = await prepare(getHub(), { originalName, mimeType: '', fileHash: '' })
            expect([originalName, response.status]).toEqual([originalName, 200])
            expect((await readFile(getHub(), readData<Prepared>(response).assetId)).mime_type).toBe(expected)
        }
    })

    test('형식이 비어도 받지 않는 파일은 그대로 거절한다', async () => {
        for (const originalName of [...BLOCKED.map((ending) => `a.${ending.toUpperCase()}`), 'page.html', 'page.htm']) {
            const response = await prepare(getHub(), { originalName, mimeType: '', fileHash: '' })
            expect([originalName, response.status, readError(response).code]).toEqual([originalName, 422, 'DRIVE_INVALID_MIME_TYPE'])
        }
        for (const mimeType of ['pdf', 'text/plain; charset=한글', 'text/plain\r\nx: y'])
            expect([mimeType, (await prepare(getHub(), { mimeType, fileHash: '' })).status]).toEqual([mimeType, 422])
        expect((await prepare(getHub(), { mimeType: 'a'.repeat(101) })).status).toBe(400)
        expect((await prepare(getHub(), { mimeType: null })).status).toBe(400)
    })

    test('이미 있는 본인의 파일을 알린다', async () => {
        const response = await prepare(getHub(), { fileHash: 'hash-1' })
        expect(response.status).toBe(409)
        // The administrator has a file with the same hash.
        expect(readError(response)).toMatchObject({
            code: 'DRIVE_DUPLICATE_FILE',
            existing: { assetId: 1, originalName: '보고서 1.pdf', folderId: null },
        })
        const other = await getHub().request(`${ASSETS}/prepare`, {
            method: 'POST',
            actor: 'other',
            json: { originalName: 'a.pdf', mimeType: 'application/pdf', sizeBytes: 1, fileHash: 'hash-1' },
        })
        expect(other.status).toBe(200)
    })

    test('올린 뒤에 같은 파일로 밝혀져도 알린다', async () => {
        const prepared = readData<Prepared>(await prepare(getHub(), { fileHash: '' }))
        const response = await report(getHub(), prepared, 'complete', { fileHash: 'hash-2', storageTiers: 'L1' })
        expect([response.status, readError(response).existing]).toEqual([
            409,
            { assetId: 2, originalName: 'photo.png', folderId: 'compare-folder-photos' },
        ])
        expect((await openObject(prepared.s3Key)).status).toBe(404)
    })

    test('서버로 바로 올려도 알린다', async () => {
        const upload = async () => {
            const boundary = 'test-boundary'
            const body = `--${boundary}\r\nContent-Disposition: form-data; name="file"; filename="a.txt"\r\nContent-Type: text/plain\r\n\r\ncontent\r\n--${boundary}--\r\n`
            const headers = { 'content-type': `multipart/form-data; boundary=${boundary}` }
            return getHub().request(ASSETS, { method: 'POST', actor: 'user', headers, body })
        }
        const first = await upload()
        expect(first.status).toBe(200)
        const second = await upload()
        const existing = { assetId: readData<{ id: number }>(first).id, originalName: 'a.txt', folderId: null }
        expect([second.status, readError(second).existing]).toEqual([409, existing])
    })

    test('같은 파일을 동시에 준비해도 하나만 남는다', async () => {
        const answers = await Promise.all(Array.from({ length: 8 }, () => prepare(getHub(), { fileHash: 'at once' })))
        const statuses = new Set(answers.map(({ status }) => status))
        expect([...statuses].filter((status) => ![200, 409].includes(status))).toEqual([])
        expect(statuses.has(200)).toBe(true)
        // Another request may already have replaced the file that was in the way, which cannot be named then.
        expect(new Set(answers.filter(({ status }) => status === 409).map((answer) => readError(answer).code)).size).toBeLessThanOrEqual(1)
        const rows: unknown[] = await getHub().sql`SELECT id FROM cloud_assets WHERE file_hash = 'at once'`
        expect(rows.length).toBe(1)
    })

    test('끝내는 요청이 겹치면 한 번만 끝난다', async () => {
        const prepared = readData<Prepared>(await prepare(getHub(), { fileHash: 'twice' }))
        await storeObject(prepared.s3Key, 'content')
        const finish = async () => report(getHub(), prepared, 'complete', { fileHash: 'twice', storageTiers: 'L1' })
        const answers = await Promise.all([finish(), finish(), finish()])
        expect(answers.filter(({ status }) => status === 200).length).toBe(1)
        expect(await readFile(getHub(), prepared.assetId)).toMatchObject({ upload_status: 'ready', storage_tiers: 'L1' })
        expect((await openObject(prepared.s3Key)).status).toBe(200)
    })
})

describe('Google Drive 의 연결에 따른 상한', () => {
    describe('연결했을 때', () => {
        const getHub = useHub()

        test('환경변수가 없으면 10GiB 다', async () => {
            expect((await readQuota(getHub())).limits.maxFileBytes).toBe(10 * 1024 * MEGABYTE)
        })
    })

    describe('연결하지 않았을 때', () => {
        const getHub = useHub()

        test('100MB 로 낮춘다', async () => {
            await getHub().sql`UPDATE account SET refresh_token = NULL WHERE provider_id = 'google'`
            await setQuota(getHub(), 1000 * MEGABYTE)
            expect((await readQuota(getHub())).limits.maxFileBytes).toBe(100 * MEGABYTE)
            expect((await prepare(getHub(), { sizeBytes: 100 * MEGABYTE })).status).toBe(200)
            const large = await prepare(getHub(), { sizeBytes: 100 * MEGABYTE + 1, fileHash: 'large' })
            expect([large.status, readError(large).code]).toEqual([413, 'DRIVE_FILE_TOO_LARGE'])
        })
    })
})
