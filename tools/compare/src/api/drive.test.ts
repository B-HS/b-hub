import { describe, expect, test } from 'bun:test'
import {
    GOOGLE_DRIVE,
    GOOGLE_TOKEN,
    OWNER,
    PUBLIC_STORAGE,
    STORAGE_URL,
    UPLOAD_SERVER,
    addFile,
    open,
    openObject,
    readData,
    readError,
    readFile,
    prepare,
    readTotal,
    setQuota,
    storeObject,
    uploadDirectly,
    waitForAccess,
    type Item,
    type Prepared,
} from './drive'
import { useHub } from './server'

const ASSETS = '/api/drive/assets'
const FOLDERS = '/api/drive/folders'
const REPORT = 1
const VIDEO = 3
const LOST = 5
const SETTLE_MS = 200
const WIDE_SPACE = String.fromCodePoint(0x3000)

describe('파일의 수정 시각', () => {
    const getHub = useHub({ upstream: GOOGLE_DRIVE })

    test('열면 조회 수와 마지막 조회 시각만 바뀐다', async () => {
        const before = await readFile(getHub(), REPORT)
        const opened = await getHub().request(`${ASSETS}/${REPORT}`, { actor: 'user' })
        expect(readData(opened)).toMatchObject({ accessCount: before.access_count, kind: 'document' })
        await waitForAccess(getHub(), REPORT, before.access_count + 1)
        const { access_count, last_viewed_at, ...rest } = await readFile(getHub(), REPORT)
        expect(access_count).toBe(before.access_count + 1)
        expect(last_viewed_at?.getTime()).toBeGreaterThan(before.last_viewed_at?.getTime() ?? 0)
        const { access_count: _, last_viewed_at: __, ...expected } = before
        expect(rest).toEqual(expected)
    })

    test('관리하려고 볼 때는 조회로 세지 않는다', async () => {
        const before = await readFile(getHub(), REPORT)
        const response = await getHub().request(`${ASSETS}/${REPORT}?track=false`, { actor: 'user' })
        expect(response.status).toBe(200)
        await Bun.sleep(SETTLE_MS)
        expect(await readFile(getHub(), REPORT)).toEqual(before)
        expect((await getHub().request(`${ASSETS}/${REPORT}?track=no`, { actor: 'user' })).status).toBe(400)
    })

    test('이름을 바꾸면 바뀐다', async () => {
        const before = await readFile(getHub(), REPORT)
        await getHub().request(`${ASSETS}/${REPORT}`, { method: 'PATCH', actor: 'user', json: { originalName: '새 이름.pdf' } })
        expect((await readFile(getHub(), REPORT)).updated_at.getTime()).toBeGreaterThan(before.updated_at.getTime())
    })

    test('보관 위치를 옮겨도 그대로다', async () => {
        const key = await addFile(getHub(), { id: 100, tiers: 'L1,L3', googleId: 'gd-100', minutesAgo: 60 * 24 * 31 })
        await storeObject(key, 'old')
        const [unused, popular] = [await readFile(getHub(), 100), await readFile(getHub(), VIDEO)]
        const evicted = await getHub().request('/api/drive/lifecycle/evict-r2', { method: 'POST', headers: UPLOAD_SERVER })
        expect(readData(evicted)).toEqual({ evicted: 1 })
        const promoted = await getHub().request('/api/drive/lifecycle/auto-promote', { method: 'POST', headers: UPLOAD_SERVER })
        expect(readData(promoted)).toEqual({ promoted: 1 })
        const { s3_key: newKey } = await readFile(getHub(), 100)
        expect(newKey).not.toBe(key)
        expect(await readFile(getHub(), 100)).toEqual({ ...unused, s3_key: newKey, storage_tiers: 'L3' })
        expect(await readFile(getHub(), VIDEO)).toEqual({ ...popular, storage_tiers: 'L1,L3' })
        expect((await openObject(key)).status).toBe(404)
        expect(await openObject(popular.s3_key)).toMatchObject({ text: 'google content', contentType: 'video/mp4' })
    })
})

describe('자주 여는 파일 올리기', () => {
    const getHub = useHub({ upstream: GOOGLE_DRIVE })

    test('최근 30일 안에 다섯 번 넘게 연 100MB 이하의 파일만 올린다', async () => {
        const day = 60 * 24
        const largest = 100 * 1024 * 1024
        const files = [
            { id: 150, views: 5 },
            { id: 151, views: 4 },
            { id: 152, views: 5, minutesAgo: day * 30 - 5 },
            { id: 153, views: 5, minutesAgo: day * 31 },
            { id: 154, views: 5, size: largest },
            { id: 155, views: 5, size: largest + 1 },
            { id: 156, views: 5, status: 'failed' },
        ]
        for (const file of files) await addFile(getHub(), { tiers: 'L3', ...file, googleId: `gd-${file.id}` })
        expect((await getHub().request('/api/drive/lifecycle/auto-promote', { method: 'POST', headers: UPLOAD_SERVER })).status).toBe(200)
        const rows = await Promise.all(files.map(({ id }) => readFile(getHub(), id)))
        expect(rows.map(({ storage_tiers: tiers }) => tiers)).toEqual(['L1,L3', 'L3', 'L1,L3', 'L3', 'L1,L3', 'L3', 'L3'])
    })
})

describe('파일 목록', () => {
    const getHub = useHub()
    const list = async (query: string) => {
        const response = await getHub().request(`${ASSETS}?limit=100&${query}`, { actor: 'user' })
        expect([query, response.status]).toEqual([query, 200])
        return readData<Item[]>(response)
    }
    const listNames = async (query: string) => (await list(query)).map(({ originalName }) => originalName)

    test('종류마다 받은 수를 더하면 전체와 같다', async () => {
        const files = [
            ['a.txt', 'text/plain', 'document'],
            ['a.md', '', 'document'],
            ['a.csv', 'application/octet-stream', 'document'],
            ['a.HWP', 'application/octet-stream', 'document'],
            ['a.pages', 'application/x-iwork-pages-sffpages', 'document'],
            ['a.zip', 'application/x-zip-compressed', 'archive'],
            ['a.mp3', 'audio/mpeg', 'audio'],
            ['a.png', 'image/png; charset=binary', 'image'],
            ['a.mkv', 'application/x-unknown', 'video'],
            ['zip', 'application/x-unknown', 'other'],
        ] as const
        for (const [index, [name, mimeType]] of files.entries()) await addFile(getHub(), { id: 200 + index, name, mimeType })
        const everything = await list('')
        for (const [index, [originalName, , kind]] of files.entries())
            expect(everything.find(({ id }) => id === 200 + index)).toMatchObject({ originalName, kind })
        const kinds = ['image', 'document', 'video', 'audio', 'archive', 'other']
        const byKind = await Promise.all(kinds.map((kind) => list(`kind=${kind}`)))
        for (const [index, kind] of kinds.entries()) expect(new Set(byKind[index]?.map((file) => file.kind))).toEqual(new Set([kind]))
        expect(byKind.flat().length).toBe(everything.length)
        const invalid = await getHub().request(`${ASSETS}?kind=code`, { actor: 'user' })
        expect([invalid.status, readError(invalid).fields]).toEqual([400, [{ path: 'kind', reason: 'invalid_value' }]])
    })

    test('특수 문자가 든 이름을 모든 폴더에서 찾고 경로를 준다', async () => {
        const backslash = String.raw`역\슬래시.txt`
        await addFile(getHub(), { id: 220, name: '100%_완료.txt', folderId: 'compare-folder-2026' })
        await addFile(getHub(), { id: 221, name: '100점 완료.txt' })
        await addFile(getHub(), { id: 222, name: backslash })
        const search = (text: string) => `q=${encodeURIComponent(text)}`
        expect(await listNames(search('0%_'))).toEqual(['100%_완료.txt'])
        expect(await listNames(search(backslash.slice(0, 2)))).toEqual([backslash])
        const found = await list(`${search('완료')}&sort=name&order=asc`)
        const path = [
            { id: 'compare-folder-docs', name: '문서' },
            { id: 'compare-folder-work', name: '업무' },
            { id: 'compare-folder-2026', name: '2026' },
        ]
        expect(new Map(found.map(({ id, folderPath }) => [id, folderPath]))).toEqual(
            new Map([
                [220, path],
                [221, []],
            ]),
        )
        expect(await listNames(`${search('완료')}&folderId=root`)).toEqual(['100점 완료.txt'])
        expect(await listNames('q=admin')).toEqual([])
        expect((await list('q='))[0]).not.toHaveProperty('folderPath')
    })

    test('검색어는 100자까지다', async () => {
        expect((await getHub().request(`${ASSETS}?q=${'a'.repeat(100)}`, { actor: 'user' })).status).toBe(200)
        const long = await getHub().request(`${ASSETS}?q=${'a'.repeat(101)}`, { actor: 'user' })
        expect([long.status, readError(long).fields]).toEqual([400, [{ path: 'q', reason: 'too_long', limit: 100 }]])
    })

    test('상태와 공개 여부로 거르고 수정일로 정렬한다', async () => {
        await addFile(getHub(), { id: 230, name: '준비.txt', status: 'preparing', tiers: '' })
        await addFile(getHub(), { id: 231, name: '실패.txt', status: 'failed', tiers: '' })
        expect(await listNames('uploadStatus=preparing')).toEqual(['준비.txt'])
        expect(await listNames('uploadStatus=failed')).toEqual(['실패.txt'])
        expect(await listNames('isPublic=true')).toEqual(['photo.png'])
        expect(await listNames('isPublic=false')).not.toContain('photo.png')
        const times = (await list('sort=updated&order=asc')).map(({ updatedAt }) => updatedAt)
        expect(new Set(times).size).toBeGreaterThan(1)
        expect(times).toEqual(times.toSorted())
        expect((await getHub().request(`${ASSETS}?uploadStatus=done`, { actor: 'user' })).status).toBe(400)
    })

    test('썸네일을 뺄 수 있고 기본은 준다', async () => {
        const find = async (query: string) => (await list(query)).find(({ originalName }) => originalName === 'photo.png')?.thumbnail
        expect(await find('')).toStartWith('data:image/webp;base64,')
        expect(await find('thumbnail=false')).toBeNull()
    })

    test('형식의 앞부분으로 거르는 것은 전과 같다', async () => {
        const [byBeginning, byKind] = [await list('mimeType=image'), await list('kind=image')]
        expect(byBeginning.map(({ id }) => id)).toEqual(byKind.map(({ id }) => id))
        expect(await list('mimeType=mage')).toEqual([])
        expect((await list('mimeType=')).length).toBe((await list('')).length)
    })

    test('맥에서 올려 자모로 나뉜 이름도 찾고, 새로 올리는 이름은 합쳐서 저장한다', async () => {
        const name = '여름휴가 사진.jpg'
        const apart = name.normalize('NFD')
        expect(apart).not.toBe(name)
        await addFile(getHub(), { id: 225, name: apart })
        const prepared = await prepare(getHub(), { originalName: apart, mimeType: 'image/jpeg' })
        const { assetId } = readData<Prepared>(prepared)
        expect((await readFile(getHub(), assetId)).original_name).toBe(name)
        for (const text of ['휴가', '휴가'.normalize('NFD')]) {
            const found = await list(`q=${encodeURIComponent(text)}`)
            expect(found.map(({ id }) => id).toSorted()).toEqual([225, assetId].toSorted())
        }
        const json = { originalName: apart }
        const renamed = await getHub().request(`${ASSETS}/225`, { method: 'PATCH', actor: 'user', json })
        expect(readData<Item>(renamed).originalName).toBe(name)
    })
})

describe('폴더 전체 조회', () => {
    const getHub = useHub()
    const listAll = async (actor: 'user' | 'other' = 'user') => {
        const response = await getHub().request(`${FOLDERS}?scope=all`, { actor })
        expect(response.status).toBe(200)
        return readData<{ id: string; parentId: string | null; assetCount: number; sizeBytes: number }[]>(response)
    }

    test('모든 폴더의 관계와 바로 아래 파일의 수를 준다', async () => {
        const { sql } = getHub()
        await sql`INSERT INTO drive_folders (id, user_id, parent_id, name) VALUES
            ('deep-4', ${OWNER}, 'compare-folder-2026', '4단'), ('deep-5', ${OWNER}, 'deep-4', '5단')`
        await addFile(getHub(), { id: 300, folderId: 'deep-5', size: 7 })
        await addFile(getHub(), { id: 301, folderId: 'deep-5', size: 5 })
        await addFile(getHub(), { id: 302, folderId: 'deep-5', size: 100, status: 'preparing', minutesAgo: 11 })
        await addFile(getHub(), { id: 303, folderId: 'deep-5', size: 100, status: 'uploading', minutesAgo: 60 * 25 })
        const folders = new Map((await listAll()).map((folder) => [folder.id, folder]))
        const climb = (id: string | null): string[] => (id ? [id, ...climb(folders.get(id)?.parentId ?? null)] : [])
        expect(climb('deep-5')).toEqual(['deep-5', 'deep-4', 'compare-folder-2026', 'compare-folder-work', 'compare-folder-docs'])
        expect(folders.get('deep-5')).toMatchObject({ userId: OWNER, name: '5단', assetCount: 2, sizeBytes: 12 })
        expect(folders.get('deep-4')).toMatchObject({ assetCount: 0, sizeBytes: 0 })
        expect(folders.get('compare-folder-docs')).toMatchObject({ assetCount: 0, sizeBytes: 0 })
        expect(folders.has('compare-folder-admin')).toBe(false)
        const listed = await getHub().request(`${ASSETS}?folderId=deep-5`, { actor: 'user' })
        expect(readTotal(listed)).toBe(2)
        expect(await listAll('other')).toEqual([])
    })

    test('범위와 상위 폴더를 함께 보내면 거절하고, 있던 조회는 그대로다', async () => {
        const both = await getHub().request(`${FOLDERS}?scope=all&parentId=compare-folder-docs`, { actor: 'user' })
        expect([both.status, readError(both).fields]).toEqual([400, [{ path: 'scope', reason: 'invalid_value' }]])
        expect((await getHub().request(`${FOLDERS}?scope=mine`, { actor: 'user' })).status).toBe(400)
        const children = await getHub().request(`${FOLDERS}?parentId=compare-folder-docs`, { actor: 'user' })
        const time = '2026-04-02T00:00:00.000Z'
        expect(readData<unknown[]>(children)).toEqual([
            { id: 'compare-folder-work', userId: OWNER, parentId: 'compare-folder-docs', name: '업무', createdAt: time, updatedAt: time },
        ])
    })
})

describe('이름 변경과 이동의 결과', () => {
    const getHub = useHub()
    const change = async (path: string, json: unknown, method = 'PATCH') => getHub().request(path, { method, actor: 'user', json })

    test.each(['', '   ', '..', ' .. ', WIDE_SPACE])('쓸 수 없는 이름을 거절한다: "%s"', async (name) => {
        const before = await getHub().readTables()
        const answers = [
            await change(`${ASSETS}/${REPORT}`, { originalName: name }),
            await change(`${FOLDERS}/compare-folder-photos`, { name }),
            await change(FOLDERS, { name }, 'POST'),
        ]
        expect(answers.map((answer) => [answer.status, readError(answer).fields?.map(({ path }) => path)])).toEqual([
            [400, ['originalName']],
            [400, ['name']],
            [400, ['name']],
        ])
        expect(await getHub().readTables()).toEqual(before)
    })

    test('바뀐 파일을 목록과 같은 모양으로 준다', async () => {
        const list = async (id: number) =>
            readData<Item[]>(await getHub().request(`${ASSETS}?limit=100`, { actor: 'user' })).filter((file) => file.id === id)
        const renamed = await change(`${ASSETS}/${REPORT}`, { originalName: ' ../새 "이름".pdf ' })
        expect(readData(renamed)).toMatchObject({ id: REPORT, originalName: '새 이름.pdf', folderId: null })
        expect([readData<Item>(renamed)]).toEqual(await list(REPORT))
        const moved = await change(`${ASSETS}/2`, { folderId: 'compare-folder-docs' })
        expect([readData<Item>(moved)]).toEqual(await list(2))
        expect(readData(moved)).toMatchObject({ folderId: 'compare-folder-docs', originalName: 'photo.png' })
        expect(readData(await change(`${ASSETS}/2`, { folderId: null }))).toMatchObject({ folderId: null })
    })

    test('이름만 바꾸면 파일은 폴더에 남는다', async () => {
        await addFile(getHub(), { id: 350, folderId: 'compare-folder-photos' })
        const renamed = await change(`${ASSETS}/350`, { originalName: '새 이름.txt' })
        expect(readData(renamed)).toMatchObject({ originalName: '새 이름.txt', folderId: 'compare-folder-photos' })
        expect((await readFile(getHub(), 350)).folder_id).toBe('compare-folder-photos')
    })

    test('폴더를 쓰던 이름 그대로 저장할 수 있다', async () => {
        const kept = await change(`${FOLDERS}/compare-folder-photos`, { name: 'Photos' })
        expect([kept.status, readData<{ name: string }>(kept).name]).toEqual([200, 'Photos'])
    })

    test('만들거나 바뀐 폴더 전체를 준다', async () => {
        type Folder = { id: string; name: string }
        const find = async (id: string) => readData<Folder[]>(await getHub().request(FOLDERS, { actor: 'user' })).filter((folder) => folder.id === id)
        const created = await change(FOLDERS, { name: '  새 폴더 ', parentId: null }, 'POST')
        const folder = readData<Folder>(created)
        expect([created.status, folder.name]).toEqual([201, '새 폴더'])
        expect([folder]).toEqual(await find(folder.id))
        const renamed = readData<Folder>(await change(`${FOLDERS}/${folder.id}`, { name: ' 바꾼 폴더 ' }))
        expect(renamed).toMatchObject({ id: folder.id, userId: OWNER, parentId: null, name: '바꾼 폴더' })
        expect([renamed]).toEqual(await find(folder.id))
        for (const [path, method] of [
            [FOLDERS, 'POST'],
            [`${FOLDERS}/${folder.id}`, 'PATCH'],
        ] as const) {
            const duplicate = await change(path, { name: ' 문서 ' }, method)
            expect([duplicate.status, readError(duplicate).code]).toEqual([409, 'DRIVE_FOLDER_NAME_DUPLICATE'])
        }
    })

    test('폴더 이름은 양쪽 공백을 빼고 255자까지다', async () => {
        const longest = '가'.repeat(255)
        expect((await change(`${FOLDERS}/compare-folder-photos`, { name: ` ${longest} ` })).status).toBe(200)
        const long = await change(`${FOLDERS}/compare-folder-photos`, { name: `${longest}가` })
        expect([long.status, readError(long).fields]).toEqual([400, [{ path: 'name', reason: 'too_long', limit: 255 }]])
    })
})

describe('내려받기', () => {
    const getHub = useHub({
        upstream: [{ match: /^GET \/r2\/compare-bucket\/broken/, status: 500, body: 'oops' }, ...GOOGLE_DRIVE],
        environment: PUBLIC_STORAGE,
    })
    const name = '보고서 "최종".txt'
    const disposition = `attachment; filename="___ ____.txt"; filename*=UTF-8''${encodeURIComponent(name)}`
    const ask = async (id: number) => getHub().request(`${ASSETS}/${id}/download-url`, { actor: 'user' })
    const download = async (id: number) => getHub().request(`${ASSETS}/${id}/download`, { actor: 'user' })

    test('저장소에 있으면 이름대로 저장되는 5분짜리 주소를 준다', async () => {
        await storeObject(await addFile(getHub(), { id: 400, name, mimeType: 'text/plain' }), 'stored content')
        const response = await ask(400)
        const { url, expiresAt, ...rest } = readData<{ url: string; name: string; expiresAt: string }>(response)
        expect([response.status, rest]).toEqual([200, { name }])
        expect(response.headers.get('cache-control')).toBe('private, no-store')
        expect(new URL(url).searchParams.get('X-Amz-Expires')).toBe('300')
        expect(Math.abs(Date.parse(expiresAt) - Date.now() - 5 * 60_000)).toBeLessThan(10_000)
        expect(await open(url)).toMatchObject({ status: 200, text: 'stored content', disposition })
        await waitForAccess(getHub(), 400, 1)
    })

    test('비공개 파일의 상세 주소는 5분만 열린다', async () => {
        const key = await addFile(getHub(), { id: 406, name: '비밀 #1.txt', mimeType: 'text/plain' })
        await storeObject(key, 'secret')
        const { url } = readData<{ url: string }>(await getHub().request(`${ASSETS}/406`, { actor: 'user' }))
        const { origin, pathname, searchParams } = new URL(url)
        expect(`${origin}${decodeURIComponent(pathname)}`).toBe(`${STORAGE_URL}/${key}`)
        expect([searchParams.get('X-Amz-Expires'), searchParams.get('X-Amz-Signature')?.length]).toEqual(['300', 64])
        expect(await open(url)).toMatchObject({ status: 200, text: 'secret' })
    })

    test('Google Drive 에만 있으면 서버를 거치는 주소를 주고 받을 때 한 번만 센다', async () => {
        await addFile(getHub(), { id: 401, name, tiers: 'L3', googleId: 'gd-401' })
        expect(readData<unknown>(await ask(401))).toEqual({
            url: 'https://api.gumyo.net/api/drive/assets/401/download',
            name,
            expiresAt: null,
        })
        const file = await download(401)
        expect([file.status, file.text, file.headers.get('content-disposition')]).toEqual([200, 'google content', disposition])
        await waitForAccess(getHub(), 401, 1)
        await Bun.sleep(SETTLE_MS)
        expect((await readFile(getHub(), 401)).access_count).toBe(1)
    })

    test('저장소를 먼저 읽고, 없거나 실패하면 Google Drive 를 읽는다', async () => {
        await storeObject(await addFile(getHub(), { id: 402, tiers: 'L1,L3', googleId: 'gd-402' }), 'stored content')
        await addFile(getHub(), { id: 403, tiers: 'L1,L3', googleId: 'gd-403' })
        await addFile(getHub(), { id: 404, tiers: 'L1,L3', googleId: 'gd-404', key: 'broken/404' })
        getHub().takeUpstreamRequests()
        expect((await download(402)).text).toBe('stored content')
        expect(
            getHub()
                .takeUpstreamRequests()
                .filter((request) => request.includes('googleapis')),
        ).toEqual([])
        expect((await download(403)).text).toBe('google content')
        expect((await download(404)).text).toBe('google content')
    })

    test('저장된 곳이 없는 파일과 남의 파일', async () => {
        await addFile(getHub(), { id: 405, key: 'broken/405' })
        for (const [id, status, code] of [
            [LOST, 500, 'DRIVE_ALL_TIERS_FAILED'],
            [6, 404, 'DRIVE_ASSET_NOT_FOUND'],
            [999, 404, 'DRIVE_ASSET_NOT_FOUND'],
        ] as const) {
            for (const response of [await ask(id), await download(id)])
                expect([id, response.status, readError(response).code]).toEqual([id, status, code])
        }
        const broken = await download(405)
        expect([broken.status, readError(broken).code]).toEqual([500, 'DRIVE_ALL_TIERS_FAILED'])
    })
})

describe('Google Drive 가 허락하지 않을 때', () => {
    const getHub = useHub({ upstream: [{ ...GOOGLE_TOKEN, status: 400, body: '{"error":"invalid_grant"}' }] })

    test('Google Drive 에만 있는 파일은 502 다', async () => {
        for (const path of ['download-url', 'download']) {
            const response = await getHub().request(`${ASSETS}/${VIDEO}/${path}`, { actor: 'user' })
            expect([path, response.status, readError(response).code]).toEqual([path, 502, 'DRIVE_L3_DOWNLOAD_FAILED'])
        }
    })
})

describe('연결된 Google Drive 가 없을 때', () => {
    const getHub = useHub({ environment: { GOOGLE_CLIENT_ID: '' } })

    test('Google Drive 에만 있는 파일은 500 이다', async () => {
        const response = await getHub().request(`${ASSETS}/${VIDEO}/download-url`, { actor: 'user' })
        expect([response.status, readError(response).code]).toEqual([500, 'DRIVE_ALL_TIERS_FAILED'])
    })
})
