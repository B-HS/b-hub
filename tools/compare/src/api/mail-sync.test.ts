import { beforeAll, describe, expect, test } from 'bun:test'
import { MAIL_UPSTREAM } from '../cases/mail'
import type { Actor } from '../session'
import { startImapServer, useImapServer } from './imap-server'
import { createCalls } from './mail-calls'
import { CONSOLE_ORIGIN } from './request'
import { useHub } from './server'

const SYNC = '/api/mail/sync'
const ADMIN = '/api/mail/admin'
const GMAIL = 1
const SERVER = 2
const WITHOUT_PASSWORD = 3
const MINUTE = 60_000

type Status = {
    accountId: number
    historicalSync: { status: string; syncedCount: number } | null
    latestLog: { id: number } | null
    errorMessage: string | null
    folderId: number | null
    lastBatchAt: string | null
    hasMore: boolean
}
type Summary = { added: number; updated: number; deleted: number; isSkipped: boolean }
type Counts = { messagesAdded: number; messagesUpdated: number; messagesDeleted: number }
type Log = Counts & { id: number; accountId: number; status: string; errorMessage: string | null; userId?: string }
type Session = { id: number; isStalled: boolean; status: string }

describe('지금 동기화', () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    const getServer = useImapServer(getHub, { INBOX: 3, Trash: 0 })
    const { get, post, manage } = createCalls(getHub)
    const readLock = async (id: number) => {
        const [row]: { last_sync_status: string }[] = await getHub().sql`SELECT last_sync_status FROM mail_accounts WHERE id = ${id}`
        return row?.last_sync_status
    }
    const waitUntilDone = async (id: number) => getHub().waitFor(async () => ((await readLock(id)) === 'running' ? undefined : readLock(id)))

    test('동시에 두 번 부르면 하나만 건너뛴다', async () => {
        const release = getServer().hold(/^LOGIN/)
        const first = post<Summary>(SYNC, { accountId: SERVER })
        await getHub().waitFor(async () => ((await readLock(SERVER)) === 'running' ? true : undefined))
        const second = await post<Summary>(SYNC, { accountId: SERVER })
        expect(second).toMatchObject({ status: 200, data: { added: 0, updated: 0, deleted: 0, isSkipped: true } })
        const administrator = await manage(`/accounts/${SERVER}/sync`, 'POST')
        expect(administrator).toMatchObject({ status: 202, data: { accountId: SERVER, state: 'already-running' } })
        release()
        expect(await first).toMatchObject({ status: 200, data: { added: 3, isSkipped: false } })
        const logs = await get<Log[]>(`${SYNC}/logs?accountId=${SERVER}`)
        expect(logs.total).toBe(1)
    })

    test('새 메일이 없을 때는 건너뛴 것이 아니다', async () => {
        expect(await post<Summary>(SYNC, { accountId: SERVER })).toMatchObject({ status: 200, data: { added: 0, isSkipped: false } })
    })

    test('관리자의 요청은 끝나기를 기다리지 않는다', async () => {
        const release = getServer().hold(/^LOGIN/)
        const started = await manage(`/accounts/${SERVER}/sync`, 'POST')
        expect(started).toMatchObject({ status: 202, data: { accountId: SERVER, state: 'started' } })
        expect(await readLock(SERVER)).toBe('running')
        release()
        expect(await waitUntilDone(SERVER)).toBe('success')
        expect((await manage('/accounts/999/sync', 'POST')).code).toBe('MAIL_ACCOUNT_NOT_FOUND')
    })

    test('배경에서 실패한 이유는 기록에 남고, 다시 동기화할 수 있다', async () => {
        getServer().refuse(/^EXAMINE/)
        expect((await manage(`/accounts/${SERVER}/sync`, 'POST')).status).toBe(202)
        expect(await waitUntilDone(SERVER)).toBe('error')
        const { data } = await manage<Log[]>(`/sync-logs?accountId=${SERVER}&status=error`)
        expect(data).toMatchObject([{ status: 'error', errorMessage: 'refused' }])
        expect((await get<Status>(`${SYNC}/status?accountId=${SERVER}`)).data.errorMessage).toBe('refused')
        getServer().refuse()
        expect(await post<Summary>(SYNC, { accountId: SERVER })).toMatchObject({ status: 200, data: { isSkipped: false } })
        expect((await get<Status>(`${SYNC}/status?accountId=${SERVER}`)).data.errorMessage).toBeNull()
    })

    test('폴더 하나만 실패하면 다른 폴더에서 저장한 수가 기록에 남는다', async () => {
        await getHub().sql`UPDATE mail_folders SET sync_cursor = NULL WHERE account_id = ${SERVER}`
        await getHub().sql`DELETE FROM mail_messages WHERE account_id = ${SERVER} ORDER BY id LIMIT 1`
        getServer().refuse(/^EXAMINE "Trash"/)
        expect(await post(SYNC, { accountId: SERVER })).toMatchObject({ status: 502, code: 'MAIL_PROVIDER_ERROR' })
        getServer().refuse()
        const record = { status: 'error', errorMessage: 'refused', messagesAdded: 1, messagesUpdated: 2, messagesDeleted: 0 }
        expect((await get<Log[]>(`${SYNC}/logs?accountId=${SERVER}`)).data[0]).toMatchObject(record)
        expect((await manage<Log[]>(`/sync-logs?accountId=${SERVER}`)).data[0]).toMatchObject(record)
        expect((await get(`/api/mail/messages?accountId=${SERVER}`)).total).toBe(3)
    })

    test('서버가 아주 긴 글을 예고하면 기다리지 않고 끝낸다', async () => {
        const start = Date.now()
        const reason = 'the answer of the mail server cannot be read'
        for (const [command, line] of [
            ['LOGIN', '* LIST () "/" {500000000}'],
            ['LIST', '* LIST () "/" {65537}'],
            ['UID SEARCH', '* 1 FETCH (UID 1 BODY[] {500000000}'],
        ] as const) {
            getServer().interject(new RegExp(`^${command}`), line)
            expect(await post(SYNC, { accountId: SERVER })).toMatchObject({ status: 502, code: 'MAIL_PROVIDER_ERROR' })
            expect((await get<Status>(`${SYNC}/status?accountId=${SERVER}`)).data.errorMessage).toBe(reason)
        }
        getServer().interject()
        expect(Date.now() - start).toBeLessThan(3000)
        expect((await post(SYNC, { accountId: SERVER })).status).toBe(200)
    })

    test('큰 메일과 첨부, 예고처럼 보이는 글이 든 메일은 받는다', async () => {
        const { sql, request } = getHub()
        const text = `{999999999}\r\n* LIST () "/" {999999999}\r\n${'a'.repeat(300_000)}`
        getServer().setText(text)
        await sql`UPDATE mail_folders SET sync_cursor = NULL WHERE account_id = ${SERVER}`
        await sql`DELETE FROM mail_messages WHERE account_id = ${SERVER}`
        expect(await post<Summary>(SYNC, { accountId: SERVER })).toMatchObject({ status: 200, data: { added: 3 } })
        getServer().setText()
        const rows: { id: number; body_text: string }[] = await sql`SELECT id, body_text FROM mail_messages WHERE account_id = ${SERVER} ORDER BY uid`
        const withoutReturns = (body: string) => body.replaceAll('\r', '').trim()
        expect(rows.map(({ body_text: body }) => withoutReturns(body))).toEqual([1, 2, 3].map((uid) => `Body ${uid}\n${withoutReturns(text)}`))

        const id = rows[0]?.id ?? 0
        await sql`INSERT INTO mail_attachments (id, message_id, remote_attachment_id, filename) VALUES (100, ${id}, '2', 'memo.txt')`
        const file = await request(`/api/mail/messages/${id}/attachments/100`, { actor: 'user' })
        expect([file.status, file.text]).toEqual([200, '메모'])
    })

    test('그 계정의 폴더가 아니면 404 이고 아무것도 남기지 않는다', async () => {
        const before = await getHub().readTables()
        for (const folderId of [1, 6, 12, 99_999]) {
            const refused = await post(SYNC, { accountId: SERVER, folderId })
            expect(refused).toMatchObject({ status: 404, code: 'MAIL_FOLDER_NOT_FOUND' })
        }
        expect(await getHub().readTables()).toEqual(before)
        expect((await post(SYNC, { accountId: SERVER, folderId: 7 })).status).toBe(200)
    })

    test('저장하지 못한 이유는 DB 의 문장 없이 알린다', async () => {
        getServer().setDate('Wed, 1 Jun 2150 09:00:00 +0000')
        await getHub().sql`UPDATE mail_folders SET sync_cursor = NULL WHERE account_id = ${SERVER}`
        await getHub().sql`DELETE FROM mail_messages WHERE account_id = ${SERVER}`
        expect(await post(SYNC, { accountId: SERVER })).toMatchObject({ status: 502, code: 'MAIL_PROVIDER_ERROR' })
        getServer().setDate()
        const reason = 'the messages could not be stored'
        expect((await get<Status>(`${SYNC}/status?accountId=${SERVER}`)).data.errorMessage).toBe(reason)
        expect((await get<Log[]>(`${SYNC}/logs?accountId=${SERVER}`)).data[0]?.errorMessage).toBe(reason)
        expect((await manage<Log[]>(`/sync-logs?accountId=${SERVER}`)).data[0]?.errorMessage).toBe(reason)
        const [stored]: { error_message: string }[] = await getHub().sql`SELECT error_message FROM mail_sync_logs ORDER BY id DESC LIMIT 1`
        expect(stored?.error_message).toBe(reason)
        expect((await post(SYNC, { accountId: SERVER })).status).toBe(200)
    })

    test('비밀번호가 없는 계정은 시작하지 않는다', async () => {
        expect(await manage(`/accounts/${WITHOUT_PASSWORD}/sync`, 'POST')).toMatchObject({ status: 401, code: 'MAIL_CREDENTIALS_INVALID' })
        expect(await readLock(WITHOUT_PASSWORD)).toBe('pending')
    })
})

describe('동기화하는 동안 연결이 바뀌면', () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    /** One of its folders is not known here yet. */
    const getServer = useImapServer(getHub, { INBOX: 3, Trash: 2, Alt: 1 })
    const { get, post, send } = createCalls(getHub)
    const credentials = { username: 'me', password: 'compare-password' }
    const readSubjects = async () => {
        const rows: { subject: string }[] = await getHub().sql`SELECT subject FROM mail_messages WHERE account_id = ${SERVER} ORDER BY id`
        return rows.map(({ subject }) => subject)
    }

    test.each([
        [SYNC, 'LIST'],
        [`${SYNC}/historical`, 'UID FETCH'],
    ])('옛 메일함의 메일을 저장하지 않는다: %s', async (path, awaited) => {
        const other = startImapServer({ Neu: 1 })
        const release = getServer().hold(new RegExp(`^${awaited}`))
        getServer().takeCommands()
        const running = post(path, { accountId: SERVER })
        await getHub().waitFor(async () =>
            getServer()
                .listCommands()
                .some((command) => command.startsWith(awaited))
                ? true
                : undefined,
        )
        const changed = await send('PATCH', `/api/mail/accounts/${SERVER}/connection`, { imapPort: other.port, credentials })
        expect(changed.status).toBe(200)
        release()
        expect(await running).toMatchObject({ status: 502, code: 'MAIL_PROVIDER_ERROR' })
        expect(await readSubjects()).toEqual([])
        expect(await post<Summary>(SYNC, { accountId: SERVER })).toMatchObject({ status: 200, data: { added: 1 } })
        expect(await readSubjects()).toEqual(['Neu 1'])
        const folders = await get<{ remoteFolderId: string }[]>(`/api/mail/folders?accountId=${SERVER}`)
        expect(folders.data.map(({ remoteFolderId }) => remoteFolderId)).toEqual(['Neu'])
        expect((await get<Status>(`${SYNC}/status?accountId=${SERVER}`)).data).toMatchObject({ errorMessage: null, hasMore: false })
        await send('PATCH', `/api/mail/accounts/${SERVER}/connection`, { imapPort: getServer().port, credentials })
        other.stop()
    })
})

describe('꺼진 계정', () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    const { post, manage } = createCalls(getHub)
    const inactive = { status: 409, code: 'MAIL_ACCOUNT_INACTIVE' }
    const to = [{ address: 'a@example.test' }]

    test('동기화하지도 보내지도 않지만, 읽음 표시는 메일 서버에 남긴다', async () => {
        expect(await manage(`/accounts/${GMAIL}`, 'PATCH', { isActive: false })).toMatchObject({ status: 200, data: { id: GMAIL, isActive: false } })
        const before = await getHub().readTables()
        getHub().takeUpstreamRequests()
        for (const answer of [
            await post(SYNC, { accountId: GMAIL }),
            await post(`${SYNC}/historical`, { accountId: GMAIL }),
            await post('/api/mail/messages/send', { accountId: GMAIL, to, subject: '제목' }),
            await manage(`/accounts/${GMAIL}/sync`, 'POST'),
        ])
            expect(answer).toMatchObject(inactive)
        for (const answer of [await post('/api/mail/messages/1/reply', { bodyText: '답' }), await post('/api/mail/messages/1/forward', { to })])
            expect(answer).toMatchObject(inactive)
        expect(await getHub().readTables()).toEqual(before)
        expect(getHub().takeUpstreamRequests()).toEqual([])
        expect((await post('/api/mail/messages/star', { messageIds: [1] })).status).toBe(200)
        expect(getHub().takeUpstreamRequests()).toHaveLength(1)
    })

    test('다시 켜면 동기화한다', async () => {
        expect((await manage(`/accounts/${GMAIL}`, 'PATCH', { isActive: true })).data).toEqual({ id: GMAIL, isActive: true })
        expect(await post<Summary>(SYNC, { accountId: GMAIL, folderId: 2 })).toMatchObject({ status: 200, data: { isSkipped: false } })
    })

    test('없는 계정과 잘못된 값', async () => {
        expect(await manage('/accounts/999', 'PATCH', { isActive: true })).toMatchObject({ status: 404, code: 'MAIL_ACCOUNT_NOT_FOUND' })
        for (const body of [{}, { isActive: 'yes' }, { isActive: null }]) expect((await manage(`/accounts/${GMAIL}`, 'PATCH', body)).status).toBe(400)
    })
})

describe('동기화 상태', () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    const { get, post, manage } = createCalls(getHub)
    const readStatus = async (accountId: number, actor: Actor = 'user') => (await get<Status>(`${SYNC}/status?accountId=${accountId}`, actor)).data

    test('오래 멈춘 작업을 조회해도 이어받을 수 있다', async () => {
        const before = await getHub().readTables()
        expect(await readStatus(GMAIL)).toMatchObject({
            historicalSync: null,
            latestLog: { id: 2 },
            errorMessage: null,
            folderId: 1,
            lastBatchAt: '2026-08-01T00:00:00.000Z',
            hasMore: true,
        })
        await get(`${SYNC}/status`)
        await manage<Session[]>('/sync-sessions')
        await getHub().request(`/manage/mail/sync?accountId=${GMAIL}`, { actor: 'user' })
        expect(await getHub().readTables()).toEqual(before)

        getHub().takeUpstreamRequests()
        const resumed = await post(`${SYNC}/historical`, { accountId: GMAIL, folderId: 1, batchSize: 10 })
        expect(resumed).toMatchObject({ status: 200, data: { sessionId: 1, syncedSoFar: 101, cursor: 'page-3', hasMore: true } })
        expect(getHub().takeUpstreamRequests()[0]).toContain('pageToken=page-2')
        expect(await readStatus(GMAIL)).toMatchObject({ historicalSync: { status: 'paused', syncedCount: 101 }, folderId: 1, hasMore: true })

        const finished = await post(`${SYNC}/historical`, { accountId: GMAIL, folderId: 1, batchSize: 10 })
        expect(finished).toMatchObject({ status: 200, data: { sessionId: 1, syncedSoFar: 102, hasMore: false } })
        expect(await readStatus(GMAIL)).toMatchObject({ historicalSync: null, folderId: null, lastBatchAt: null, hasMore: false })
    })

    test('30분까지는 진행 중이고, 넘기면 멈춘 것이다', async () => {
        const setAge = async (milliseconds: number, status: string) => {
            const at = new Date(Date.now() - milliseconds)
            await getHub().sql`UPDATE mail_sync_sessions SET last_batch_at = ${at}, started_at = '2026-01-01', status = ${status} WHERE id = 2`
            const [session] = (await manage<Session[]>('/sync-sessions?accountId=7')).data
            const { historicalSync, hasMore } = await readStatus(7, 'admin')
            return [session?.isStalled, historicalSync !== null, hasMore]
        }
        expect(await setAge(30 * MINUTE - 5000, 'paused')).toEqual([false, true, true])
        expect(await setAge(30 * MINUTE + 1000, 'paused')).toEqual([true, false, true])
        expect(await setAge(30 * MINUTE - 5000, 'running')).toEqual([false, true, true])
        expect(await setAge(30 * MINUTE + 1000, 'running')).toEqual([true, false, false])
        expect(await setAge(30 * MINUTE + 1000, 'completed')).toEqual([false, false, false])
    })

    test('계정을 정하지 않으면 내 계정 모두를 순서대로 준다', async () => {
        const { status, data } = await get<Status[]>(`${SYNC}/status`)
        expect([status, data.map(({ accountId }) => accountId)]).toEqual([200, [2, 1, 3, 4, 5, 6]])
        expect(data[1]).toEqual(await readStatus(GMAIL))
        expect((await get<Status[]>(`${SYNC}/status`, 'editor')).data).toEqual([])
    })

    test('남의 계정과 잘못된 번호', async () => {
        for (const path of [`${SYNC}/status?accountId=7`, `${SYNC}/logs?accountId=7`, `${SYNC}/logs?accountId=999`])
            expect(await get(path)).toMatchObject({ status: 404, code: 'MAIL_ACCOUNT_NOT_FOUND' })
        for (const path of [`${SYNC}/status?accountId=0`, `${SYNC}/status?accountId=`, `${SYNC}/logs?accountId=0`])
            expect((await get(path)).status).toBe(400)
    })
})

describe('지난 메일 받기의 한도', () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    const { post } = createCalls(getHub)

    test('동기화와 따로 1분에 120번까지다', async () => {
        const ask = async () => post(`${SYNC}/historical`, { accountId: 0 })
        const answers = await Promise.all(Array.from({ length: 120 }, ask))
        expect(new Set(answers.map(({ status }) => status))).toEqual(new Set([400]))
        expect(await ask()).toMatchObject({ status: 429, code: 'RATE_LIMIT_EXCEEDED' })
        expect((await post(SYNC, { accountId: 0 })).status).toBe(400)
        expect((await post(`${SYNC}/historical`, { accountId: 0 }, 'other')).status).toBe(400)
    })

    test('관리자의 동기화, 연결 확인과 변경은 1분에 20번까지다', async () => {
        const { request } = getHub()
        for (const [method, path, actor] of [
            ['POST', `${ADMIN}/accounts/999/sync`, 'admin'],
            ['POST', '/api/mail/accounts/test', 'user'],
            ['PATCH', '/api/mail/accounts/999/connection', 'user'],
        ] as const) {
            const ask = async () => (await request(path, { method, actor, origin: CONSOLE_ORIGIN, json: {} })).status
            const answers = await Promise.all(Array.from({ length: 20 }, ask))
            expect(answers).not.toContain(429)
            expect(await ask()).toBe(429)
        }
        const saved = await request('/api/mail/accounts/999/test', { method: 'POST', actor: 'user' })
        expect(saved.status).toBe(429)
    })
})

describe('지메일에 닿지 않을 때', () => {
    const getHub = useHub({ environment: { UPSTREAM_ORIGIN: 'http://127.0.0.1:1' } })
    const { get, post, manage } = createCalls(getHub)

    test('hub 가 부른 주소를 알리지 않는다', async () => {
        expect(await post(SYNC, { accountId: GMAIL })).toMatchObject({ status: 502, code: 'MAIL_PROVIDER_ERROR' })
        const reason = 'the mail service does not answer'
        expect((await get<Status>(`${SYNC}/status?accountId=${GMAIL}`)).data.errorMessage).toBe(reason)
        expect((await manage<{ lastError: string }>(`/accounts/${GMAIL}`)).data.lastError).toBe(reason)
        const tested = await post(`/api/mail/accounts/${GMAIL}/test`)
        expect(tested.data).toMatchObject({ success: false, error: reason, imap: { error: reason }, smtp: { error: reason } })
    })
})

describe('기록', () => {
    const getHub = useHub()
    const { get, manage } = createCalls(getHub)
    const idsOf = (logs: { id: number }[]) => logs.map(({ id }) => id)

    beforeAll(async () => {
        const { sql } = getHub()
        await sql`UPDATE mail_accounts SET imap_host = 'mail.example.com', smtp_host = 'smtp.example.com' WHERE id = 2`
        await sql`
            INSERT INTO mail_sync_logs (id, account_id, sync_type, status, folder_id, error_message, created_at) VALUES
                (11, 2, 'folder', 'error', 7, 'MAIL.example.com:993 at 10.0.0.3 closed (mx1.mail.example.com)', '2026-08-03 23:59:59.999'),
                (12, 3, 'incremental', 'error', NULL, 'imap.naver.com does not answer', '2026-08-04 00:00:00'),
                (13, 7, 'incremental', 'success', NULL, NULL, '2026-08-05 00:00:00'),
                (14, 7, 'incremental', 'running', NULL, NULL, '2026-08-05 00:00:00')`
    })

    test('관리자는 모두의 기록을 최근 것부터 본다', async () => {
        const { status, data, total } = await manage<Log[]>('/sync-logs')
        expect([status, total, idsOf(data)]).toEqual([200, 6, [14, 13, 12, 11, 2, 1]])
        expect(data[4]).toEqual({
            id: 2,
            accountId: 1,
            accountEmail: 'me@gmail.test',
            userId: 'compare-user-normal',
            userEmail: 'user@example.test',
            folderId: 1,
            folderName: 'INBOX',
            syncType: 'folder',
            status: 'success',
            messagesAdded: 1,
            messagesUpdated: 2,
            messagesDeleted: 3,
            durationMs: 40,
            errorMessage: null,
            startedAt: '2026-08-02T00:00:00.000Z',
            completedAt: '2026-08-02T00:00:01.000Z',
            createdAt: '2026-08-02T00:00:00.000Z',
        } as unknown as Log)
    })

    test.each([
        ['accountId=7', [14, 13]],
        ['userId=compare-user-admin', [14, 13]],
        ['userId=nobody', []],
        ['status=error', [12, 11, 1]],
        ['syncType=folder', [11, 2]],
        ['syncType=historical', []],
        ['from=2026-08-04', [14, 13, 12]],
        ['to=2026-08-03', [11, 2, 1]],
        ['from=2026-08-02&to=2026-08-04T00:00:00Z', [12, 11, 2]],
        ['status=error&accountId=1&syncType=incremental', [1]],
        ['limit=2&page=2', [12, 11]],
        ['page=99', []],
    ])('조건: %s', async (query, expected) => {
        expect(idsOf((await manage<Log[]>(`/sync-logs?${query}`)).data)).toEqual(expected)
    })

    test.each(['/sync-logs', '/sync-sessions'])('DB 가 모르는 연도는 받지 않는다: %s', async (path) => {
        for (const [query, expected] of [
            ['from=0000-01-01&to=9999-12-31', 200],
            ['to=9999-12-31T23:59:59Z', 200],
            ['from=%2B10000-01-01', 400],
            ['from=%2B262142-01-01', 400],
            ['from=-0001-12-31', 400],
            ['to=%2B10000-01-01', 400],
            ['to=9999-12-31T23:59:59-01:00', 400],
        ] as const)
            expect([query, (await manage(`${path}?${query}`)).status]).toEqual([query, expected])
        expect(await manage(`${path}?from=%2B10000-01-01`)).toMatchObject({ fields: [{ path: 'from', reason: 'invalid_format' }] })
    })

    test.each(['status=paused', 'status=', 'syncType=full', 'accountId=0', 'from=yesterday', 'to=2026-02-30', 'limit=201', 'page=-1', 'userId='])(
        '받지 않는 조건: %s',
        async (query) => {
            expect((await manage(`/sync-logs?${query}`)).status).toBe(400)
        },
    )

    test('한 번에 200개까지 준다', async () => {
        expect((await manage('/sync-logs?limit=200')).status).toBe(200)
        expect((await get(`${SYNC}/logs?limit=200`)).status).toBe(200)
        expect((await get(`${SYNC}/logs?limit=201`)).status).toBe(400)
    })

    test('관리자에게는 메일 서버의 주소를 가리고, 주인에게는 내부 주소만 가린다', async () => {
        const [byName, byChoice] = (await manage<Log[]>('/sync-logs?status=error')).data
        expect(byName?.errorMessage).toBe('[redacted] does not answer')
        expect(byChoice?.errorMessage).toBe('[redacted]:993 at [redacted] closed ([redacted])')
        const { data } = await manage<{ id: number; lastError: string | null }[]>('/accounts')
        expect(data.find(({ id }) => id === 2)?.lastError).toBe('[redacted]:993 at [redacted] closed ([redacted])')
        const own = await get<Log[]>(`${SYNC}/logs?accountId=2`)
        const shown = 'MAIL.example.com:993 at [redacted] closed (mx1.mail.example.com)'
        expect(own.data[0]?.errorMessage).toBe(shown)
        expect((await get<Status>(`${SYNC}/status?accountId=2`)).data.errorMessage).toBe(shown)
        expect((await get<Status[]>(`${SYNC}/status`)).data.find(({ accountId }) => accountId === 2)?.errorMessage).toBe(shown)
    })

    test('원본 서버가 남긴 기록에서 SQL 과 메일의 내용은 아무에게도 보이지 않는다', async () => {
        const { sql } = getHub()
        const values = 'params: 2,6,인사 평가 결과,<p>비밀 본문</p>,boss@example.com'
        const query = `Failed query: insert into \`mail_messages\` (\`subject\`) values (?)\n${values}`
        await sql`
            INSERT INTO mail_sync_logs (id, account_id, sync_type, status, error_message, created_at) VALUES
                (31, 5, 'incremental', 'error', ${query}, '2026-09-01'),
                (32, 5, 'incremental', 'error', 'connect ECONNREFUSED 2606:4700::1111:993', '2026-09-02'),
                (33, 5, 'incremental', 'error', ${`Lock wait timeout exceeded; try restarting transaction: ${query}`}, '2026-09-03')`
        const reason = 'the messages could not be stored'
        const reasonsOf = (logs: Log[]) => logs.map(({ errorMessage }) => errorMessage)
        const all = await manage<Log[]>('/sync-logs?accountId=5')
        expect(reasonsOf(all.data)).toEqual([reason, 'connect ECONNREFUSED [redacted]', reason])
        const own = await get<Log[]>(`${SYNC}/logs?accountId=5`)
        expect(reasonsOf(own.data)).toEqual([reason, 'connect ECONNREFUSED 2606:4700::1111:993', reason])
        expect((await manage<{ lastError: string }>('/accounts/5')).data.lastError).toBe(reason)
        expect((await get<Status>(`${SYNC}/status?accountId=5`)).data.errorMessage).toBe(reason)
        await sql`DELETE FROM mail_sync_logs WHERE account_id = 5`
    })

    test('전에 남은 기록에서도 hub 안의 일과 남의 폴더 이름은 보이지 않는다', async () => {
        const { sql } = getHub()
        await sql`UPDATE mail_folders SET name = '비밀' WHERE id IN (6, 12)`
        await sql`
            INSERT INTO mail_sync_logs (id, account_id, sync_type, status, folder_id, error_message, created_at) VALUES
                (21, 4, 'folder', 'error', 6, 'error returned from database: 1292 (22007): Incorrect datetime value', '2026-09-01'),
                (22, 4, 'folder', 'error', 12, 'error sending request for url (http://gateway.example:1/labels)', '2026-09-02'),
                (23, 4, 'folder', 'error', NULL, 'only valid for DnsName("*.shared.example") or DnsName("mx7.shared.example")', '2026-09-03')`
        await sql`INSERT INTO mail_sync_sessions (account_id, folder_id, sync_type, status) VALUES (4, 6, 'historical', 'error')`
        const [database, request] = ['the messages could not be stored', 'error sending request']
        const describeLogs = (logs: { errorMessage: string | null; folderName?: string | null }[]) =>
            logs.map(({ errorMessage, folderName }) => [errorMessage, folderName])
        expect(describeLogs((await get<Log[]>(`${SYNC}/logs?accountId=4`)).data)).toEqual([
            ['only valid for DnsName("*.shared.example") or DnsName("mx7.shared.example")', null],
            [request, null],
            [database, null],
        ])
        expect(describeLogs((await manage<Log[]>('/sync-logs?accountId=4')).data)).toEqual([
            ['only valid for DnsName("[redacted]") or DnsName("[redacted]")', null],
            [request, null],
            [database, null],
        ])
        expect((await manage<object[]>('/sync-sessions?accountId=4')).data).toMatchObject([{ folderId: 6, folderName: null }])
        await sql`DELETE FROM mail_sync_logs WHERE account_id = 4`
        await sql`DELETE FROM mail_sync_sessions WHERE account_id = 4`
    })

    test('본인의 기록에는 남의 것과 사용자가 없다', async () => {
        const { data, total } = await get<Log[]>(`${SYNC}/logs`)
        expect([total, idsOf(data)]).toEqual([4, [12, 11, 2, 1]])
        expect(Object.keys(data[0] ?? {})).not.toContain('userId')
        expect(idsOf((await get<Log[]>(`${SYNC}/logs?status=success`)).data)).toEqual([2])
        expect(idsOf((await get<Log[]>(`${SYNC}/logs?accountId=1&status=error`)).data)).toEqual([1])
        expect(await get(`${SYNC}/logs`, 'editor')).toMatchObject({ status: 200, data: [], total: 0 })
    })

    test('지난 메일 받기의 기록', async () => {
        const { data, total } = await manage<Session[]>('/sync-sessions')
        expect([total, idsOf(data)]).toEqual([2, [2, 1]])
        expect(data[1]).toEqual({
            id: 1,
            accountId: 1,
            accountEmail: 'me@gmail.test',
            userId: 'compare-user-normal',
            userEmail: 'user@example.test',
            folderId: 1,
            folderName: 'INBOX',
            syncType: 'historical',
            status: 'paused',
            isStalled: true,
            syncedCount: 100,
            totalEstimate: 300,
            startedAt: '2026-08-01T00:00:00.000Z',
            lastBatchAt: '2026-08-01T00:00:00.000Z',
            completedAt: null,
        } as unknown as Session)
        for (const [query, expected] of [
            ['accountId=1', [1]],
            ['userId=compare-user-admin', [2]],
            ['status=paused&syncType=historical', [2, 1]],
            ['status=error', []],
            ['to=2026-08-01', [1]],
            ['from=2026-08-02', [2]],
        ] as const)
            expect(idsOf((await manage<Session[]>(`/sync-sessions?${query}`)).data)).toEqual([...expected])
        for (const query of ['status=success', 'status=done', 'limit=0']) expect((await manage(`/sync-sessions?${query}`)).status).toBe(400)
    })
})
