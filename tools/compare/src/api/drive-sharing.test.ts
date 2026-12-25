import { describe, expect, test } from 'bun:test'
import {
    GOOGLE_DRIVE,
    OWNER,
    PUBLIC_STORAGE,
    STORAGE_URL,
    UPLOAD_SERVER,
    addFile,
    addFolder,
    change,
    files,
    folders,
    listIds,
    listObjects,
    makeOld,
    open,
    openObject,
    prepare,
    readData,
    readError,
    readFile,
    readOutcome,
    readParent,
    report,
    setQuota,
    share,
    storeObject,
    uploadDirectly,
    type Item,
    type Prepared,
} from './drive'
import { useHub } from './server'
import type { UpstreamFixture } from '../types'
import { CONSOLE_ORIGIN } from './request'

const ASSETS = '/api/drive/assets'
const MONTH_MINUTES = 31 * 24 * 60
const LARGEST_COPY = 100 * 1024 * 1024
const MOVES = 'storage_lifecycle_logs'
/** Shorter than the hub waits before it tries again. */
const HICCUP_MS = 100

describe('공개 링크', () => {
    const getHub = useHub({ upstream: GOOGLE_DRIVE, environment: PUBLIC_STORAGE })

    test.each(['a#b.txt', '한글 이름.txt', 'a b?c=1&d.txt', '100%.txt', "it's (1).txt"])('"%s" 의 주소가 열린다', async (name) => {
        const [last = 0] = (await listIds(getHub())).slice(-1)
        const id = Math.max(last, 699) + 1
        await storeObject(await addFile(getHub(), { id, name }), `content of ${name}`)
        const before = readData<Item>(await getHub().request(`${ASSETS}/${id}`, { actor: 'user' }))
        expect([before.isPublic, before.publicUrl]).toEqual([false, null])
        const { publicUrl } = readData<Item>(await share(getHub(), id, true))
        expect(await open(publicUrl ?? '')).toMatchObject({ status: 200, text: `content of ${name}` })
        const detail = readData<Item & { url: string }>(await getHub().request(`${ASSETS}/${id}`, { actor: 'user' }))
        expect([detail.publicUrl, detail.url]).toEqual([publicUrl, publicUrl ?? ''])
    })

    test('Google Drive 에만 있는 파일은 복사한 뒤에 공개한다', async () => {
        const key = await addFile(getHub(), { id: 720, tiers: 'L3', googleId: 'gd-720', mimeType: 'text/plain' })
        const { publicUrl, storageTiers } = readData<Item>(await share(getHub(), 720, true))
        expect([publicUrl, storageTiers]).toEqual([`${STORAGE_URL}/${key}`, 'L1,L3'])
        expect(await open(publicUrl ?? '')).toMatchObject({ status: 200, text: 'google content', contentType: 'text/plain' })
        const moves: unknown[] = await getHub().sql.unsafe(`SELECT action, from_tier, to_tier, reason FROM ${MOVES} WHERE asset_id = 720`)
        expect(moves).toEqual([{ action: 'promote_l1', from_tier: 'L3', to_tier: 'L1,L3', reason: '공개 전환' }])
    })

    test('복사는 100MB 까지다', async () => {
        await addFile(getHub(), { id: 721, tiers: 'L3', googleId: 'gd-721', size: LARGEST_COPY })
        await addFile(getHub(), { id: 722, tiers: 'L3', googleId: 'gd-722', size: LARGEST_COPY + 1 })
        expect((await share(getHub(), 721, true)).status).toBe(200)
        const before = await getHub().readTables()
        const refused = await share(getHub(), 722, true)
        expect([refused.status, readError(refused).code]).toEqual([413, 'DRIVE_FILE_TOO_LARGE'])
        expect(await getHub().readTables()).toEqual(before)
        await addFile(getHub(), { id: 723, size: LARGEST_COPY + 1 })
        expect((await share(getHub(), 723, true)).status).toBe(200)
    })

    test('이미 공개인 파일은 다시 복사하지 않아 이름을 바꿀 수 있고, 껐다 켜면 주소가 생긴다', async () => {
        await addFile(getHub(), { id: 724, tiers: 'L3', googleId: 'gd-724', size: LARGEST_COPY + 1, isPublic: true })
        await addFile(getHub(), { id: 725, tiers: 'L3', googleId: 'gd-725', isPublic: true })
        getHub().takeUpstreamRequests()
        for (const id of [724, 725]) {
            const json = { originalName: '새 이름', isPublic: true }
            const renamed = await getHub().request(`${ASSETS}/${id}`, { method: 'PATCH', actor: 'user', json })
            expect(readData<Item>(renamed)).toMatchObject({ originalName: '새 이름', isPublic: true, publicUrl: null })
        }
        expect(getHub().takeUpstreamRequests()).toEqual([])
        expect((await share(getHub(), 725, false)).status).toBe(200)
        const { publicUrl } = readData<Item>(await share(getHub(), 725, true))
        expect((await open(publicUrl ?? '')).text).toBe('google content')
    })

    test('저장된 곳이 없는 파일은 주소 없이 공개만 된다', async () => {
        const { isPublic, publicUrl } = readData<Item>(await share(getHub(), 5, true))
        expect([isPublic, publicUrl]).toEqual([true, null])
        expect((await share(getHub(), 5, false)).status).toBe(200)
    })

    test('비공개로 바꾸면 예전 주소가 닫히고 파일은 남는다', async () => {
        const key = await addFile(getHub(), { id: 730, name: '사진 #1.txt', mimeType: 'text/plain', isPublic: true })
        await storeObject(key, 'secret', 'text/plain')
        const { publicUrl } = readData<Item>(await getHub().request(`${ASSETS}/730`, { actor: 'user' }))
        expect((await open(publicUrl ?? '')).status).toBe(200)
        const hidden = readData<Item>(await share(getHub(), 730, false))
        expect([hidden.isPublic, hidden.publicUrl]).toEqual([false, null])
        expect((await open(publicUrl ?? '')).status).toBe(404)
        const { s3_key: moved } = await readFile(getHub(), 730)
        expect(moved).not.toBe(key)
        expect(moved).toMatch(new RegExp(`^users/${OWNER}/[0-9a-f-]{36}/사진 #1.txt$`))
        expect(await openObject(moved)).toMatchObject({ status: 200, text: 'secret', contentType: 'text/plain' })
        const reopened = readData<Item>(await share(getHub(), 730, true))
        expect(await open(reopened.publicUrl ?? '')).toMatchObject({ status: 200, text: 'secret' })
        expect(reopened.publicUrl).not.toBe(publicUrl)
    })

    test('저장소에서 내려간 공개 파일도 주소를 바꾼다', async () => {
        const key = await addFile(getHub(), { id: 731, tiers: 'L3', googleId: 'gd-731', isPublic: true })
        getHub().takeUpstreamRequests()
        expect((await share(getHub(), 731, false)).status).toBe(200)
        expect(getHub().takeUpstreamRequests()).toEqual([])
        expect((await readFile(getHub(), 731)).s3_key).not.toBe(key)
    })

    test('저장소에서 사라진 파일도 비공개로 바꿀 수 있다', async () => {
        await addFile(getHub(), { id: 732, isPublic: true })
        expect((await share(getHub(), 732, false)).status).toBe(200)
        expect((await readFile(getHub(), 732)).storage_tiers).toBe('L1')
    })

    test('저장소에서 사라졌어도 Google Drive 에 있으면 껐다 켤 때 다시 복사한다', async () => {
        await addFile(getHub(), { id: 736, tiers: 'L1,L3', googleId: 'gd-736', isPublic: true })
        expect(readData<Item>(await share(getHub(), 736, false)).storageTiers).toBe('L3')
        const { publicUrl, storageTiers } = readData<Item>(await share(getHub(), 736, true))
        expect([storageTiers, (await open(publicUrl ?? '')).text]).toEqual(['L1,L3', 'google content'])
    })

    test('올리는 중인 파일은 저장될 자리를 바꾸지 않는다', async () => {
        const key = await addFile(getHub(), { id: 733, status: 'uploading', token: 'token-733', tiers: '', isPublic: true })
        expect((await share(getHub(), 733, false)).status).toBe(200)
        expect(await readFile(getHub(), 733)).toMatchObject({ s3_key: key, is_public: 0 })
    })

    test('이미 비공개인 파일은 옮기지 않는다', async () => {
        const key = await addFile(getHub(), { id: 734 })
        getHub().takeUpstreamRequests()
        expect((await share(getHub(), 734, false)).status).toBe(200)
        expect([(await readFile(getHub(), 734)).s3_key, getHub().takeUpstreamRequests()]).toEqual([key, []])
    })

    test('동시에 바꿔도 파일이 하나 남는다', async () => {
        const key = await addFile(getHub(), { id: 735, isPublic: true })
        await storeObject(key, 'content')
        getHub().takeUpstreamRequests()
        const answers = await Promise.all(Array.from({ length: 6 }, () => share(getHub(), 735, false)))
        expect(answers.map(({ status }) => status)).toEqual(answers.map(() => 200))
        const row = await readFile(getHub(), 735)
        expect([row.is_public, (await openObject(row.s3_key)).text, (await openObject(key)).status]).toEqual([0, 'content', 404])
        const copies = getHub()
            .takeUpstreamRequests()
            .flatMap((request) => /^PUT \/r2\/compare-bucket\/(\S+) copy:/.exec(request)?.[1] ?? [])
            .filter((copy) => copy !== row.s3_key)
        for (const copy of copies) expect([copy, (await openObject(copy)).status]).toEqual([copy, 404])
    })

    test('공개한 파일은 오래돼도 저장소에 남는다', async () => {
        const [kept, evicted] = [
            { id: 740, isPublic: true },
            { id: 741, isPublic: false },
        ].map((file) => ({ ...file, tiers: 'L1,L3', googleId: `gd-${file.id}`, minutesAgo: MONTH_MINUTES }))
        for (const file of [kept, evicted]) if (file) await storeObject(await addFile(getHub(), file), 'content')
        await getHub().request('/api/drive/lifecycle/evict-r2', { method: 'POST', headers: UPLOAD_SERVER })
        const [open, closed] = [await readFile(getHub(), 740), await readFile(getHub(), 741)]
        expect([open.storage_tiers, closed.storage_tiers]).toEqual(['L1,L3', 'L3'])
        expect((await openObject(open.s3_key)).status).toBe(200)
    })
})

describe('스크립트가 들 수 있는 파일', () => {
    const upstream: UpstreamFixture[] = [{ match: /^HEAD \/r2\/compare-bucket\/hidden/, status: 500, body: '' }, ...GOOGLE_DRIVE]
    const getHub = useHub({ upstream, environment: PUBLIC_STORAGE })
    const SCRIPT = '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>'
    const publish = async (id: number) => {
        const { publicUrl } = readData<Item>(await share(getHub(), id, true))
        return open(publicUrl ?? '')
    }

    test.each([
        ['image/svg+xml', 'attachment'],
        ['application/xhtml+xml', 'attachment'],
        ['text/xml; charset=utf-8', 'attachment'],
        ['text/plain; a, text/html', 'attachment'],
        ['unknown/unknown', 'attachment'],
        ['image/png', null],
        ['text/plain', null],
        ['application/pdf', null],
    ])('%s 를 올려서 공개하면 저장만 되는지 확인한다', async (mimeType, disposition) => {
        const answer = await prepare(getHub(), { originalName: 'a.bin', mimeType, fileHash: mimeType, sizeBytes: SCRIPT.length })
        const prepared = readData<Prepared>(answer)
        await storeObject(prepared.s3Key, SCRIPT, mimeType)
        expect((await report(getHub(), prepared, 'complete', { fileHash: mimeType, storageTiers: 'L1' })).status).toBe(200)
        // Whoever has uploaded a file knows its key, so it must not even open before it is public.
        expect((await openObject(prepared.s3Key)).disposition).toBe(disposition)
        expect(await publish(prepared.assetId)).toEqual({ status: 200, text: SCRIPT, contentType: mimeType, disposition })
    })

    test.each([
        ['image/png', 'text/html', null],
        ['text/plain', 'image/svg+xml', null],
        ['application/octet-stream', 'application/xhtml+xml', null],
        ['image/svg+xml', 'text/html', 'attachment'],
    ])('%s 라고 하고 %s 로 저장한 파일은 처음 말한 형식으로 열린다', async (mimeType, storedType, disposition) => {
        const fileHash = `${mimeType} ${storedType}`
        const expected = { status: 200, text: SCRIPT, contentType: mimeType, disposition }
        const prepared = readData<Prepared>(await prepare(getHub(), { originalName: 'a.bin', mimeType, fileHash, sizeBytes: SCRIPT.length }))
        await storeObject(prepared.s3Key, SCRIPT, storedType)
        expect((await report(getHub(), prepared, 'complete', { fileHash, storageTiers: 'L1' })).status).toBe(200)
        expect(await openObject(prepared.s3Key)).toEqual(expected)

        // Files from before this was looked at.
        const [last = 0] = (await listIds(getHub())).slice(-1)
        const [closed, opened] = [last + 1, last + 2]
        await storeObject(await addFile(getHub(), { id: closed, mimeType }), SCRIPT, storedType)
        await storeObject(await addFile(getHub(), { id: opened, mimeType, isPublic: true }), SCRIPT, storedType)
        expect(await publish(closed)).toEqual(expected)
        expect((await share(getHub(), opened, false)).status).toBe(200)
        expect(await openObject((await readFile(getHub(), opened)).s3_key)).toEqual(expected)
    })

    test('형식이 맞게 저장된 파일은 다시 복사하지 않는다', async () => {
        const mimeType = 'text/plain'
        await setQuota(getHub(), 1_000_000)
        const prepared = readData<Prepared>(await prepare(getHub(), { originalName: 'a.txt', mimeType, fileHash: 'plain' }))
        await storeObject(prepared.s3Key, 'content', mimeType)
        getHub().takeUpstreamRequests()
        expect((await report(getHub(), prepared, 'complete', { fileHash: 'plain', storageTiers: 'L1' })).status).toBe(200)
        expect((await share(getHub(), prepared.assetId, true)).status).toBe(200)
        expect(
            new Set(
                getHub()
                    .takeUpstreamRequests()
                    .map((request) => request.split(' ')[0]),
            ),
        ).toEqual(new Set(['HEAD']))
    })

    test('전에 올린 파일, 옮긴 파일, 직접 올린 파일도 저장만 된다', async () => {
        const mimeType = 'image/svg+xml'
        await storeObject(await addFile(getHub(), { id: 750, name: '그림 #1.svg', mimeType }), SCRIPT, mimeType)
        await addFile(getHub(), { id: 751, mimeType, tiers: 'L3', googleId: 'gd-751' })
        expect(await publish(750)).toMatchObject({ status: 200, text: SCRIPT, contentType: mimeType, disposition: 'attachment' })
        expect(await publish(751)).toMatchObject({ status: 200, text: 'google content', contentType: mimeType, disposition: 'attachment' })
        expect((await share(getHub(), 750, false)).status).toBe(200)
        expect(await openObject((await readFile(getHub(), 750)).s3_key)).toMatchObject({ text: SCRIPT, disposition: 'attachment' })

        const uploaded = await uploadDirectly(getHub(), new File(['<a/>'], 'a.xml', { type: 'text/xml' }))
        expect(await open(readData<{ url: string }>(uploaded).url)).toMatchObject({ status: 200, text: '<a/>', disposition: 'attachment' })
    })

    test('올리기 전에 공개해 둔 파일도 저장만 된다', async () => {
        const mimeType = 'image/svg+xml'
        const prepared = readData<Prepared>(await prepare(getHub(), { originalName: 'a.svg', mimeType, fileHash: 'early' }))
        expect((await share(getHub(), prepared.assetId, true)).status).toBe(200)
        await storeObject(prepared.s3Key, SCRIPT, mimeType)
        await report(getHub(), prepared, 'complete', { fileHash: 'early', storageTiers: 'L1' })
        const { publicUrl } = readData<Item>(await getHub().request(`${ASSETS}/${prepared.assetId}`, { actor: 'user' }))
        expect(await open(publicUrl ?? '')).toMatchObject({ status: 200, disposition: 'attachment' })
    })

    test('저장만 되게 하지 못하면 공개하지 않는다', async () => {
        const mimeType = 'image/svg+xml'
        await addFile(getHub(), { id: 755, key: 'hidden/755', mimeType })
        await storeObject(await addFile(getHub(), { id: 756, key: 'fails/756', mimeType }), SCRIPT, mimeType)
        const before = await getHub().readTables()
        upstream.unshift({ match: /^PUT \/r2\/compare-bucket\/fails/, status: 500, body: '' })
        for (const id of [755, 756]) expect([id, (await share(getHub(), id, true)).status]).toEqual([id, 500])
        upstream.shift()
        expect(await getHub().readTables()).toEqual(before)
    })
})

describe('저장소가 실패할 때', () => {
    const upstream: UpstreamFixture[] = [
        { match: /^DELETE \/r2\/compare-bucket\/lost/, status: 500, body: '', isCarriedOut: true },
        { match: /^PUT \/r2\/compare-bucket\/users\/compare-user-normal\/[0-9a-f-]+\/copy-fails/, status: 500, body: '' },
        {
            match: /^PUT \/r2\/compare-bucket\/users\/compare-user-normal\/[0-9a-f-]+\/copy-breaks/,
            body: '<?xml version="1.0"?><Error><Code>InternalError</Code></Error>',
        },
        { match: /^DELETE \/r2\/compare-bucket\/kept/, status: 500, body: '' },
        { match: /^PUT \/r2\/compare-bucket\/full/, status: 507, body: '' },
        ...GOOGLE_DRIVE,
    ]
    const getHub = useHub({ upstream, environment: PUBLIC_STORAGE })

    test.each([
        ['복사가 거절되면', 'old/copy-fails.txt'],
        ['복사가 도중에 실패하면', 'old/copy-breaks.txt'],
        ['옛 파일이 지워지지 않으면', 'kept/delete-fails.txt'],
    ])('%s 공개된 채로 옛 주소를 유지한다', async (_, key) => {
        const [last = 0] = (await listIds(getHub())).slice(-1)
        const id = Math.max(last, 799) + 1
        await addFile(getHub(), { id, key, isPublic: true })
        await storeObject(key, 'content')
        const before = await getHub().readTables()
        getHub().takeUpstreamRequests()
        const response = await share(getHub(), id, false)
        expect([response.status, readError(response).code]).toEqual([500, 'INTERNAL_ERROR'])
        expect(await getHub().readTables()).toEqual(before)
        expect((await openObject(key)).text).toBe('content')
        const [copy = ''] = getHub()
            .takeUpstreamRequests()
            .flatMap((request) => /^PUT \/r2\/compare-bucket\/(\S+) copy:/.exec(request)?.[1] ?? [])
        expect((await openObject(copy)).status).toBe(404)
    })

    test('저장소가 멈춘 동안 비공개로 바꾸지 못하면 다시 할 수 있다', async () => {
        const key = await addFile(getHub(), { id: 810, key: 'outage/810.txt', isPublic: true })
        await storeObject(key, 'secret')
        await addFile(getHub(), { id: 815, key: 'outage/815.txt', tiers: 'L1,L3', googleId: 'gd-815', isPublic: true })
        const outage: UpstreamFixture = { match: /^(?:DELETE|GET) \/r2\/compare-bucket\/outage/, status: 503, body: '' }
        upstream.unshift(outage)
        const before = await getHub().readTables()
        const answers = [await share(getHub(), 810, false), await share(getHub(), 815, false)]
        upstream.shift()
        for (const refused of answers) expect([refused.status, readError(refused).code]).toEqual([500, 'INTERNAL_ERROR'])
        // The old file may be gone as well, so the copy stays.
        expect(await getHub().readTables()).toEqual(before)
        const [copy = ''] = (await listObjects(`users/${OWNER}/`)).filter((stored) => stored.endsWith('/810.txt'))
        expect((await openObject(copy)).text).toBe('secret')

        expect((await share(getHub(), 810, false)).status).toBe(200)
        expect((await openObject(key)).status).toBe(404)
        const { s3_key: moved, is_public: isPublic } = await readFile(getHub(), 810)
        expect([isPublic, (await openObject(moved)).text]).toEqual([0, 'secret'])
    })

    test('저장소가 잠깐 실패하면 다시 지운다', async () => {
        const key = await addFile(getHub(), { id: 814, key: 'outage/814.txt', isPublic: true })
        await storeObject(key, 'secret')
        upstream.unshift({ match: /^DELETE \/r2\/compare-bucket\/outage/, status: 503, body: '' })
        const sharing = share(getHub(), 814, false)
        await Bun.sleep(HICCUP_MS)
        upstream.shift()
        expect((await sharing).status).toBe(200)
        expect((await openObject(key)).status).toBe(404)
        expect((await openObject((await readFile(getHub(), 814)).s3_key)).text).toBe('secret')
    })

    test('지웠다는 답을 잃어도 파일은 남는다', async () => {
        const key = await addFile(getHub(), { id: 811, key: 'lost/811.txt', isPublic: true })
        await storeObject(key, 'secret')
        expect((await share(getHub(), 811, false)).status).toBe(200)
        const { s3_key: moved, is_public: isPublic } = await readFile(getHub(), 811)
        expect([isPublic, moved === key, (await openObject(key)).status, (await openObject(moved)).text]).toEqual([0, false, 404, 'secret'])
    })

    test('내리지 못한 파일은 그대로 두고 다음에 내린다', async () => {
        const file = { tiers: 'L1,L3', minutesAgo: MONTH_MINUTES }
        const kept = await addFile(getHub(), { ...file, id: 812, key: 'kept/812', googleId: 'gd-812' })
        const lost = await addFile(getHub(), { ...file, id: 813, key: 'lost/813', googleId: 'gd-813' })
        for (const key of [kept, lost]) await storeObject(key, 'content')
        const before = await readFile(getHub(), 812)
        const evicted = await getHub().request('/api/drive/lifecycle/evict-r2', { method: 'POST', headers: UPLOAD_SERVER })
        expect(readData<unknown>(evicted)).toEqual({ evicted: 1 })
        expect(await readFile(getHub(), 812)).toEqual(before)
        expect((await readFile(getHub(), 813)).storage_tiers).toBe('L3')
        const moves: unknown[] = await getHub().sql.unsafe(`SELECT asset_id FROM ${MOVES} WHERE action = 'evict_l1'`)
        expect(moves).toEqual([{ asset_id: 813 }])
    })

    test('내렸는지 알 수 없는 파일은 Google Drive 에 있는 것으로 보고, 공개하면 주소가 열린다', async () => {
        const file = { id: 816, key: 'outage/816.txt', tiers: 'L1,L3', googleId: 'gd-816', minutesAgo: MONTH_MINUTES }
        const key = await addFile(getHub(), file)
        await storeObject(key, 'content')
        upstream.unshift(
            { match: /^DELETE \/r2\/compare-bucket\/outage/, status: 503, body: '', isCarriedOut: true },
            { match: /^GET \/r2\/compare-bucket\/outage/, status: 503, body: '' },
        )
        const evicted = await getHub().request('/api/drive/lifecycle/evict-r2', { method: 'POST', headers: UPLOAD_SERVER })
        upstream.splice(0, 2)
        expect(readData<unknown>(evicted)).toEqual({ evicted: 1 })
        const row = await readFile(getHub(), 816)
        expect([row.storage_tiers, row.s3_key === key]).toEqual(['L3', false])
        const { publicUrl } = readData<Item>(await share(getHub(), 816, true))
        expect(await open(publicUrl ?? '')).toMatchObject({ status: 200, text: 'google content' })
    })

    test('끝낼 때 형식을 바꾸지 못하면 모두 지우고, 같은 파일을 바로 다시 올릴 수 있다', async () => {
        const deletion = 'DELETE /www.googleapis.com/drive/v3/files/gd-refused?supportsAllDrives=true'
        const complete = { storageTiers: 'L1,L3', gdriveFileId: 'gd-refused' }
        const begin = async (fileHash: string) => {
            const changes = { originalName: 'refused.svg', mimeType: 'image/svg+xml', fileHash }
            const prepared = readData<Prepared>(await prepare(getHub(), changes))
            await storeObject(prepared.s3Key, '<svg/>', 'image/svg+xml')
            return prepared
        }
        const finishDuring = async (prepared: Prepared, methods: string) => {
            upstream.unshift({ match: new RegExp(`^(?:${methods}) /r2/compare-bucket/users/.*/refused.svg`), status: 503, body: '' })
            getHub().takeUpstreamRequests()
            const answer = await report(getHub(), prepared, 'complete', complete)
            upstream.shift()
            expect([answer.status, readError(answer).code]).toEqual([500, 'INTERNAL_ERROR'])
            expect(getHub().takeUpstreamRequests()).toContain(deletion)
            expect(await readFile(getHub(), prepared.assetId)).toMatchObject({ upload_status: 'failed', upload_token: null, storage_tiers: '' })
        }
        const first = await begin('refused')
        await finishDuring(first, 'PUT')
        expect((await openObject(first.s3Key)).status).toBe(404)

        const second = await begin('refused')
        await finishDuring(second, 'PUT|DELETE')
        expect((await openObject(second.s3Key)).status).toBe(200)
        await makeOld(getHub(), second.assetId)
        await getHub().request('/api/drive/lifecycle/clean-uploads', { method: 'POST', headers: UPLOAD_SERVER })
        expect(getHub().takeUpstreamRequests()).toContain(deletion)
        expect([(await openObject(second.s3Key)).status, (await listIds(getHub())).includes(second.assetId)]).toEqual([404, false])

        const third = await begin('refused')
        upstream.unshift({ match: /^PUT .*\/refused.svg/, status: 503, body: '' })
        const finishing = report(getHub(), third, 'complete', complete)
        await Bun.sleep(HICCUP_MS)
        upstream.shift()
        expect((await finishing).status).toBe(200)
        expect(await openObject(third.s3Key)).toMatchObject({ status: 200, disposition: 'attachment' })
    })

    test('Google Drive 에서 복사하지 못하면 비공개로 남는다', async () => {
        await addFile(getHub(), { id: 820, tiers: 'L3', googleId: 'missing' })
        await addFile(getHub(), { id: 821, tiers: 'L3', googleId: 'gd-821', key: 'full/821' })
        const before = await getHub().readTables()
        const answers = [await share(getHub(), 820, true), await share(getHub(), 821, true)]
        expect(answers.map((answer) => [answer.status, readError(answer).code])).toEqual([
            [502, 'DRIVE_L3_DOWNLOAD_FAILED'],
            [500, 'INTERNAL_ERROR'],
        ])
        expect(await getHub().readTables()).toEqual(before)
        const outcome = await readOutcome(getHub(), 'visibility', { assetIds: [1, 820, 821], isPublic: true })
        expect(outcome).toEqual({
            done: files(1),
            failed: [
                { kind: 'asset', id: 820, code: 'DRIVE_L3_DOWNLOAD_FAILED' },
                { kind: 'asset', id: 821, code: 'INTERNAL_ERROR' },
            ],
        })
    })

    test('폴더를 다 지우지 못해도 지워진 항목은 성공으로 알린다', async () => {
        await addFolder(getHub(), 'partly')
        await addFolder(getHub(), 'inside', 'partly')
        await addFile(getHub(), { id: 700, key: 'kept/700', isPublic: true, folderId: 'partly' })
        await addFile(getHub(), { id: 701, folderId: 'partly' })
        await addFile(getHub(), { id: 702, folderId: 'inside' })
        const outcome = await readOutcome(getHub(), 'delete', { folderIds: ['partly', 'inside'], assetIds: [701, 702] })
        expect(outcome).toEqual({
            done: [...folders('inside'), ...files(701, 702)],
            failed: [{ kind: 'folder', id: 'partly', code: 'INTERNAL_ERROR' }],
        })
        expect((await listIds(getHub())).filter((id) => id >= 700 && id < 710)).toEqual([700])
    })

    test('지우지 못한 공개 파일은 기록을 남기고, 비공개 파일은 지운다', async () => {
        await getHub().sql`INSERT INTO drive_folders (id, user_id, name) VALUES ('stuck', ${OWNER}, '남는 폴더')`
        await addFile(getHub(), { id: 830, key: 'kept/830', isPublic: true, tiers: 'L1,L3', googleId: 'gd-830' })
        await addFile(getHub(), { id: 831, key: 'kept/831' })
        await addFile(getHub(), { id: 832, key: 'kept/832', isPublic: true, folderId: 'stuck' })
        await addFile(getHub(), { id: 833, folderId: 'stuck' })
        getHub().takeUpstreamRequests()
        const answers = await Promise.all(
            [`${ASSETS}/830`, `${ASSETS}/831`, '/api/drive/folders/stuck'].map((path) => getHub().request(path, { method: 'DELETE', actor: 'user' })),
        )
        expect(answers.map(({ status }) => status)).toEqual([500, 200, 500])
        expect((await listIds(getHub())).filter((id) => id >= 830 && id < 840)).toEqual([830, 832])
        // The file is still there, so its other copy has to be as well.
        expect(
            getHub()
                .takeUpstreamRequests()
                .filter((request) => request.includes('gd-830')),
        ).toEqual([])
        const outcome = await readOutcome(getHub(), 'delete', { assetIds: [830], folderIds: ['stuck'] })
        expect(outcome.failed).toEqual([
            { kind: 'folder', id: 'stuck', code: 'INTERNAL_ERROR' },
            { kind: 'asset', id: 830, code: 'INTERNAL_ERROR' },
        ])
    })
})

describe('저장소에 연결하지 못할 때', () => {
    const getHub = useHub({ environment: { R2_END_POINT: 'http://127.0.0.1:1/r2' } })

    test('기록에 서명한 주소와 저장소의 키를 남기지 않는다', async () => {
        expect((await share(getHub(), 2, false)).status).toBe(500)
        const read = async () => {
            const answer = await getHub().request('/api/logs?service=b-hub-drive', { actor: 'operator', origin: CONSOLE_ORIGIN })
            expect(answer.status).toBe(200)
            return answer.text.includes('object storage request failed') ? answer.text : undefined
        }
        expect(await getHub().waitFor(read)).not.toMatch(/X-Amz|photo\.png|127\.0\.0\.1:1\//)
    })
})

describe('여러 파일과 폴더 처리', () => {
    const getHub = useHub({ upstream: GOOGLE_DRIVE, environment: PUBLIC_STORAGE })

    test('개수와 빠진 값을 확인한다', async () => {
        const many = Array.from({ length: 101 }, (_, index) => index + 10_000)
        const before = await getHub().readTables()
        for (const [name, json, path, reason] of [
            ['delete', {}, 'assetIds', 'too_short'],
            ['delete', { assetIds: many }, 'assetIds', 'too_long'],
            ['delete', { assetIds: many.slice(1), folderIds: ['compare-folder-docs'] }, 'assetIds', 'too_long'],
            ['delete', { assetIds: ['1'] }, 'assetIds[0]', 'invalid_type'],
            ['move', { assetIds: [1] }, 'targetFolderId', 'required'],
            ['move', { targetFolderId: null }, 'assetIds', 'too_short'],
            ['visibility', { assetIds: [], isPublic: true }, 'assetIds', 'too_short'],
            ['visibility', { assetIds: many, isPublic: true }, 'assetIds', 'too_long'],
            ['visibility', { assetIds: [1] }, 'isPublic', 'required'],
        ] as const) {
            const response = await change(getHub(), name, json)
            const [field] = readError(response).fields ?? []
            expect([name, response.status, field?.path, field?.reason]).toEqual([name, 400, path, reason])
        }
        expect(await getHub().readTables()).toEqual(before)
        const hundred = await readOutcome(getHub(), 'delete', { assetIds: many.slice(1) })
        expect([hundred.done.length, hundred.failed.length]).toEqual([0, 100])
    })

    test('폴더와 그 안의 항목을 함께 골라 옮긴다', async () => {
        const outcome = await readOutcome(getHub(), 'move', {
            assetIds: [1, 6, 1, 999],
            folderIds: ['compare-folder-work', 'compare-folder-admin'],
            targetFolderId: 'compare-folder-photos',
        })
        expect(outcome).toEqual({
            done: [...files(1), ...folders('compare-folder-work')],
            failed: [
                { kind: 'asset', id: 6, code: 'DRIVE_ASSET_NOT_FOUND' },
                { kind: 'asset', id: 999, code: 'DRIVE_ASSET_NOT_FOUND' },
                { kind: 'folder', id: 'compare-folder-admin', code: 'DRIVE_FOLDER_NOT_FOUND' },
            ],
        })
        expect([(await readFile(getHub(), 1)).folder_id, await readParent(getHub(), 'compare-folder-work')]).toEqual([
            'compare-folder-photos',
            'compare-folder-photos',
        ])
        expect(await readOutcome(getHub(), 'move', { assetIds: [1], targetFolderId: null })).toEqual({ done: files(1), failed: [] })
        expect((await readFile(getHub(), 1)).folder_id).toBeNull()
    })

    test('옮길 폴더가 없거나 남의 것이면 아무것도 옮기지 않는다', async () => {
        const before = await getHub().readTables()
        for (const targetFolderId of ['nothing', 'compare-folder-admin', '']) {
            const response = await change(getHub(), 'move', { assetIds: [1], folderIds: ['compare-folder-docs'], targetFolderId })
            expect([response.status, readError(response).code]).toEqual([404, 'DRIVE_FOLDER_NOT_FOUND'])
        }
        expect(await getHub().readTables()).toEqual(before)
    })

    test('자기 하위로 옮기는 폴더와 이름이 겹치는 폴더만 실패한다', async () => {
        await addFolder(getHub(), 'top')
        await addFolder(getHub(), 'middle', 'top')
        await addFolder(getHub(), 'target', 'middle')
        await addFolder(getHub(), 'twin-1', 'compare-folder-docs', '쌍둥이')
        await addFolder(getHub(), 'twin-2', 'compare-folder-photos', '쌍둥이')
        const outcome = await readOutcome(getHub(), 'move', { folderIds: ['top', 'target', 'twin-1', 'twin-2'], targetFolderId: 'target' })
        expect(outcome).toEqual({
            done: folders('twin-1'),
            failed: [
                { kind: 'folder', id: 'top', code: 'DRIVE_FOLDER_CIRCULAR_REF' },
                { kind: 'folder', id: 'target', code: 'DRIVE_FOLDER_CIRCULAR_REF' },
                { kind: 'folder', id: 'twin-2', code: 'DRIVE_FOLDER_NAME_DUPLICATE' },
            ],
        })
        expect([await readParent(getHub(), 'top'), await readParent(getHub(), 'twin-2')]).toEqual([null, 'compare-folder-photos'])
    })

    test('함께 고른 폴더 안의 항목은 그 폴더에 남아 함께 옮겨진다', async () => {
        await addFolder(getHub(), 'goal')
        await addFolder(getHub(), 'q')
        await addFolder(getHub(), 'd', 'q')
        await addFolder(getHub(), 'p', null, '사진')
        await addFolder(getHub(), 'c', 'p', '사진')
        await addFile(getHub(), { id: 710, folderId: 'd' })
        await addFile(getHub(), { id: 711, folderId: 'p' })
        await addFile(getHub(), { id: 712 })
        const selected = { folderIds: ['c', 'p', 'd', 'q'], assetIds: [710, 711, 712], targetFolderId: 'goal' }
        const everything = { done: [...files(710, 711, 712), ...folders('c', 'p', 'd', 'q')], failed: [] }
        expect(await readOutcome(getHub(), 'move', selected)).toEqual(everything)
        const parents = await Promise.all(['q', 'd', 'p', 'c'].map((id) => readParent(getHub(), id)))
        expect(parents).toEqual(['goal', 'q', 'goal', 'p'])
        const homes = await Promise.all([710, 711, 712].map(async (id) => (await readFile(getHub(), id)).folder_id))
        expect(homes).toEqual(['d', 'p', 'goal'])
    })

    test('옮기지 못한 폴더 안의 항목도 같은 이유로 실패한다', async () => {
        await addFolder(getHub(), 'taken', 'goal', '겹치는 이름')
        await addFolder(getHub(), 'refused', null, '겹치는 이름')
        await addFolder(getHub(), 'below', 'refused')
        await addFile(getHub(), { id: 713, folderId: 'below' })
        const outcome = await readOutcome(getHub(), 'move', { folderIds: ['below', 'refused'], assetIds: [713, 712], targetFolderId: 'goal' })
        expect(outcome).toEqual({
            done: files(712),
            failed: [
                { kind: 'asset', id: 713, code: 'DRIVE_FOLDER_NAME_DUPLICATE' },
                { kind: 'folder', id: 'below', code: 'DRIVE_FOLDER_NAME_DUPLICATE' },
                { kind: 'folder', id: 'refused', code: 'DRIVE_FOLDER_NAME_DUPLICATE' },
            ],
        })
        expect([await readParent(getHub(), 'below'), (await readFile(getHub(), 713)).folder_id]).toEqual(['refused', 'below'])
    })

    test('아무리 깊거나 번호를 다르게 적어도 자기 하위로 옮길 수 없다', async () => {
        const depth = 60
        for (let level = 0; level < depth; level += 1) await addFolder(getHub(), `deep-${level}`, level === 0 ? null : `deep-${level - 1}`)
        await addFolder(getHub(), 'case-a')
        await addFolder(getHub(), 'case-b', 'case-a')
        for (const [folderId, targetFolderId] of [
            ['deep-0', `deep-${depth - 1}`],
            ['CASE-A', 'case-a'],
            ['case-a', 'CASE-B'],
        ] as const) {
            const { failed } = await readOutcome(getHub(), 'move', { folderIds: [folderId], targetFolderId })
            expect(failed).toEqual([{ kind: 'folder', id: folderId, code: 'DRIVE_FOLDER_CIRCULAR_REF' }])
            const json = { parentId: targetFolderId }
            const refused = await getHub().request(`/api/drive/folders/${folderId}`, { method: 'PATCH', actor: 'user', json })
            expect([refused.status, readError(refused).code]).toEqual([400, 'DRIVE_FOLDER_CIRCULAR_REF'])
        }
        expect([await readParent(getHub(), 'deep-0'), await readParent(getHub(), 'case-a')]).toEqual([null, null])
        // The id is stored as the folder has it.
        expect((await readOutcome(getHub(), 'move', { folderIds: ['deep-0'], targetFolderId: 'CASE-B' })).failed).toEqual([])
        expect(await readParent(getHub(), 'deep-0')).toBe('case-b')
    })

    test('폴더와 그 하위 항목을 함께 골라 지운다', async () => {
        await addFolder(getHub(), 'outer')
        await addFolder(getHub(), 'inner', 'outer')
        const key = await addFile(getHub(), { id: 900, folderId: 'inner', tiers: 'L1,L3', googleId: 'gd-900' })
        await storeObject(key, 'content')
        await addFile(getHub(), { id: 901 })
        getHub().takeUpstreamRequests()
        const outcome = await readOutcome(getHub(), 'delete', {
            assetIds: [900, 901, 6, 900],
            folderIds: ['outer', 'inner', 'nothing', 'compare-folder-admin'],
        })
        expect(outcome).toEqual({
            done: [...folders('outer', 'inner'), ...files(900, 901)],
            failed: [
                { kind: 'folder', id: 'nothing', code: 'DRIVE_FOLDER_NOT_FOUND' },
                { kind: 'folder', id: 'compare-folder-admin', code: 'DRIVE_FOLDER_NOT_FOUND' },
                { kind: 'asset', id: 6, code: 'DRIVE_ASSET_NOT_FOUND' },
            ],
        })
        expect((await listIds(getHub())).filter((id) => id >= 900)).toEqual([])
        expect((await openObject(key)).status).toBe(404)
        expect(getHub().takeUpstreamRequests()).toContain('DELETE /www.googleapis.com/drive/v3/files/gd-900?supportsAllDrives=true')
        expect(await readOutcome(getHub(), 'delete', { folderIds: ['outer'] })).toMatchObject({ done: [] })
    })

    test('Google Drive 에만 있는 파일 여러 개를 공개하고 다시 닫는다', async () => {
        const ids = Array.from({ length: 30 }, (_, index) => 1000 + index)
        for (const id of ids) await addFile(getHub(), { id, tiers: 'L3', googleId: `gd-${id}` })
        const shared = await readOutcome(getHub(), 'visibility', { assetIds: [...ids, 6], isPublic: true })
        expect(shared).toEqual({ done: files(...ids), failed: [{ kind: 'asset', id: 6, code: 'DRIVE_ASSET_NOT_FOUND' }] })
        const keys = await Promise.all(ids.map(async (id) => (await readFile(getHub(), id)).s3_key))
        const read = async () => new Set((await Promise.all(keys.map(openObject))).map(({ status }) => status))
        expect(await read()).toEqual(new Set([200]))
        expect((await readOutcome(getHub(), 'visibility', { assetIds: ids, isPublic: false })).done).toEqual(files(...ids))
        expect(await read()).toEqual(new Set([404]))
        const rows = await Promise.all(ids.map((id) => readFile(getHub(), id)))
        expect(new Set((await Promise.all(rows.map((row) => openObject(row.s3_key)))).map(({ text }) => text))).toEqual(new Set(['google content']))
    })
})
