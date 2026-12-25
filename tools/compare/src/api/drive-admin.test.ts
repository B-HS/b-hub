import { describe, expect, test } from 'bun:test'
import { createCsrfToken } from '../page-requests'
import {
    GOOGLE_DRIVE,
    OWNER,
    addFile,
    addFolder,
    listIds,
    openObject,
    readData,
    readError,
    readFile,
    readTotal,
    storeObject,
    waitForAccess,
} from './drive'
import { CONSOLE_ORIGIN } from './request'
import { useHub } from './server'

const ADMIN = '/api/drive/admin'

type AnyAsset = { id: number; userId: string; folderId: string | null; storageTiers: string; sizeBytes: number; accessCount: number }
type AnyFolder = { id: string; userId: string; path: { id: string; name: string }[]; assetCount: number; totalBytes: number }
type Move = { id: number; assetId: number; userId: string; action: string; createdAt: string }

const getHub = useHub({ upstream: GOOGLE_DRIVE })
const ask = async (path: string, method = 'GET') => getHub().request(`${ADMIN}${path}`, { method, actor: 'admin', origin: CONSOLE_ORIGIN })
const list = async <T>(path: string) => {
    const response = await ask(path)
    expect([path, response.status]).toEqual([path, 200])
    return readData<T[]>(response)
}
const listAssets = async (query: string) => (await list<AnyAsset>(`/assets?limit=100&${query}`)).map(({ id }) => id)

describe('모든 사용자의 파일', () => {
    test('본인용과 같은 이름의 필드에 주인을 더하고 주소는 주지 않는다', async () => {
        const [file] = await list<AnyAsset>('/assets?q=photo')
        expect(file as Record<string, unknown>).toEqual({
            id: 2,
            userId: OWNER,
            userEmail: 'user@example.test',
            originalName: 'photo.png',
            mimeType: 'image/png',
            kind: 'image',
            sizeBytes: 2000,
            folderId: 'compare-folder-photos',
            folderName: 'Photos',
            storageTiers: 'L1,L3',
            uploadStatus: 'ready',
            isPublic: true,
            accessCount: 0,
            lastViewedAt: null,
            createdAt: '2026-04-02T00:00:00.000Z',
        })
    })

    test('두 곳에 있는 파일은 어느 쪽으로 걸러도 나온다', async () => {
        expect((await listAssets('tier=L1')).toSorted()).toEqual([1, 2, 6, 7])
        expect((await listAssets('tier=L3')).toSorted()).toEqual([2, 3, 6])
        expect((await ask('/assets?tier=L2')).status).toBe(400)
    })

    test('조건과 정렬', async () => {
        expect(await listAssets(`userId=compare-user-admin`)).toEqual([6])
        expect(await listAssets('folderId=compare-folder-work')).toEqual([3])
        expect((await listAssets('folderId=root')).toSorted()).toEqual([1, 4, 5, 8])
        expect(await listAssets('status=preparing')).toEqual([4])
        expect(await listAssets('mimeType=image/')).toEqual([2])
        expect(await listAssets('q=%25')).toEqual([])
        expect((await listAssets('sort=size&order=desc')).slice(0, 3)).toEqual([3, 2, 1])
        expect((await listAssets('sort=accessCount')).slice(0, 2)).toEqual([3, 1])
        expect((await listAssets('sort=name&order=asc')).slice(0, 2)).toEqual([6, 7])
        expect((await listAssets('sort=lastViewedAt&order=desc')).at(3)).toBe(1)
        expect((await ask('/assets?sort=user')).status).toBe(400)
    })

    test('자모로 나뉜 이름도 찾는다', async () => {
        await addFile(getHub(), { id: 1050, name: '휴가 사진.jpg'.normalize('NFD') })
        await addFolder(getHub(), 'apart', null, '휴가 폴더'.normalize('NFD'))
        const query = `q=${encodeURIComponent('휴가')}`
        expect(await listAssets(query)).toEqual([1050])
        expect((await list<AnyFolder>(`/folders?${query}`)).map(({ id }) => id)).toEqual(['apart'])
    })

    test('쪽을 나눠도 빠지거나 겹치지 않는다', async () => {
        const pages = await Promise.all([1, 2, 3, 4, 5].map((page) => list<AnyAsset>(`/assets?limit=2&page=${page}&sort=accessCount`)))
        expect(pages.flat().map(({ id }) => id)).toEqual(await listAssets('sort=accessCount'))
    })
})

describe('모든 사용자의 폴더', () => {
    test('전체 경로와 바로 아래 파일의 수를 준다', async () => {
        const found = await list<AnyFolder>('/folders')
        expect(found.find(({ id }) => id === 'compare-folder-2026') as Record<string, unknown>).toEqual({
            id: 'compare-folder-2026',
            userId: OWNER,
            userEmail: 'user@example.test',
            name: '2026',
            parentId: 'compare-folder-work',
            path: [
                { id: 'compare-folder-docs', name: '문서' },
                { id: 'compare-folder-work', name: '업무' },
                { id: 'compare-folder-2026', name: '2026' },
            ],
            assetCount: 1,
            totalBytes: 40,
            createdAt: '2026-04-03T00:00:00.000Z',
        })
        expect(found.find(({ id }) => id === 'compare-folder-docs')).toMatchObject({ assetCount: 0, totalBytes: 0 })
    })

    test('폴더의 수가 그 폴더로 거른 파일 목록과 같다', async () => {
        await addFile(getHub(), { id: 1100, folderId: 'compare-folder-photos', status: 'failed', minutesAgo: 60 * 24 * 2, size: 9 })
        for (const { id, assetCount, totalBytes } of await list<AnyFolder>('/folders')) {
            const response = await ask(`/assets?folderId=${id}`)
            const bytes = readData<AnyAsset[]>(response).reduce((sum, { sizeBytes }) => sum + sizeBytes, 0)
            expect([id, readTotal(response), bytes]).toEqual([id, assetCount, totalBytes])
        }
    })

    test('조건', async () => {
        const find = async (query: string) => (await list<AnyFolder>(`/folders?${query}`)).map(({ id }) => id)
        expect(await find('userId=compare-user-admin')).toEqual(['compare-folder-admin'])
        expect(await find('parentId=compare-folder-docs')).toEqual(['compare-folder-work'])
        expect(await find(`q=${encodeURIComponent('업')}`)).toEqual(['compare-folder-work'])
        expect(await find('q=nothing')).toEqual([])
    })
})

describe('저장 위치 이동 기록', () => {
    const find = async (query: string) => (await list<Move>(`/lifecycle-logs?${query}`)).map(({ assetId }) => assetId)

    test('파일과 주인을 함께 준다', async () => {
        const [latest] = await list<Move>('/lifecycle-logs')
        expect(latest).toEqual({
            id: 2,
            assetId: 6,
            originalName: 'admin.txt',
            userId: 'compare-user-admin',
            userEmail: 'admin@example.test',
            action: 'promote',
            fromTier: 'L3',
            toTier: 'L1',
            reason: '자주 찾음',
            createdAt: '2026-04-21T00:00:00.000Z',
        } as Move)
    })

    test('조건과 기간의 경계', async () => {
        expect(await find('assetId=5')).toEqual([5])
        expect(await find(`userId=${OWNER}`)).toEqual([5])
        expect(await find('action=promote')).toEqual([6])
        expect(await find('to=2026-04-20')).toEqual([5])
        expect(await find('from=2026-04-21')).toEqual([6])
        expect(await find('from=2026-04-20&to=2026-04-21')).toEqual([6, 5])
        expect(await find('from=2026-04-22')).toEqual([])
        expect((await ask('/lifecycle-logs?from=yesterday')).status).toBe(400)
        expect((await ask('/lifecycle-logs?limit=200')).status).toBe(200)
        expect((await ask('/lifecycle-logs?limit=201')).status).toBe(400)
    })
})

describe('파일 삭제', () => {
    test('저장소의 파일과 이동 기록도 지운다', async () => {
        const { sql } = getHub()
        const { s3_key: key } = await readFile(getHub(), 6)
        await storeObject(key, 'content')
        const response = await ask('/assets/6', 'DELETE')
        expect([response.status, readData<unknown>(response)]).toEqual([200, { id: 6 }])
        expect(await listIds(getHub())).not.toContain(6)
        expect((await openObject(key)).status).toBe(404)
        expect(getHub().takeUpstreamRequests()).toContain('DELETE /www.googleapis.com/drive/v3/files/gd-6?supportsAllDrives=true')
        const moves: unknown[] = await sql`SELECT id FROM storage_lifecycle_logs WHERE asset_id = 6`
        expect(moves).toEqual([])
    })

    test('없는 파일은 404 다', async () => {
        const before = await getHub().readTables()
        for (const id of [6, 9999]) {
            const response = await ask(`/assets/${id}`, 'DELETE')
            expect([response.status, readError(response).code]).toEqual([404, 'DRIVE_ASSET_NOT_FOUND'])
        }
        expect(await getHub().readTables()).toEqual(before)
    })
})

describe('옛 화면', () => {
    const submit = async (actor: 'admin' | 'user', path: string, fields: Record<string, string> = {}) => {
        const body = new URLSearchParams({ _csrf: createCsrfToken(actor), ...fields }).toString()
        const headers = { 'content-type': 'application/x-www-form-urlencoded' }
        const response = await getHub().request(path, { method: 'POST', actor, headers, body })
        return [response.status, response.headers.get('location')]
    }

    test('관리자가 이미 없는 파일을 지워도 목록으로 돌아간다', async () => {
        expect(await submit('admin', '/admin/drive/assets/7/delete')).toEqual([303, '/admin/drive/assets?flash=ok'])
        expect(await submit('admin', '/admin/drive/assets/7/delete')).toEqual([303, '/admin/drive/assets?flash=ok'])
        expect(await listIds(getHub())).not.toContain(7)
        for (const page of ['assets', 'folders', 'lifecycle-logs'])
            expect((await getHub().request(`/admin/drive/${page}`, { actor: 'admin' })).status).toBe(200)
    })

    test('본인의 파일과 폴더를 보고 바꾼다', async () => {
        const assets = '/manage/drive/assets'
        const folders = '/manage/drive/folders'
        for (const page of [assets, `${assets}/1`, `${assets}?mimeType=image&folderId=compare-folder-photos&sort=name&order=asc`, folders])
            expect([page, (await getHub().request(page, { actor: 'user' })).status]).toEqual([page, 200])
        await waitForAccess(getHub(), 1, 3)
        expect(await submit('user', `${assets}/1/update`, { originalName: '화면.pdf', folderId: 'compare-folder-docs', isPublic: 'true' })).toEqual([
            303,
            `${assets}?flash=ok`,
        ])
        expect(await readFile(getHub(), 1)).toMatchObject({ original_name: '화면.pdf', folder_id: 'compare-folder-docs', is_public: 1 })
        expect(await submit('user', folders, { name: ' 화면 ', parentId: '' })).toEqual([303, `${folders}?flash=ok`])
        expect(await submit('user', folders, { name: '화면', parentId: '' })).toEqual([303, `${folders}?flash=err&code=conflict`])
        expect(await submit('user', `${folders}/compare-folder-photos/update`, { name: '사진들' })).toEqual([303, `${folders}?flash=ok`])
        expect(await submit('user', `${folders}/compare-folder-docs/delete`)).toEqual([303, `${folders}?flash=ok`])
        expect(await listIds(getHub())).not.toContain(1)
    })
})
