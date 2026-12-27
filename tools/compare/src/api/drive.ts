import { expect } from 'bun:test'
import { CRON_SECRET } from '../config'
import { createSessionCookie } from '../session'
import type { UpstreamFixture } from '../types'
import type { ApiResponse } from './request'
import type { Hub } from './server'

const STORAGE_ORIGIN = `http://127.0.0.1:${19220 + Number(process.env.HUB_API_SLOT ?? 0)}`

/** The fake storage. As the public address, it lets tests open what everybody can open. */
export const STORAGE_URL = `${STORAGE_ORIGIN}/r2/compare-bucket`
export const PUBLIC_STORAGE = { R2_CUSTOM_DOMAIN: STORAGE_URL }
export const OWNER = 'compare-user-normal'

export const GOOGLE_TOKEN: UpstreamFixture = {
    match: /oauth2\.googleapis\.com\/token/,
    body: JSON.stringify({ access_token: 'drive-access', expires_in: 3600 }),
}
export const GOOGLE_DRIVE: UpstreamFixture[] = [
    GOOGLE_TOKEN,
    { match: /^GET .*files\/gd-\w+\?alt=media/, body: 'google content', headers: { 'content-type': 'application/octet-stream' } },
    // Files that tests add have this size unless they say otherwise.
    { match: /^GET .*files\/gd-\w+\?fields=size,trashed/, body: JSON.stringify({ size: '1', trashed: false }) },
    { match: /^DELETE .*files\/gd-/, body: '' },
]

export type Item = {
    id: number
    originalName: string
    mimeType: string
    kind: string
    sizeBytes: number
    folderId: string | null
    folderPath?: { id: string; name: string }[]
    isPublic: boolean
    publicUrl: string | null
    storageTiers: string
    uploadStatus: string
    thumbnail: string | null
    updatedAt: string
}
type Failure = { code: string; fields?: { path: string; reason: string; limit?: number }[]; existing?: unknown }

type Answer = Pick<ApiResponse, 'json'>

export const readData = <T>({ json }: Answer) => (json as { data: T }).data
export const readTotal = ({ json }: Answer) => (json as { pagination: { total: number } }).pagination.total
export const readError = ({ json }: Answer) => (json as { error: Failure }).error

type NewFile = {
    id: number
    userId?: string
    key?: string
    name?: string
    mimeType?: string
    size?: number
    hash?: string
    folderId?: string | null
    isPublic?: boolean
    status?: string
    token?: string | null
    googleId?: string | null
    tiers?: string
    /** How long ago the file was created, changed and opened. */
    minutesAgo?: number
    views?: number
}

/** Stores the record of a file. The file itself is only there when a test puts it into the storage. */
export const addFile = async ({ sql }: Hub, file: NewFile) => {
    const { id, userId = OWNER, name = `${id}.bin`, mimeType = 'application/octet-stream', size = 1, folderId = null, isPublic = false } = file
    const { key = `users/${userId}/${id}/${name}`, hash = `test-${id}`, status = 'ready', token = null, googleId = null, tiers = 'L1' } = file
    const { minutesAgo = 0, views = 0 } = file
    await sql`
        INSERT INTO cloud_assets (id, user_id, s3_key, original_name, mime_type, size_bytes, file_hash, folder_id, is_public, upload_status,
                                  upload_token, gdrive_file_id, storage_tiers, access_count, last_viewed_at, created_at, updated_at)
        VALUES (${id}, ${userId}, ${key}, ${name}, ${mimeType}, ${size}, ${hash}, ${folderId}, ${isPublic}, ${status}, ${token}, ${googleId},
                ${tiers}, ${views}, NOW(3) - INTERVAL ${minutesAgo} MINUTE, NOW(3) - INTERVAL ${minutesAgo} MINUTE, NOW(3) - INTERVAL ${minutesAgo} MINUTE)`
    return key
}

type Row = {
    s3_key: string
    original_name: string
    mime_type: string
    folder_id: string | null
    is_public: number
    upload_status: string
    upload_token: string | null
    storage_tiers: string
    access_count: number
    last_viewed_at: Date | null
    updated_at: Date
}

export const readFile = async ({ sql }: Hub, id: number) => {
    const [row]: Row[] = await sql`SELECT * FROM cloud_assets WHERE id = ${id}`
    if (!row) throw new Error(`파일이 없습니다: ${id}`)
    return row
}

/** What a selection of files and folders is answered with. */
export type Outcome = { done: { kind: string; id: number | string }[]; failed: { kind: string; id: number | string; code: string }[] }
export type Prepared = { assetId: number; s3Key: string; uploadToken: string; uploadStatus: string; uploadUrl: string }

export const files = (...ids: number[]) => ids.map((id) => ({ kind: 'asset', id }))
export const folders = (...ids: string[]) => ids.map((id) => ({ kind: 'folder', id }))

export const share = async (hub: Hub, id: number, isPublic: boolean) =>
    hub.request(`/api/drive/assets/${id}`, { method: 'PATCH', actor: 'user', json: { isPublic } })

/** Changes several files and folders at once. */
export const change = async (hub: Hub, name: string, json: Record<string, unknown>) =>
    hub.request(`/api/drive/items/${name}`, { method: 'POST', actor: 'user', json })
export const readOutcome = async (hub: Hub, name: string, json: Record<string, unknown>) => {
    const response = await change(hub, name, json)
    expect([name, response.status, response.text]).toEqual([name, 200, response.text])
    return readData<Outcome>(response)
}

export const prepare = async (hub: Hub, changes: Record<string, unknown> = {}) =>
    hub.request('/api/drive/assets/prepare', {
        method: 'POST',
        actor: 'user',
        json: { originalName: '새 파일.pdf', mimeType: 'application/pdf', sizeBytes: 1, folderId: null, fileHash: 'new', ...changes },
    })

/** Sends the content of a prepared file, like a browser. The code says why it was refused, if there is one for that. */
export const sendFile = async (
    { baseUrl }: Hub,
    { assetId, s3Key, uploadToken }: Pick<Prepared, 'assetId' | 's3Key' | 'uploadToken'>,
    content: string,
) => {
    const form = new FormData()
    for (const [name, value] of Object.entries({ assetId: String(assetId), s3Key, uploadToken })) form.append(name, value)
    form.append('file', new File([content], 'file.bin'))
    const response = await fetch(`${baseUrl}/upload`, { method: 'POST', body: form })
    const { code } = (await response.json()) as { code?: string }
    return { status: response.status, code }
}

/** Runs a scheduled job of the drive and returns what it did. */
export const runJob = async (hub: Hub, name: string) => {
    const response = await hub.request(`/api/jobs/drive/${name}`, { method: 'POST', headers: { authorization: `Bearer ${CRON_SECRET}` } })
    expect([name, response.status]).toEqual([name, 200])
    return readData<{ result: unknown }>(response).result
}

/** Sends a small file to the hub itself. */
export const uploadDirectly = async ({ baseUrl }: Hub, file: File, folderId?: string) => {
    const form = new FormData()
    form.append('file', file)
    if (folderId) form.append('folderId', folderId)
    const headers = { cookie: createSessionCookie('user') }
    const response = await fetch(`${baseUrl}/api/drive/assets`, { method: 'POST', headers, body: form })
    const json: unknown = await response.json()
    return { status: response.status, json }
}

export const setQuota = async ({ sql }: Hub, bytes: number) => sql`UPDATE user SET storage_quota_bytes = ${bytes} WHERE id = ${OWNER}`

/** Lets a day go by for an upload. */
export const makeOld = async ({ sql }: Hub, id: number) =>
    sql`UPDATE cloud_assets SET created_at = created_at - INTERVAL 25 HOUR, updated_at = updated_at - INTERVAL 25 HOUR WHERE id = ${id}`

export const addFolder = async ({ sql }: Hub, id: string, parentId: string | null = null, name = id) =>
    sql`INSERT INTO drive_folders (id, user_id, parent_id, name) VALUES (${id}, ${OWNER}, ${parentId}, ${name})`
export const readParent = async ({ sql }: Hub, id: string) => {
    const [row]: { parent_id: string | null }[] = await sql`SELECT parent_id FROM drive_folders WHERE id = ${id}`
    return row?.parent_id
}

export const listIds = async ({ sql }: Hub) => {
    const rows: { id: number }[] = await sql`SELECT id FROM cloud_assets ORDER BY id`
    return rows.map(({ id }) => id)
}

const toAddress = (key: string) => `${STORAGE_URL}/${key.split('/').map(encodeURIComponent).join('/')}`

export const storeObject = async (key: string, content: string, contentType = 'text/plain') => {
    await fetch(toAddress(key), { method: 'PUT', body: content, headers: { 'content-type': contentType } })
}

/** Opens an address like a browser that is not signed in. */
export const open = async (url: string) => {
    const response = await fetch(url)
    const { headers, status } = response
    return { status, text: await response.text(), contentType: headers.get('content-type'), disposition: headers.get('content-disposition') }
}

export const openObject = async (key: string) => open(toAddress(key))

/** Finds everything the storage has below a beginning of keys. */
export const listObjects = async (prefix: string) => {
    const { text } = await open(`${STORAGE_URL}?prefix=${encodeURIComponent(prefix)}`)
    return [...text.matchAll(/<Key>(.*?)<\/Key>/g)].flatMap(([, key]) => key ?? [])
}

/** Files are recorded as opened after the answer. */
export const waitForAccess = async (hub: Hub, id: number, count: number) =>
    hub.waitFor(async () => ((await readFile(hub, id)).access_count >= count ? true : undefined))
