import { describe, expect, test } from 'bun:test'
import { createCsrfToken } from '../page-requests'
import { ACTOR_SESSION_TOKEN, type Actor } from '../session'
import { CONSOLE_ORIGIN, type ApiRequest } from './request'
import { useHub, type Hub } from './server'

const [ADMIN, NORMAL, OTHER, BANNED] = ['compare-user-admin', 'compare-user-normal', 'compare-user-other', 'compare-user-banned'] as const
const HOUR_MS = 60 * 60 * 1000
const DAY_MS = 24 * HOUR_MS
/** What the files of the normal user take up, without the two uploads that were never finished. */
const STORED_BYTES = 6060

type Failure = { error: { code: string; fields?: { path: string; reason: string; limit?: number }[] } }
type Row = Record<string, unknown> & { id: string | number }
type List = { data: Row[]; pagination: { page: number; limit: number; total: number; totalPages: number } }

/** Sends requests like the pages for managing the hub do. */
const createConsole = (getHub: () => Hub) => {
    const ask = async (path: string, options: ApiRequest = {}) => getHub().request(path, { actor: 'admin', origin: CONSOLE_ORIGIN, ...options })
    const list = async (path: string) => {
        const { status, json, text } = await ask(path)
        if (status !== 200) throw new Error(`${path}: ${status} ${text}`)
        return json as List
    }
    const listIds = async (path: string) => (await list(path)).data.map(({ id }) => id)
    const read = async (path: string, options?: ApiRequest) => ((await ask(path, options)).json as { data: Record<string, unknown> }).data
    const readFields = async (path: string, options?: ApiRequest) => {
        const { status, json } = await ask(path, options)
        const { error } = json as Failure
        return [status, error.code, error.fields]
    }
    return { ask, list, listIds, read, readFields }
}

/** Counts the requests that wait in the database for another one. Other tests may use the same server. */
const countBlocked = async ({ sql }: Hub) => {
    const blocked: unknown[] = await sql`
        SELECT DISTINCT ENGINE_TRANSACTION_ID FROM performance_schema.data_locks WHERE LOCK_STATUS = 'WAITING' AND OBJECT_SCHEMA = DATABASE()`
    return blocked.length
}

const waitForBlocked = async (hub: Hub, count: number) => hub.waitFor(async () => (await countBlocked(hub)) >= count || undefined)

describe('사용자 목록', () => {
    const getHub = useHub()
    const { list, listIds, readFields } = createConsole(getHub)

    test('가입한 순서로 모두 나오고, 토큰 없이 관리에 필요한 것만 있다', async () => {
        const { data, pagination } = await list('/api/admin/users')
        expect(data.map(({ id }) => id)).toEqual([
            'compare-user-operator',
            'compare-user-editor',
            'compare-user-released',
            BANNED,
            OTHER,
            NORMAL,
            ADMIN,
        ])
        expect(pagination).toEqual({ page: 1, limit: 20, total: 7, totalPages: 1 })
        expect(data.find(({ id }) => id === NORMAL)).toEqual({
            id: NORMAL,
            email: 'user@example.test',
            name: '일반 사용자',
            image: null,
            roles: ['user'],
            banned: false,
            banReason: null,
            banExpires: null,
            timezone: 'Asia/Seoul',
            storageQuotaBytes: 10000,
            storageUsedBytes: STORED_BYTES,
            lastSessionAt: '2026-01-05T00:00:00.000Z',
            createdAt: '2026-01-03T00:00:00.000Z',
        })
        expect(data.find(({ id }) => id === BANNED)).toMatchObject({ banned: true, banReason: '도배', banExpires: null, storageUsedBytes: 0 })
        expect(data.find(({ id }) => id === 'compare-user-released')).toMatchObject({ lastSessionAt: null })
    })

    test('이메일과 이름에서 찾고, 특수 문자는 글자로 찾는다', async () => {
        expect(await listIds('/api/admin/users?q=OTHER@example')).toEqual([OTHER])
        expect(await listIds(`/api/admin/users?q=${encodeURIComponent('편집')}`)).toEqual(['compare-user-editor'])
        for (const text of ['%', '_', '\\']) expect([text, await listIds(`/api/admin/users?q=${encodeURIComponent(text)}`)]).toEqual([text, []])
        expect(await listIds('/api/admin/users?q=')).toHaveLength(7)
    })

    test('역할이 없는 사용자는 user 이고, 여러 역할 중 하나로도 찾는다', async () => {
        await getHub().sql`UPDATE user SET role = 'editor,operator' WHERE id = 'compare-user-released'`
        expect(await listIds('/api/admin/users?role=user')).toEqual([BANNED, OTHER, NORMAL])
        expect(await listIds('/api/admin/users?role=editor')).toEqual(['compare-user-editor', 'compare-user-released'])
        expect(await listIds('/api/admin/users?role=operator')).toEqual(['compare-user-operator', 'compare-user-released'])
        const { data } = await list('/api/admin/users?q=released')
        expect(data[0]?.roles).toEqual(['editor', 'operator'])
    })

    test('차단 여부로 거른다. 값이 없거나 기간이 끝났으면 차단되지 않은 것이다', async () => {
        await getHub().sql`UPDATE user SET banned = NULL WHERE id = ${OTHER}`
        expect(await listIds('/api/admin/users?banned=true')).toEqual([BANNED])
        expect(await listIds('/api/admin/users?banned=false')).toEqual([
            'compare-user-operator',
            'compare-user-editor',
            'compare-user-released',
            OTHER,
            NORMAL,
            ADMIN,
        ])
    })

    test('정렬과 쪽', async () => {
        const byEmail = await listIds('/api/admin/users?sort=email&order=asc')
        expect(byEmail.slice(0, 2)).toEqual([ADMIN, BANNED])
        expect(await listIds('/api/admin/users?sort=email&order=desc')).toEqual(byEmail.toReversed())
        expect((await listIds('/api/admin/users?sort=storageUsed')).slice(0, 2)).toEqual([NORMAL, ADMIN])
        expect((await listIds('/api/admin/users?sort=name&order=asc'))[0]).toBe(OTHER)
        const pages = [await list('/api/admin/users?limit=3'), await list('/api/admin/users?limit=3&page=3')]
        expect(pages.map(({ data, pagination }) => [data.length, pagination.total, pagination.totalPages])).toEqual([
            [3, 7, 3],
            [1, 7, 3],
        ])
    })

    test('모르는 값은 거절한다', async () => {
        for (const [query, reason] of [
            ['role=king', 'invalid_value'],
            ['role=', 'invalid_value'],
            ['sort=role', 'invalid_value'],
            ['order=up', 'invalid_value'],
        ] as const) {
            const [path = ''] = query.split('=')
            expect(await readFields(`/api/admin/users?${query}`)).toEqual([400, 'VALIDATION_ERROR', [{ path, reason }]])
        }
        expect((await readFields('/api/admin/users?banned=maybe'))[0]).toBe(400)
    })
})

describe('쓴 용량', () => {
    const getHub = useHub()
    const { list, read } = createConsole(getHub)
    const readUsed = async () => (await list('/api/admin/users?q=user@example.test')).data[0]?.storageUsedBytes

    test('끝나지 않은 업로드는 하루까지만 센다', async () => {
        const upload = async (status: string, hoursAgo: number) => {
            await getHub().sql`
                UPDATE cloud_assets SET upload_status = ${status}, updated_at = ${new Date(Date.now() - hoursAgo * HOUR_MS)} WHERE id IN (4, 8)`
            return readUsed()
        }
        const uploads = 60
        for (const status of ['preparing', 'uploading']) {
            expect([status, await upload(status, 23.9)]).toEqual([status, STORED_BYTES + uploads])
            expect([status, await upload(status, 24.1)]).toEqual([status, STORED_BYTES])
        }
        expect(await upload('failed', 0)).toBe(STORED_BYTES)
        expect(await upload('ready', 1000)).toBe(STORED_BYTES + uploads)
        const quota = (await getHub().request('/api/drive/quota', { actor: 'user' })).json as { data: { used: number } }
        expect(await readUsed()).toBe(quota.data.used)
        const { usage } = (await read(`/api/admin/users/${NORMAL}`)) as { usage: { storageUsedBytes: number } }
        expect(usage.storageUsedBytes).toBe(quota.data.used)
    })

    /** The drive still counts unfinished uploads forever. This passes once its new condition is there as well. */
    test.todo('끝나지 않은 업로드가 있어도 본인이 보는 사용량과 같다', async () => {
        await getHub().sql`UPDATE cloud_assets SET upload_status = 'uploading', updated_at = '2026-04-08' WHERE id IN (4, 8)`
        const quota = (await getHub().request('/api/drive/quota', { actor: 'user' })).json as { data: { used: number } }
        expect(quota.data.used).toBe(Number(await readUsed()))
    })
})

describe('사용자 한 명', () => {
    const getHub = useHub()
    const { ask, read, readFields } = createConsole(getHub)

    test('연결된 계정과 사용량이 있고, 계정의 토큰은 없다', async () => {
        const { status, json, text } = await ask(`/api/admin/users/${NORMAL}`)
        expect(status).toBe(200)
        const { user, accounts, usage } = (json as { data: { user: Row; accounts: Row[]; usage: unknown } }).data
        expect(user).toMatchObject({
            id: NORMAL,
            roles: ['user'],
            storageUsedBytes: STORED_BYTES,
            emailVerified: true,
            updatedAt: '2026-01-03T00:00:00.000Z',
        })
        expect(accounts.find(({ id }) => id === 'compare-mail-valid')).toEqual({
            id: 'compare-mail-valid',
            providerId: 'google',
            accountId: 'google-valid',
            createdAt: '2026-08-01T00:00:00.000Z',
        })
        expect(usage).toEqual({ storageUsedBytes: STORED_BYTES, mailAccounts: 6, events: 4, assets: 7, comments: 2 })
        for (const secret of ['mail-valid-token', 'mail-valid-refresh', 'compare-session-token']) expect(text).not.toContain(secret)
    })

    test('없는 사용자는 404 다', async () => {
        expect(await readFields('/api/admin/users/nobody')).toEqual([404, 'NOT_FOUND', undefined])
        const change = { method: 'PATCH', json: { storageQuotaBytes: 1 } }
        expect(await readFields('/api/admin/users/nobody', change)).toEqual([404, 'NOT_FOUND', undefined])
    })

    test('대신 보는 세션은 최근 접속이 아니다', async () => {
        const at = new Date('2026-06-01T00:00:00Z')
        await getHub().sql`
            INSERT INTO session (id, token, user_id, expires_at, created_at, updated_at, impersonated_by)
            VALUES ('looking', 'looking', ${NORMAL}, '2036-01-01', ${at}, ${at}, ${ADMIN})`
        const { user } = (await read(`/api/admin/users/${NORMAL}`)) as { user: Row }
        expect(user.lastSessionAt).toBe('2026-01-05T00:00:00.000Z')
    })

    test('저장 한도를 바꾼다', async () => {
        for (const storageQuotaBytes of [0, 5 * 1024 ** 4]) {
            const user = await read(`/api/admin/users/${NORMAL}`, { method: 'PATCH', json: { storageQuotaBytes } })
            expect(user).toMatchObject({ id: NORMAL, storageQuotaBytes, storageUsedBytes: STORED_BYTES })
            expect(Date.now() - Date.parse(String(user.updatedAt))).toBeLessThan(HOUR_MS)
            expect((await read(`/api/admin/users/${NORMAL}`)).user).toEqual(user)
        }
    })

    test('빈 값, 음수, 정수가 아닌 한도는 거절하고 바꾸지 않는다', async () => {
        const before = await getHub().readTables()
        for (const [json, field] of [
            [{}, { path: 'storageQuotaBytes', reason: 'required' }],
            [{ storageQuotaBytes: null }, { path: 'storageQuotaBytes', reason: 'invalid_type' }],
            [{ storageQuotaBytes: '' }, { path: 'storageQuotaBytes', reason: 'invalid_type' }],
            [{ storageQuotaBytes: '100' }, { path: 'storageQuotaBytes', reason: 'invalid_type' }],
            [{ storageQuotaBytes: 1.5 }, { path: 'storageQuotaBytes', reason: 'invalid_type' }],
            [{ storageQuotaBytes: -1 }, { path: 'storageQuotaBytes', reason: 'out_of_range', limit: 0 }],
        ] as const)
            expect(await readFields(`/api/admin/users/${NORMAL}`, { method: 'PATCH', json })).toEqual([400, 'VALIDATION_ERROR', [field]])
        expect(await getHub().readTables()).toEqual(before)
    })
})

describe('마지막 관리자', () => {
    const getHub = useHub()
    const LAST_ADMIN = { message: 'The last administrator has to remain', code: 'LAST_ADMIN' }
    const manage = async (action: string, json: unknown, actor: Actor = 'admin') => {
        const response = await getHub().request(`/api/auth/admin/${action}`, { method: 'POST', actor, origin: CONSOLE_ORIGIN, json })
        return [response.status, response.json]
    }
    /** Brings back who may do what, and the sessions that a ban has ended. */
    const reset = async (changes: { other?: string; banned?: string } = {}) => {
        const { sql } = getHub()
        await sql`UPDATE user SET role = 'admin', banned = 0, ban_reason = NULL, ban_expires = NULL WHERE id = ${ADMIN}`
        await sql`UPDATE user SET role = ${changes.other ?? null}, banned = 0, ban_expires = NULL WHERE id = ${OTHER}`
        await sql`UPDATE user SET role = ${changes.banned ?? 'user'}, banned = 1, ban_expires = NULL WHERE id = ${BANNED}`
        await sql`
            INSERT IGNORE INTO session (id, token, user_id, expires_at, created_at, updated_at) VALUES
                ('compare-session-admin', ${ACTOR_SESSION_TOKEN.admin}, ${ADMIN}, '2036-01-01', '2026-01-05', '2026-01-05'),
                ('compare-session-other', ${ACTOR_SESSION_TOKEN.other}, ${OTHER}, '2036-01-01', '2026-01-05', '2026-01-05')`
    }
    const countRows = async (rows: string) => {
        const [row]: { total: number | string }[] = await getHub().sql.unsafe(`SELECT COUNT(*) AS total FROM ${rows}`)
        return Number(row?.total)
    }
    const readRoles = async () => {
        const users: { id: string; role: string | null }[] = await getHub().sql`SELECT id, role FROM user WHERE role LIKE '%admin%' ORDER BY id`
        return users.map(({ id }) => id)
    }

    test.each([
        ['set-role', { userId: ADMIN, role: 'user' }],
        ['set-role', { userId: ADMIN, role: ['editor', 'operator'] }],
        ['update-user', { userId: ADMIN, data: { role: 'editor' } }],
    ])('혼자 남은 관리자의 역할은 %s 로 뺄 수 없다: %j', async (action, json) => {
        await reset()
        const before = await getHub().readTables()
        expect(await manage(action, json)).toEqual([409, LAST_ADMIN])
        expect(await getHub().readTables()).toEqual(before)
    })

    test('DB 는 id 의 대소문자를 가리지 않으므로, 대문자로 적어도 막는다', async () => {
        await reset({ banned: 'admin' })
        const before = await getHub().readTables()
        const userId = ADMIN.toUpperCase()
        expect(await manage('set-role', { userId, role: 'user' })).toEqual([409, LAST_ADMIN])
        expect(await manage('update-user', { userId, data: { banned: true } })).toEqual([409, LAST_ADMIN])
        expect(await manage('remove-user', { userId })).toEqual([409, LAST_ADMIN])
        expect(await getHub().readTables()).toEqual(before)
    })

    test('관리자로 남는 변경과 역할이 아닌 변경은 막지 않는다', async () => {
        await reset()
        expect(await manage('set-role', { userId: ADMIN, role: ['admin', 'editor'] })).toMatchObject([200, { user: { role: 'admin,editor' } }])
        expect(await manage('update-user', { userId: ADMIN, data: { role: 'admin' } })).toMatchObject([200, { role: 'admin' }])
        expect(await manage('update-user', { userId: ADMIN, data: { name: '관리자' } })).toMatchObject([200, { name: '관리자' }])
        expect(await manage('set-role', { userId: OTHER, role: ['editor', 'operator'] })).toMatchObject([200, { user: { role: 'editor,operator' } }])
        expect(await manage('set-role', { userId: 'nobody', role: 'user' })).toMatchObject([404, { code: 'USER_NOT_FOUND' }])
        expect(await manage('set-role', { userId: ADMIN, role: 'king' })).toMatchObject([
            400,
            { code: 'YOU_ARE_NOT_ALLOWED_TO_SET_NON_EXISTENT_VALUE' },
        ])
    })

    test('다른 관리자가 있으면 뺄 수 있다', async () => {
        await reset({ other: 'editor,admin' })
        expect(await manage('set-role', { userId: ADMIN, role: 'user' })).toMatchObject([200, { user: { role: 'user' } }])
        expect(await manage('set-role', { userId: OTHER, role: 'user' }, 'other')).toEqual([409, LAST_ADMIN])
        expect(await readRoles()).toEqual([OTHER])
    })

    test('차단된 관리자는 세지 않고, 끝난 차단은 센다', async () => {
        await reset({ other: 'admin' })
        await getHub().sql`UPDATE user SET banned = 1, ban_expires = ${new Date(Date.now() + HOUR_MS)} WHERE id = ${OTHER}`
        expect(await manage('set-role', { userId: ADMIN, role: 'user' })).toEqual([409, LAST_ADMIN])
        await getHub().sql`UPDATE user SET ban_expires = ${new Date(Date.now() - HOUR_MS)} WHERE id = ${OTHER}`
        expect((await manage('set-role', { userId: ADMIN, role: 'user' }))[0]).toBe(200)
    })

    test('마지막 관리자의 끝난 차단은 기간만 바꿔서 되살릴 수 없다', async () => {
        await reset()
        await getHub().sql`UPDATE user SET banned = 1, ban_expires = ${new Date(Date.now() - HOUR_MS)} WHERE id = ${ADMIN}`
        const before = await getHub().readTables()
        const changeEnd = async (banExpires: string | null) => manage('update-user', { userId: ADMIN, data: { banExpires } })
        expect(await changeEnd(null)).toEqual([409, LAST_ADMIN])
        expect(await changeEnd(new Date(Date.now() + HOUR_MS).toISOString())).toEqual([409, LAST_ADMIN])
        expect(await getHub().readTables()).toEqual(before)
        const earlier = new Date(Date.now() - DAY_MS).toISOString()
        expect(await changeEnd(earlier)).toMatchObject([200, { banned: true, banExpires: earlier }])
    })

    test('차단된 관리자의 남은 세션으로도 마지막 관리자를 지우거나 차단할 수 없다', async () => {
        await reset({ banned: 'admin' })
        const before = await getHub().readTables()
        expect(await manage('remove-user', { userId: ADMIN }, 'banned')).toEqual([409, LAST_ADMIN])
        expect(await manage('ban-user', { userId: ADMIN }, 'banned')).toEqual([409, LAST_ADMIN])
        expect(await manage('update-user', { userId: ADMIN, data: { banned: true } }, 'banned')).toEqual([409, LAST_ADMIN])
        expect(await getHub().readTables()).toEqual(before)
    })

    test('관리자가 아닌 사용자와, 여럿 중 한 관리자는 지울 수 있다', async () => {
        await reset({ other: 'admin' })
        expect(await manage('remove-user', { userId: 'compare-user-released' })).toEqual([200, { success: true }])
        expect(await manage('remove-user', { userId: 'compare-user-released' })).toMatchObject([404, { code: 'USER_NOT_FOUND' }])
        expect(await countRows("user WHERE id = 'compare-user-released'")).toBe(0)
    })

    test.each([
        ['set-role', (userId: string) => ({ userId, role: 'user' })],
        ['update-user', (userId: string) => ({ userId, data: { role: 'user' } })],
        ['ban-user', (userId: string) => ({ userId })],
    ] as const)('두 관리자가 동시에 서로를 %s 로 빼도 한 명은 남는다', async (action, createBody) => {
        await reset({ other: 'admin' })
        const { sql } = getHub()
        // Both requests have to wait for this one, so that neither has finished when the other one begins.
        const answers = await sql.begin(async (transaction) => {
            await transaction`SELECT id FROM user FOR UPDATE`
            const answers = [manage(action, createBody(OTHER)), manage(action, createBody(ADMIN), 'other')]
            await waitForBlocked(getHub(), 2)
            return { answers }
        })
        const statuses = (await Promise.all(answers.answers)).map(([status]) => Number(status))
        expect(statuses.toSorted()).toEqual([200, 409])
        const remaining: unknown[] = await sql`SELECT id FROM user WHERE role = 'admin' AND banned = 0`
        expect(remaining).toHaveLength(1)
    })

    test('사용자를 지우는 동안에도 다른 사용자의 세션이 만들어진다', async () => {
        await reset()
        const { sql, waitFor } = getHub()
        // Neither has a session yet, and nobody comes after them, so their sessions belong in the same place of the index.
        const [visitor, removed] = ['compare-user-y', 'compare-user-z']
        for (const id of [visitor, removed]) await sql`INSERT INTO user (id, name, email) VALUES (${id}, ${id}, ${`${id}@example.test`})`
        const isVisiting = async () => (await countRows(`session WHERE user_id = '${visitor}'`)) > 0
        const { answers } = await sql.begin(async (transaction) => {
            // The removal has to wait for the first user, with everything that it has locked until then.
            await transaction`SELECT id FROM user WHERE id = ${ADMIN} FOR UPDATE`
            const removal = manage('remove-user', { userId: removed })
            await waitForBlocked(getHub(), 1)
            const visit = manage('impersonate-user', { userId: visitor })
            await waitFor(async () => (await isVisiting()) || (await countBlocked(getHub())) >= 2 || undefined)
            return { answers: [removal, visit] }
        })
        expect((await Promise.all(answers)).map(([status]) => status)).toEqual([200, 200])
        expect([await isVisiting(), await countRows(`user WHERE id = '${removed}'`)]).toEqual([true, 0])
    })
})

describe('세션 관리', () => {
    const getHub = useHub()
    const { ask, list, listIds, readFields } = createConsole(getHub)
    const EXPIRED = 'compare-session-expired'

    test('살아 있는 세션만 나오고, 지금 쓰는 세션을 표시하고, 토큰은 없다', async () => {
        const { json, text } = await ask('/api/admin/sessions')
        const { data, pagination } = json as List
        expect(pagination.total).toBe(7)
        expect(data.map(({ id }) => id)).not.toContain(EXPIRED)
        expect(data.filter(({ isCurrent }) => isCurrent).map(({ id }) => id)).toEqual(['compare-session-admin'])
        expect(data.find(({ id }) => id === 'compare-session-admin')).toEqual({
            id: 'compare-session-admin',
            userId: ADMIN,
            userEmail: 'admin@example.test',
            ipAddress: '203.0.113.1',
            userAgent: 'compare',
            impersonatedBy: null,
            createdAt: '2026-01-05T00:00:00.000Z',
            updatedAt: '2026-01-05T00:00:00.000Z',
            expiresAt: '2036-01-01T00:00:00.000Z',
            isCurrent: true,
        })
        expect(text).not.toContain('compare-session-token')
    })

    test('상태, 사용자, 이메일로 거르고 정렬한다', async () => {
        expect(await listIds('/api/admin/sessions?state=expired')).toEqual([EXPIRED])
        expect((await list('/api/admin/sessions?state=all')).pagination.total).toBe(8)
        expect(await listIds(`/api/admin/sessions?userId=${NORMAL}&sort=expiresAt&order=asc`)).toEqual([
            'compare-session-stale',
            'compare-session-user',
        ])
        expect(await listIds(`/api/admin/sessions?userId=${NORMAL}&state=all&sort=expiresAt&order=asc`)).toHaveLength(3)
        expect(await listIds('/api/admin/sessions?q=editor')).toEqual(['compare-session-editor'])
        expect(await listIds('/api/admin/sessions?q=%25')).toEqual([])
        await getHub().sql`UPDATE session SET updated_at = '2026-01-06' WHERE id = 'compare-session-operator'`
        expect((await listIds('/api/admin/sessions?sort=updatedAt'))[0]).toBe('compare-session-operator')
        for (const query of ['state=ended', 'sort=token'])
            expect(await readFields(`/api/admin/sessions?${query}`)).toMatchObject([400, 'VALIDATION_ERROR', [{ reason: 'invalid_value' }]])
    })

    test('끊은 세션으로는 아무것도 할 수 없다', async () => {
        const visit = async () => (await getHub().request('/api/calendar/groups', { actor: 'other' })).status
        expect(await visit()).toBe(200)
        const ended = await ask('/api/admin/sessions/compare-session-other', { method: 'DELETE' })
        expect([ended.status, ended.json]).toEqual([200, { success: true, data: { id: 'compare-session-other', userId: OTHER } }])
        expect(await visit()).toBe(401)
        expect((await getHub().request('/api/calendar/groups', { actor: 'user' })).status).toBe(200)
        const again = { method: 'DELETE' }
        expect(await readFields('/api/admin/sessions/compare-session-other', again)).toEqual([404, 'NOT_FOUND', undefined])
    })

    test('동시에 끊어도 한 번만 끊은 것이다', async () => {
        const id = 'compare-session-editor'
        const total = 6
        const { answers } = await getHub().sql.begin(async (transaction) => {
            await transaction`SELECT id FROM session WHERE id = ${id} FOR UPDATE`
            const answers = Array.from({ length: total }, async () => ask(`/api/admin/sessions/${id}`, { method: 'DELETE' }))
            await waitForBlocked(getHub(), total)
            return { answers }
        })
        const statuses = (await Promise.all(answers)).map(({ status }) => status)
        expect(statuses.toSorted()).toEqual([200, ...Array.from({ length: total - 1 }, () => 404)])
    })
})

describe('API 토큰 관리', () => {
    const getHub = useHub()
    const { ask, list, listIds, readFields } = createConsole(getHub)

    test('모든 사용자의 토큰이 나오고, 토큰과 해시는 없다', async () => {
        const { json, text } = await ask('/api/admin/api-tokens')
        const { data, pagination } = json as List
        expect(pagination.total).toBe(2)
        expect(data).toEqual([
            {
                id: 2,
                userId: NORMAL,
                userEmail: 'user@example.test',
                name: null,
                expiresAt: null,
                lastUsedAt: null,
                createdAt: '2026-01-06T00:00:00.000Z',
            },
            {
                id: 1,
                userId: ADMIN,
                userEmail: 'admin@example.test',
                name: '관리자 토큰',
                expiresAt: '2036-01-01T00:00:00.000Z',
                lastUsedAt: '2026-01-07T00:00:00.000Z',
                createdAt: '2026-01-06T00:00:00.000Z',
            },
        ])
        const hash = new Bun.CryptoHasher('sha256').update('api-token-admin').digest('hex')
        expect(text).not.toContain(hash.slice(0, 8))
    })

    test('이메일과 이름, 사용자, 상태로 거른다', async () => {
        await getHub().sql`
            INSERT INTO api_token (id, user_id, token, name, expires_at, created_at)
            VALUES (90, ${OTHER}, 'expired-token', '지난 토큰', '2026-01-07', '2026-01-05')`
        expect(await listIds('/api/admin/api-tokens?q=admin@')).toEqual([1])
        expect(await listIds(`/api/admin/api-tokens?q=${encodeURIComponent('토큰')}`)).toEqual([1, 90])
        expect(await listIds(`/api/admin/api-tokens?userId=${OTHER}`)).toEqual([90])
        expect(await listIds('/api/admin/api-tokens?state=active')).toEqual([2, 1])
        expect(await listIds('/api/admin/api-tokens?state=expired')).toEqual([90])
        expect(await readFields('/api/admin/api-tokens?state=all')).toEqual([400, 'VALIDATION_ERROR', [{ path: 'state', reason: 'invalid_value' }]])
        expect((await list('/api/admin/api-tokens?limit=1&page=2')).data.map(({ id }) => id)).toEqual([1])
    })

    test('폐기하면 그 사용자의 목록에서 사라진다', async () => {
        const listOwn = async () => ((await getHub().request('/api/auth/token', { actor: 'user' })).json as { data: Row[] }).data
        expect((await listOwn()).map(({ id }) => id)).toEqual([2])
        const revoked = await ask('/api/admin/api-tokens/2', { method: 'DELETE' })
        expect([revoked.status, revoked.json]).toEqual([200, { success: true, data: { id: 2 } }])
        expect(await listOwn()).toEqual([])
        expect(await readFields('/api/admin/api-tokens/2', { method: 'DELETE' })).toEqual([404, 'NOT_FOUND', undefined])
    })
})

describe('내 API 토큰', () => {
    const getHub = useHub()
    type Issued = { id: number; token: string; name: string | null; createdAt: string; expiresAt: string }
    const issue = async (json: unknown, actor: Actor = 'user') => getHub().request('/api/auth/token', { method: 'POST', actor, json })
    const listOwn = async (actor: Actor = 'user') => ((await getHub().request('/api/auth/token', { actor })).json as { data: Row[] }).data
    const remove = async (id: number | string, actor: Actor = 'user') => getHub().request(`/api/auth/token/${id}`, { method: 'DELETE', actor })

    test('목록에 만료가 있고, 만료가 없으면 null 이다', async () => {
        expect(await listOwn()).toEqual([{ id: 2, name: null, createdAt: '2026-01-06T00:00:00.000Z', lastUsedAt: null, expiresAt: null }])
        expect((await listOwn('admin'))[0]?.expiresAt).toBe('2036-01-01T00:00:00.000Z')
    })

    test.each([
        [{}, 90, null],
        [{ name: '하루', expiresInDays: 1 }, 1, '하루'],
        [{ name: '가'.repeat(100), expiresInDays: 365 }, 365, '가'.repeat(100)],
    ])('발급한 것과 목록이 같고, 토큰은 해시로만 저장한다: %j', async (json, days, name) => {
        const response = await issue(json)
        expect(response.status).toBe(200)
        expect(response.headers.get('cache-control')).toBe('private, no-store')
        const { token, ...issued } = (response.json as { data: Issued }).data
        expect(token).toMatch(/^[0-9a-f]{64}$/)
        expect(issued.name).toBe(name)
        expect(Date.parse(issued.expiresAt) - Date.parse(issued.createdAt)).toBe(days * DAY_MS)
        expect((await listOwn()).at(-1)).toEqual({ ...issued, lastUsedAt: null })
        const rows: { token: string }[] = await getHub().sql`SELECT token FROM api_token WHERE id = ${issued.id}`
        expect(rows).toEqual([{ token: new Bun.CryptoHasher('sha256').update(token).digest('hex') }])
    })

    test('만료와 이름의 범위를 벗어나면 거절한다', async () => {
        const before = await getHub().readTables()
        for (const [json, field] of [
            [{ expiresInDays: 0 }, { path: 'expiresInDays', reason: 'out_of_range', limit: 1 }],
            [{ expiresInDays: 366 }, { path: 'expiresInDays', reason: 'out_of_range', limit: 365 }],
            [{ expiresInDays: '1' }, { path: 'expiresInDays', reason: 'invalid_type' }],
            [{ name: '' }, { path: 'name', reason: 'too_short', limit: 1 }],
            [{ name: '가'.repeat(101) }, { path: 'name', reason: 'too_long', limit: 100 }],
        ] as const) {
            const response = await issue(json)
            expect([response.status, (response.json as Failure).error.fields]).toEqual([400, [field]])
        }
        expect(await getHub().readTables()).toEqual(before)
    })

    test('남의 것과 없는 것은 404 이고, 두 번째 폐기도 404 다', async () => {
        const before = await getHub().readTables()
        expect((await remove(1)).status).toBe(404)
        expect((await remove(987654)).status).toBe(404)
        expect((await remove('abc')).status).toBe(400)
        expect(await getHub().readTables()).toEqual(before)
        const { id, token } = ((await issue({ name: '지울 토큰' })).json as { data: Issued }).data
        const removed = await remove(id)
        expect([removed.status, removed.json]).toEqual([200, { success: true, data: { deleted: true } }])
        expect([(await remove(id)).status, ((await remove(id)).json as Failure).error.code]).toEqual([404, 'NOT_FOUND'])
        const byToken = await getHub().request('/api/auth/token', { method: 'DELETE', actor: 'user', json: { token } })
        expect([byToken.status, byToken.json]).toEqual([200, { success: true, data: { deleted: true } }])
    })
})

describe('API 토큰의 개수', () => {
    const getHub = useHub()
    const MAX_TOKENS = 20
    const issue = async (actor: Actor = 'other') => {
        const { status, json } = await getHub().request('/api/auth/token', { method: 'POST', actor, json: {} })
        return status === 200 ? 'issued' : (json as Failure).error.code
    }
    const countAll = async () => {
        const [row]: { total: number | string }[] = await getHub().sql`SELECT COUNT(*) AS total FROM api_token WHERE user_id = ${OTHER}`
        return Number(row?.total)
    }
    const submit = async (path: string) => {
        const form = new URLSearchParams({ _csrf: createCsrfToken('other') }).toString()
        const headers = { 'content-type': 'application/x-www-form-urlencoded' }
        return (await getHub().request(path, { method: 'POST', actor: 'other', body: form, headers })).headers.get('location')
    }

    test('동시에 발급해도 사용자마다 20개까지다', async () => {
        for (let index = 0; index < MAX_TOKENS - 2; index += 1) expect(await issue()).toBe('issued')
        // Every request has to wait here, so that none of them sees what another one has added.
        const { answers } = await getHub().sql.begin(async (transaction) => {
            await transaction`SELECT id FROM user WHERE id = ${OTHER} FOR UPDATE`
            const answers = Array.from({ length: 5 }, async () => issue())
            await waitForBlocked(getHub(), 5)
            return { answers }
        })
        const outcomes = await Promise.all(answers)
        expect(outcomes.toSorted()).toEqual([...Array.from({ length: 3 }, () => 'CREDENTIAL_LIMIT_EXCEEDED'), 'issued', 'issued'])
        expect(await countAll()).toBe(MAX_TOKENS)
    })

    test('한도를 채워도 다른 사용자는 발급하고, 지우면 다시 발급한다', async () => {
        expect(await countAll()).toBe(MAX_TOKENS)
        const refused = await getHub().request('/api/auth/token', { method: 'POST', actor: 'other', json: {} })
        expect([refused.status, refused.json]).toEqual([
            400,
            { success: false, error: { code: 'CREDENTIAL_LIMIT_EXCEEDED', message: '발급할 수 있는 개수를 초과했습니다' } },
        ])
        expect(await issue('user')).toBe('issued')
        const [oldest]: { id: number }[] = await getHub().sql`SELECT id FROM api_token WHERE user_id = ${OTHER} ORDER BY id LIMIT 1`
        expect((await getHub().request(`/api/auth/token/${oldest?.id}`, { method: 'DELETE', actor: 'other' })).status).toBe(200)
        expect(await issue()).toBe('issued')
    })

    test('hub 의 화면도 한도를 지키고, 없는 것을 지워도 전처럼 끝난다', async () => {
        expect(await submit('/manage/tokens')).toBe('/manage/tokens?flash=err&code=conflict')
        expect(await submit('/manage/tokens/987654/delete')).toBe('/manage/tokens?flash=ok')
        const [oldest]: { id: number }[] = await getHub().sql`SELECT id FROM api_token WHERE user_id = ${OTHER} ORDER BY id LIMIT 1`
        expect(await submit(`/manage/tokens/${oldest?.id}/delete`)).toBe('/manage/tokens?flash=ok')
        expect(await countAll()).toBe(MAX_TOKENS - 1)
        expect(await submit('/manage/tokens')).toBe('/manage/tokens')
        expect(await countAll()).toBe(MAX_TOKENS)
    })
})
