import { describe, expect, test } from 'bun:test'
import { createSessionCookie } from '../session'
import {
    GOOGLE_DRIVE,
    OWNER,
    PUBLIC_STORAGE,
    UPLOAD_SERVER,
    addFile,
    addFolder,
    files,
    folders,
    listIds,
    listObjects,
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
import type { ApiResponse } from './request'
import { useHub } from './server'

const ASSETS = '/api/drive/assets'
const FOLDERS = '/api/drive/folders'
const MONTH_MINUTES = 31 * 24 * 60
/** How long the storage takes for keys that begin with `slow`. Another request comes in between. */
const SLOW_MS = 600
const HEAD_START_MS = 150
const PAIRS = 10
/** How many files the hub works on at the same time. */
const CONCURRENT_FILES = 8

const getHub = useHub({
    upstream: [
        { match: /^DELETE .*files\/gd-slow/, body: '', delayMs: SLOW_MS },
        { match: /^DELETE \/r2\/compare-bucket\/slow/, body: '', delayMs: SLOW_MS, isCarriedOut: true },
        { match: /^PUT \/r2\/compare-bucket\/users\/compare-user-normal\/[0-9a-f-]+\/slow-copy/, body: '', delayMs: SLOW_MS, isCarriedOut: true },
        ...GOOGLE_DRIVE,
    ],
    environment: PUBLIC_STORAGE,
})

const remove = async (path: string) => getHub().request(path, { method: 'DELETE', actor: 'user' })
const patch = async (path: string, json: unknown) => getHub().request(path, { method: 'PATCH', actor: 'user', json })
const evict = async () => getHub().request('/api/drive/lifecycle/evict-r2', { method: 'POST', headers: UPLOAD_SERVER })

/** Sends a second request while the first one waits for the storage. */
const overtake = async (first: () => Promise<ApiResponse>, second: () => Promise<ApiResponse>) => {
    const running = first()
    await Bun.sleep(HEAD_START_MS)
    const answer = await second()
    return [await running, answer] as const
}

/** Sends a request and disconnects before the answer. */
const giveUp = async (path: string, method: string, json: unknown) => {
    const headers = { 'content-type': 'application/json', cookie: createSessionCookie('user') }
    const signal = AbortSignal.timeout(HEAD_START_MS)
    const request = fetch(`${getHub().baseUrl}${path}`, { method, headers, body: JSON.stringify(json), signal })
    expect(await request.then(String, ({ name }: Error) => name)).toBe('TimeoutError')
}

describe('지우는 동안 바뀐 파일', () => {
    test('공개해도 저장소에 남지 않는다', async () => {
        await addFile(getHub(), { id: 3001, tiers: 'L3', googleId: 'gd-slow1' })
        const [deleted, shared] = await overtake(
            () => remove(`${ASSETS}/3001`),
            () => share(getHub(), 3001, true),
        )
        expect([deleted.status, shared.status]).toEqual([200, 200])
        expect(await listIds(getHub())).not.toContain(3001)
        expect((await open(readData<Item>(shared).publicUrl ?? '')).status).toBe(404)
    })

    test('폴더와 함께 지울 때도 남지 않는다', async () => {
        await addFolder(getHub(), 'falling')
        await addFile(getHub(), { id: 3002, tiers: 'L3', googleId: 'gd-slow2', folderId: 'falling' })
        const [deleted, shared] = await overtake(
            () => remove(`${FOLDERS}/falling`),
            () => share(getHub(), 3002, true),
        )
        expect([deleted.status, shared.status]).toEqual([200, 200])
        expect(await listIds(getHub())).not.toContain(3002)
        expect((await open(readData<Item>(shared).publicUrl ?? '')).status).toBe(404)
    })

    test('비공개로 옮겨도 새 자리에 남지 않는다', async () => {
        const key = await addFile(getHub(), { id: 3003, key: 'slow/3003/hidden.txt', isPublic: true })
        await storeObject(key, 'secret')
        const [deleted] = await overtake(
            () => remove(`${ASSETS}/3003`),
            () => share(getHub(), 3003, false),
        )
        expect(deleted.status).toBe(200)
        expect(await listIds(getHub())).not.toContain(3003)
        expect((await openObject(key)).status).toBe(404)
        expect((await listObjects(`users/${OWNER}/`)).filter((stored) => stored.endsWith('/hidden.txt'))).toEqual([])
    })

    test('저장만 되게 바꾸는 중이어도 되살아나지 않는다', async () => {
        const mimeType = 'image/svg+xml'
        const file = { name: 'slow-copy.svg', mimeType }
        const stored = await addFile(getHub(), { ...file, id: 3005 })
        const uploaded = await addFile(getHub(), { ...file, id: 3006, status: 'uploading', tiers: '', token: 'token-3006' })
        for (const key of [stored, uploaded]) await storeObject(key, '<svg/>', mimeType)
        const upload = { assetId: 3006, uploadToken: 'token-3006', s3Key: uploaded, uploadStatus: '', uploadUrl: '' }
        const changes = [
            [3005, () => share(getHub(), 3005, true), 404],
            [3006, () => report(getHub(), upload, 'complete', { storageTiers: 'L1' }), 500],
        ] as const
        for (const [id, change, status] of changes) {
            const [changed, deleted] = await overtake(change, () => remove(`${ASSETS}/${id}`))
            expect([id, deleted.status, changed.status]).toEqual([id, 200, status])
        }
        for (const key of [stored, uploaded]) expect([key, (await openObject(key)).status]).toEqual([key, 404])
        expect(await listIds(getHub())).not.toContain(3006)
    })

    test('동시에 지우면 모두 성공한다', async () => {
        await addFile(getHub(), { id: 3004, tiers: 'L3', googleId: 'gd-slow4' })
        const answers = await Promise.all([1, 2, 3].map(() => remove(`${ASSETS}/3004`)))
        expect(answers.map(({ status }) => status)).toEqual([200, 200, 200])
    })
})

describe('저장소에서 내리는 동안 공개한 파일', () => {
    test('주소가 열린다', async () => {
        const file = { tiers: 'L1,L3', minutesAgo: MONTH_MINUTES }
        const quick = await addFile(getHub(), { ...file, id: 3010, googleId: 'gd-3010' })
        const slow = await addFile(getHub(), { ...file, id: 3011, googleId: 'gd-3011', key: 'slow/3011' })
        for (const key of [quick, slow]) await storeObject(key, 'content')
        const running = evict()
        await Bun.sleep(HEAD_START_MS)
        const shared = await Promise.all([3010, 3011].map((id) => share(getHub(), id, true)))
        expect(readData<unknown>(await running)).toEqual({ evicted: 2 })
        for (const answer of shared) expect(await open(readData<Item>(answer).publicUrl ?? '')).toMatchObject({ status: 200, text: 'google content' })
        for (const id of [3010, 3011]) expect(await readFile(getHub(), id)).toMatchObject({ is_public: 1, storage_tiers: 'L1,L3' })
        expect((await openObject(slow)).status).toBe(404)
    })
})

describe('저장소에서 내리는 동안 연 파일', () => {
    test('남아서 받은 주소가 열린다', async () => {
        const file = { tiers: 'L1,L3', minutesAgo: MONTH_MINUTES }
        // As many as are deleted at the same time, so that the next one has to wait.
        const slow = Array.from({ length: CONCURRENT_FILES }, (_, index) => 3100 + index)
        for (const id of slow) await addFile(getHub(), { ...file, id, googleId: `gd-${id}`, key: `slow/${id}` })
        const key = await addFile(getHub(), { ...file, id: 3110, googleId: 'gd-3110' })
        await storeObject(key, 'content')
        const running = evict()
        await Bun.sleep(HEAD_START_MS)
        const { url } = readData<{ url: string }>(await getHub().request(`${ASSETS}/3110/download-url`, { actor: 'user' }))
        expect(readData<unknown>(await running)).toEqual({ evicted: CONCURRENT_FILES })
        expect(await open(url)).toMatchObject({ status: 200, text: 'content' })
        expect(await readFile(getHub(), 3110)).toMatchObject({ s3_key: key, storage_tiers: 'L1,L3' })
    })
})

describe('지우는 폴더에서 꺼낸 항목', () => {
    test('다른 폴더에 남는다', async () => {
        await addFolder(getHub(), 'burning')
        await addFolder(getHub(), 'rescued', 'burning')
        await addFolder(getHub(), 'lost', 'burning')
        await addFolder(getHub(), 'safe')
        const slow = Array.from({ length: CONCURRENT_FILES }, (_, index) => 3200 + index)
        for (const id of slow) await addFile(getHub(), { id, key: `slow/${id}`, folderId: 'burning' })
        const saved = [
            { id: 3210, folderId: 'burning' },
            { id: 3211, folderId: 'rescued' },
        ]
        const keys = await Promise.all(saved.map((file) => addFile(getHub(), file)))
        for (const key of keys) await storeObject(key, 'content')
        await addFile(getHub(), { id: 3212, folderId: 'lost' })
        const running = readOutcome(getHub(), 'delete', { folderIds: ['burning'] })
        await Bun.sleep(HEAD_START_MS)
        const moved = await readOutcome(getHub(), 'move', { assetIds: [3210], folderIds: ['rescued'], targetFolderId: 'safe' })
        expect(moved).toEqual({ done: [...files(3210), ...folders('rescued')], failed: [] })
        expect(await running).toEqual({ done: folders('burning'), failed: [] })
        expect((await listIds(getHub())).filter((id) => id >= 3200 && id < 3300)).toEqual([3210, 3211])
        expect([(await readFile(getHub(), 3210)).folder_id, (await readFile(getHub(), 3211)).folder_id]).toEqual(['safe', 'rescued'])
        expect([await readParent(getHub(), 'rescued'), await readParent(getHub(), 'lost')]).toEqual(['safe', undefined])
        for (const key of keys) expect((await openObject(key)).text).toBe('content')
    })
})

describe('지우는 폴더로 옮긴 항목', () => {
    test('홈에 남는다', async () => {
        await addFolder(getHub(), 'dying')
        await addFolder(getHub(), 'late')
        await addFile(getHub(), { id: 3020, tiers: 'L3', googleId: 'gd-slow20', folderId: 'dying' })
        await addFile(getHub(), { id: 3021 })
        const running = remove(`${FOLDERS}/dying`)
        await Bun.sleep(HEAD_START_MS)
        const moved = await readOutcome(getHub(), 'move', { assetIds: [3021], folderIds: ['late'], targetFolderId: 'dying' })
        expect(moved).toEqual({ done: [...files(3021), ...folders('late')], failed: [] })
        expect((await running).status).toBe(200)
        expect([(await readFile(getHub(), 3021)).folder_id, await readParent(getHub(), 'late')]).toEqual([null, null])
        const top = readData<{ id: string }[]>(await getHub().request(FOLDERS, { actor: 'user' })).map(({ id }) => id)
        expect([top.includes('late'), top.includes('dying')]).toEqual([true, false])
    })

    test('폴더가 먼저 지워지면 옮기거나 올릴 수 없다', async () => {
        await addFolder(getHub(), 'vanishing')
        await addFolder(getHub(), 'vanished')
        const key = await addFile(getHub(), { id: 3022, name: 'slow-copy.svg', mimeType: 'image/svg+xml' })
        await storeObject(key, '<svg/>')
        const upload = async () => uploadDirectly(getHub(), new File(['content'], 'slow-copy.txt', { type: 'text/plain' }), 'vanished')
        const before = await listIds(getHub())
        const running = [patch(`${ASSETS}/3022`, { isPublic: true, folderId: 'vanishing' }), upload()]
        await Bun.sleep(HEAD_START_MS)
        for (const folder of ['vanishing', 'vanished']) expect((await remove(`${FOLDERS}/${folder}`)).status).toBe(200)
        for (const { status, json } of await Promise.all(running))
            expect([status, json]).toMatchObject([404, { error: { code: 'DRIVE_FOLDER_NOT_FOUND' } }])
        expect((await readFile(getHub(), 3022)).folder_id).toBeNull()
        expect(await listIds(getHub())).toEqual(before)
        expect((await listObjects(`users/${OWNER}/`)).filter((stored) => stored.endsWith('/slow-copy.txt'))).toEqual([])
    })

    test('언제 옮겨도 없는 폴더를 가리키지 않는다', async () => {
        const { sql } = getHub()
        await sql`UPDATE user SET storage_quota_bytes = 1000000 WHERE id = ${OWNER}`
        await addFile(getHub(), { id: 3030 })
        await addFile(getHub(), { id: 3031 })
        for (let round = 0; round < PAIRS; round += 1) {
            const target = `target-${round}`
            await addFolder(getHub(), target)
            await addFolder(getHub(), `guest-${round}`)
            await Promise.all([
                remove(`${FOLDERS}/${target}`),
                readOutcome(getHub(), 'move', { assetIds: [3030], targetFolderId: null }).then(() => patch(`${ASSETS}/3030`, { folderId: target })),
                patch(`${ASSETS}/3031`, { folderId: target }),
                patch(`${FOLDERS}/guest-${round}`, { parentId: target }),
                prepare(getHub(), { folderId: target, fileHash: target }),
                getHub().request(FOLDERS, { method: 'POST', actor: 'user', json: { name: target, parentId: target } }),
            ])
        }
        const lost: unknown[] = await sql`
            SELECT id FROM cloud_assets WHERE folder_id IS NOT NULL AND folder_id NOT IN (SELECT id FROM drive_folders)
            UNION ALL
            SELECT id FROM drive_folders WHERE parent_id IS NOT NULL AND parent_id NOT IN (SELECT id FROM (SELECT id FROM drive_folders) AS existing)`
        expect(lost).toEqual([])
    })
})

describe('동시에 바꾸는 폴더', () => {
    test('여러 폴더와 파일을 함께 지워도 서로 막지 않는다', async () => {
        for (let round = 0; round < PAIRS; round += 1) {
            const paths = Array.from({ length: 6 }, (_, index) => ({ id: 5000 + round * 20 + index, folder: `parallel-${round}-${index}` }))
            for (const { id, folder } of paths) {
                await addFolder(getHub(), folder)
                await addFile(getHub(), { id, folderId: folder })
                await addFile(getHub(), { id: id + 10 })
            }
            const deletions = paths.flatMap(({ id, folder }) => [`${FOLDERS}/${folder}`, `${ASSETS}/${id + 10}`])
            const answers = await Promise.all(deletions.map(remove))
            expect(answers.map(({ status }) => status)).toEqual(deletions.map(() => 200))
        }
        expect((await listIds(getHub())).filter((id) => id >= 5000)).toEqual([])
    })

    test('서로의 안으로 들어가지 않는다', async () => {
        for (let pair = 0; pair < PAIRS; pair += 1) {
            const [left, right] = [`left-${pair}`, `right-${pair}`]
            await addFolder(getHub(), left)
            await addFolder(getHub(), right)
            const answers = await Promise.all([patch(`${FOLDERS}/${left}`, { parentId: right }), patch(`${FOLDERS}/${right}`, { parentId: left })])
            expect(answers.map(({ status }) => status).toSorted()).toEqual([200, 400])
            expect([await readParent(getHub(), left), await readParent(getHub(), right)].filter((parent) => parent !== null).length).toBe(1)
        }
    })

    test('같은 이름은 하나만 만들어진다', async () => {
        const create = async () => getHub().request(FOLDERS, { method: 'POST', actor: 'user', json: { name: '같은 이름' } })
        const answers = await Promise.all(Array.from({ length: 6 }, create))
        expect(answers.map(({ status }) => status).toSorted()).toEqual([201, 409, 409, 409, 409, 409])
        await addFolder(getHub(), 'one')
        await addFolder(getHub(), 'two')
        const renamed = await Promise.all(['one', 'two'].map((id) => patch(`${FOLDERS}/${id}`, { name: '같은 새 이름' })))
        expect(renamed.map(({ status }) => status).toSorted()).toEqual([200, 409])
        expect(renamed.filter(({ status }) => status === 409).map((answer) => readError(answer).code)).toEqual(['DRIVE_FOLDER_NAME_DUPLICATE'])
    })
})

describe('동시에 올리는 파일', () => {
    test('서버로 바로 올려도 한도를 넘지 않는다', async () => {
        await getHub().sql`DELETE FROM cloud_assets WHERE user_id = ${OWNER}`
        await setQuota(getHub(), 1000)
        const names = Array.from({ length: 10 }, (_, index) => `slow-copy-${index}.txt`)
        const upload = async (name: string) => uploadDirectly(getHub(), new File([name.padEnd(400)], name, { type: 'text/plain' }))
        const answers = await Promise.all(names.map(upload))
        const refused = answers.filter(({ status }) => status !== 200)
        expect(refused.map((answer) => [answer.status, readError(answer).code])).toEqual(
            Array.from({ length: names.length - 2 }, () => [413, 'DRIVE_QUOTA_EXCEEDED']),
        )
        const [sum]: { used: string }[] = await getHub().sql`SELECT SUM(size_bytes) AS used FROM cloud_assets WHERE user_id = ${OWNER}`
        expect(Number(sum?.used)).toBe(800)
        expect((await listObjects(`users/${OWNER}/`)).filter((key) => /slow-copy-\d/.test(key)).length).toBe(2)
        await setQuota(getHub(), 1_000_000)
    })

    test('같은 업로드는 한 번만 시작한다', async () => {
        for (let round = 0; round < PAIRS; round += 1) {
            const prepared = readData<Prepared>(await prepare(getHub(), { fileHash: `once-${round}` }))
            const answers = await Promise.all([1, 2, 3].map(() => report(getHub(), prepared, 'status', { status: 'uploading' })))
            expect(answers.map(({ status }) => status).toSorted()).toEqual([200, 500, 500])
            const codes = answers.filter(({ status }) => status !== 200).map((answer) => readError(answer).code)
            expect(new Set(codes)).toEqual(new Set(['DRIVE_UPLOAD_EVENT_FAILED']))
        }
    })
})

describe('기다리지 않고 끊은 요청', () => {
    test('비공개로 바꾸는 일을 끝까지 한다', async () => {
        const key = await addFile(getHub(), { id: 4040, name: 'slow-copy.txt', isPublic: true })
        await storeObject(key, 'secret')
        await giveUp(`${ASSETS}/4040`, 'PATCH', { isPublic: false })
        expect((await openObject(key)).status).toBe(200)
        await getHub().waitFor(async () => ((await openObject(key)).status === 404 ? true : undefined))
        const { s3_key: moved, is_public: isPublic } = await readFile(getHub(), 4040)
        expect([isPublic, (await openObject(moved)).text]).toEqual([0, 'secret'])
    })

    test('여러 파일을 끝까지 비공개로 바꾼다', async () => {
        const ids = Array.from({ length: CONCURRENT_FILES + 2 }, (_, index) => 4100 + index)
        for (const id of ids) await storeObject(await addFile(getHub(), { id, key: `open/${id}/slow-copy.txt`, isPublic: true }), 'secret')
        await giveUp('/api/drive/items/visibility', 'POST', { assetIds: ids, isPublic: false })
        const readOpen = async () => (await Promise.all(ids.map((id) => readFile(getHub(), id)))).filter((row) => row.is_public === 1)
        expect((await readOpen()).length).toBe(ids.length)
        await getHub().waitFor(async () => ((await readOpen()).length === 0 ? true : undefined))
    })

    test('여러 파일을 끝까지 지운다', async () => {
        const ids = Array.from({ length: 20 }, (_, index) => 4050 + index)
        for (const id of ids) await storeObject(await addFile(getHub(), { id, key: `slow/${id}` }), 'content')
        await giveUp('/api/drive/items/delete', 'POST', { assetIds: ids })
        const readLeft = async () => (await listIds(getHub())).filter((id) => ids.includes(id))
        expect((await readLeft()).length).toBe(ids.length)
        await getHub().waitFor(async () => ((await readLeft()).length === 0 ? true : undefined))
        expect(await listObjects('slow/40')).toEqual([])
    })
})
