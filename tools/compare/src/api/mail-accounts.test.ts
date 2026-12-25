import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { MAIL_UPSTREAM } from '../cases/mail'
import { createSmtpServerAt } from '../smtp'
import { startImapServer, useImapServer } from './imap-server'
import { createCalls } from './mail-calls'
import { useHub } from './server'

const ACCOUNTS = '/api/mail/accounts'
const GMAIL = 1
const SERVER = 2
const NAVER = 3
const REVOKED = 5
/** This account has another password than the SMTP server knows, while the IMAP server lets everybody in. */
const WRONG_PASSWORD = 6
const PASSWORD = 'compare-password'
const LOGIN = { credentials: { password: PASSWORD } }
const SMTP_PORT = 19320 + Number(process.env.HUB_API_SLOT ?? 0)
/** Nothing listens here. */
const CLOSED_PORT = 1
/** No name in this domain exists. */
const UNKNOWN_HOST = 'mail.invalid'

/** A valid address of the given length. Its names are as long as they may be. */
const createEmail = (length: number) => {
    const name = 'a'.repeat(60)
    const domain = `${name}.${name}.${name}`
    return `${name}@${domain}.${'b'.repeat(length - name.length - domain.length - 2)}`
}

type Test = { success: boolean; error?: string }
type AccountTest = Test & { imap: Test; smtp: Test }
type Account = { id: number; connection: Record<string, unknown> | null }
type Overview = {
    id: number
    folderCount: number
    messageCount: number
    folders: { id: number; messageCount: number; unreadCount: number; lastReceivedAt: string | null }[]
}

/** Runs the servers of an account. Nobody may change connections often, so every group of tests has a hub of its own. */
const useServers = () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    const getServer = useImapServer(getHub, { INBOX: 2 })
    const { get, post, send } = createCalls(getHub)
    const state: { smtp?: { stop: () => void } } = {}
    const mails: string[] = []
    beforeAll(async () => {
        state.smtp = createSmtpServerAt(SMTP_PORT, (mail) => mails.push(mail))
        await getHub().sql`UPDATE mail_accounts SET smtp_port = ${SMTP_PORT} WHERE smtp_host = '127.0.0.1'`
    })
    afterAll(() => state.smtp?.stop())
    return {
        getHub,
        getServer,
        mails,
        get,
        post,
        testAccount: async (id: number) => (await post<AccountTest>(`${ACCOUNTS}/${id}/test`)).data,
        change: async (id: number, json: unknown) => send<{ updated: boolean }>('PATCH', `${ACCOUNTS}/${id}/connection`, json),
        readConnection: async (id: number) => (await get<Account>(`${ACCOUNTS}/${id}`)).data.connection,
    }
}

describe('연결 확인과 변경', () => {
    const { getHub, getServer, mails, get, post, testAccount, change, readConnection } = useServers()

    test('받기와 보내기를 따로 확인하고 메일은 보내지 않는다', async () => {
        expect(await testAccount(SERVER)).toEqual({ success: true, imap: { success: true }, smtp: { success: true } })
        const refused = await testAccount(WRONG_PASSWORD)
        expect(refused).toMatchObject({ success: true, imap: { success: true }, smtp: { success: false } })
        expect(refused.smtp.error).toContain('535')
        getServer().refuse(/^LOGIN/)
        expect(await testAccount(SERVER)).toEqual({
            success: false,
            error: 'refused',
            imap: { success: false, error: 'refused' },
            smtp: { success: true },
        })
        getServer().refuse()
        await change(SERVER, { smtpPort: CLOSED_PORT, ...LOGIN })
        expect(await testAccount(SERVER)).toMatchObject({ success: true, imap: { success: true }, smtp: { success: false } })
        await change(SERVER, { smtpPort: SMTP_PORT, ...LOGIN })
        expect((await testAccount(SERVER)).smtp.success).toBe(true)
        expect(mails).toEqual([])
    })

    test('지메일은 한 곳에서 받고 보내므로 둘의 결과가 같다', async () => {
        getHub().takeUpstreamRequests()
        expect(await testAccount(GMAIL)).toEqual({ success: true, imap: { success: true }, smtp: { success: true } })
        expect(getHub().takeUpstreamRequests()).toHaveLength(1)
        const refused = await testAccount(REVOKED)
        expect(refused.success).toBe(false)
        expect(refused.error).toBeString()
        expect([refused.imap, refused.smtp]).toEqual([
            { success: false, error: refused.error ?? '' },
            { success: false, error: refused.error ?? '' },
        ])
    })

    test('비밀번호만 바꾸면 아이디와 저장한 메일이 남는다', async () => {
        const messages = `/api/mail/messages?accountId=${SERVER}`
        expect((await post('/api/mail/sync', { accountId: SERVER })).status).toBe(200)
        const { data, total } = await get(messages)
        expect(total).toBe(2)
        for (const [password, isRight] of [
            ['wrong', false],
            [PASSWORD, true],
        ] as const) {
            expect(await change(SERVER, { credentials: { password } })).toMatchObject({ status: 200, data: { updated: true } })
            expect((await testAccount(SERVER)).smtp.success).toBe(isRight)
            expect((await readConnection(SERVER))?.username).toBe('me')
        }
        expect((await get(messages)).data).toEqual(data)
    })

    test('아이디를 바꾸거나 지운다', async () => {
        await change(SERVER, { credentials: { username: 'nobody', password: PASSWORD } })
        expect((await readConnection(SERVER))?.username).toBe('nobody')
        expect((await testAccount(SERVER)).smtp.success).toBe(false)
        await change(SERVER, { credentials: { username: null, password: PASSWORD } })
        expect((await readConnection(SERVER))?.username).toBe('me@mail.test')
        await change(SERVER, { credentials: { username: 'me', password: PASSWORD } })
        expect((await testAccount(SERVER)).smtp.success).toBe(true)
    })

    test('연결 정보에는 비밀번호가 없고, 정하지 않은 값은 제공자의 것이다', async () => {
        const { data, text } = await get<Account>(`${ACCOUNTS}/${SERVER}`)
        expect(data.connection).toEqual({
            username: 'me',
            hasPassword: true,
            imapHost: '127.0.0.1',
            imapPort: getServer().port,
            imapTls: false,
            smtpHost: '127.0.0.1',
            smtpPort: SMTP_PORT,
            smtpTls: false,
        })
        expect(text).not.toContain(PASSWORD)
        expect(text).not.toContain('v2:')
        expect(await readConnection(NAVER)).toEqual({
            username: 'me@naver.test',
            hasPassword: false,
            imapHost: 'imap.naver.com',
            imapPort: 993,
            imapTls: true,
            smtpHost: 'smtp.naver.com',
            smtpPort: 587,
            smtpTls: true,
        })
        expect(await readConnection(GMAIL)).toBeNull()
        const list = await get<object[]>(ACCOUNTS)
        expect(list.data.some((account) => 'connection' in account)).toBe(false)
    })

    test('보낸 값만 바꾸고, 비우면 제공자의 값으로 돌아간다', async () => {
        const changed = { imapHost: 'imap.example.test', imapPort: 1993, imapTls: false, smtpHost: 'smtp.example.test', smtpTls: false }
        expect((await change(NAVER, { ...changed, ...LOGIN })).status).toBe(200)
        expect(await readConnection(NAVER)).toMatchObject({ ...changed, smtpPort: 587, hasPassword: true })
        expect((await change(NAVER, {})).status).toBe(200)
        expect((await change(NAVER, { smtpTls: true })).status).toBe(200)
        expect(await readConnection(NAVER)).toMatchObject({ ...changed, smtpTls: true })
        expect((await change(NAVER, { imapHost: null, imapPort: null, imapTls: true, ...LOGIN })).status).toBe(200)
        expect(await readConnection(NAVER)).toMatchObject({ imapHost: 'imap.naver.com', imapPort: 993, imapTls: true, smtpHost: 'smtp.example.test' })
    })

    test('이름이 hub 의 네트워크를 가리키면 연결하지 않는다', async () => {
        const { sql } = getHub()
        await sql`UPDATE mail_accounts SET imap_host = 'localhost', smtp_host = 'localhost' WHERE id = ${SERVER}`
        getServer().takeCommands()
        const [error, refused] = ['the host is not public', { success: false, error: 'the host is not public' }]
        expect(await testAccount(SERVER)).toEqual({ success: false, error, imap: refused, smtp: refused })
        expect(getServer().takeCommands()).toEqual([])
        await sql`UPDATE mail_accounts SET imap_host = '127.0.0.1', smtp_host = '127.0.0.1' WHERE id = ${SERVER}`
    })
})

describe('연결 변경의 조건', () => {
    const { getHub, getServer, testAccount, change, readConnection } = useServers()

    test('비밀번호를 다른 곳이나 암호화하지 않은 연결로 보내려면 비밀번호를 다시 받는다', async () => {
        const [imapPort, smtpPort] = [getServer().port, SMTP_PORT]
        const before = await getHub().readTables()
        for (const [id, changes] of [
            [SERVER, { imapPort: CLOSED_PORT }],
            [SERVER, { imapHost: UNKNOWN_HOST }],
            [SERVER, { smtpHost: UNKNOWN_HOST }],
            [SERVER, { smtpPort: null }],
            [SERVER, { imapPort: CLOSED_PORT, smtpPort, credentials: null }],
            [NAVER, { imapTls: false }],
            [NAVER, { smtpTls: false }],
        ] as const)
            expect(await change(id, changes)).toMatchObject({ status: 400, fields: [{ path: 'credentials', reason: 'required' }] })
        expect(await getHub().readTables()).toEqual(before)
        expect((await change(SERVER, { imapPort, imapTls: false, smtpPort, smtpTls: false })).status).toBe(200)
        expect((await change(SERVER, { smtpTls: true })).status).toBe(200)
        expect((await readConnection(SERVER))?.smtpTls).toBe(true)
        expect((await change(SERVER, { smtpTls: false, ...LOGIN })).status).toBe(200)
        expect(await testAccount(SERVER)).toMatchObject({ imap: { success: true }, smtp: { success: true } })
    })
})

describe('동시에 바꾸는 연결', () => {
    const { testAccount, change, readConnection } = useServers()

    test('동시에 바꾸면 모두 남고, 받은 비밀번호로 연결된다', async () => {
        const answers = await Promise.all([
            change(SERVER, LOGIN),
            change(SERVER, { smtpTls: true }),
            change(SERVER, LOGIN),
            change(SERVER, { imapTls: true }),
            change(SERVER, LOGIN),
        ])
        expect(answers.map(({ status }) => status)).toEqual([200, 200, 200, 200, 200])
        expect(await readConnection(SERVER)).toMatchObject({ username: 'me', hasPassword: true, imapTls: true, smtpTls: true })
        await change(SERVER, { imapTls: false, smtpTls: false, ...LOGIN })
        expect(await testAccount(SERVER)).toMatchObject({ imap: { success: true }, smtp: { success: true } })
    })

    test('비밀번호만 바꾸는 요청이 그사이에 바뀐 아이디를 되돌리지 않는다', async () => {
        for (const username of ['a', 'b', 'c', 'd', 'e', 'f']) {
            const answers = await Promise.all([change(SERVER, LOGIN), change(SERVER, { credentials: { username, password: PASSWORD } })])
            expect(answers.map(({ status }) => status)).toEqual([200, 200])
            expect((await readConnection(SERVER))?.username).toBe(username)
        }
    })
})

describe('받지 않는 연결 변경', () => {
    const { getHub, change } = useServers()

    test('받지 않는 변경', async () => {
        const before = await getHub().readTables()
        for (const [id, json, path, reason] of [
            [SERVER, { imapHost: '192.168.0.1' }, 'imapHost', 'invalid_value'],
            [SERVER, { smtpHost: 'metadata.google.internal' }, 'smtpHost', 'invalid_value'],
            [SERVER, { imapHost: 'localhost.', ...LOGIN }, 'imapHost', 'invalid_value'],
            [SERVER, { smtpHost: 'hub-mysql', ...LOGIN }, 'smtpHost', 'invalid_value'],
            [SERVER, { imapHost: null }, 'imapHost', 'required'],
            [SERVER, { smtpHost: '' }, 'smtpHost', 'required'],
            [SERVER, { imapPort: 0 }, 'imapPort', 'out_of_range'],
            [SERVER, { smtpPort: 65536 }, 'smtpPort', 'out_of_range'],
            [SERVER, { credentials: {} }, 'credentials.password', 'required'],
            [SERVER, { credentials: { password: '' } }, 'credentials.password', 'too_short'],
            [SERVER, { credentials: { username: '', password: 'p' } }, 'credentials.username', 'too_short'],
            [SERVER, { credentials: { username: '가'.repeat(256), password: 'p' } }, 'credentials.username', 'too_long'],
        ] as const)
            expect(await change(id, json)).toMatchObject({ status: 400, code: 'VALIDATION_ERROR', fields: [{ path, reason }] })
        expect(await change(GMAIL, { credentials: { password: 'p' } })).toMatchObject({ status: 400, code: 'VALIDATION_ERROR' })
        expect(await change(999, {})).toMatchObject({ status: 404, code: 'MAIL_ACCOUNT_NOT_FOUND' })
        expect(await getHub().readTables()).toEqual(before)
    })
})

describe('느린 메일 서버', () => {
    const { getHub, getServer, post, testAccount } = useServers()
    const countLogins = () =>
        getServer()
            .listCommands()
            .filter((command) => command.startsWith('LOGIN')).length

    test('한 사람이 동시에 확인하는 계정은 두 개까지다', async () => {
        const release = getServer().hold(/^LOGIN/)
        getServer().takeCommands()
        const tests = Array.from({ length: 4 }, async () => testAccount(SERVER))
        await getHub().waitFor(async () => (countLogins() === 2 ? true : undefined))
        const { status } = await post(`${ACCOUNTS}/7/test`, undefined, 'admin')
        expect(status).toBe(401)
        await Bun.sleep(300)
        expect(countLogins()).toBe(2)
        release()
        expect((await Promise.all(tests)).map(({ success }) => success)).toEqual([true, true, true, true])
        expect(countLogins()).toBe(4)
    })

    test('받는 서버의 확인도 20초에서 멈춘다', async () => {
        const release = getServer().hold(/^LOGIN/)
        const start = Date.now()
        const error = 'the mail server does not answer'
        expect(await testAccount(SERVER)).toEqual({ success: false, error, imap: { success: false, error }, smtp: { success: true } })
        expect(Date.now() - start).toBeLessThan(25_000)
        release()
    }, 30_000)
})

describe('다른 메일함으로 바꾸기', () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    const getServer = useImapServer(getHub, { INBOX: 5, Drafts: 2, Trash: 1 })
    const { get, post, send } = createCalls(getHub)
    const change = async (json: unknown) => send('PATCH', `${ACCOUNTS}/${SERVER}/connection`, json)
    const synchronize = async () => (await post<{ added: number }>('/api/mail/sync', { accountId: SERVER })).data.added
    const readMails = async (): Promise<{ id: number; subject: string; folder: string }[]> => getHub().sql`
        SELECT message.id, message.subject, folder.remote_folder_id AS folder
        FROM mail_messages message JOIN mail_folders folder ON folder.id = message.folder_id
        WHERE message.account_id = ${SERVER} ORDER BY folder.remote_folder_id, message.id`

    test('아이디를 그대로 적거나 비밀번호만 바꾸면 메일이 남는다', async () => {
        expect(await synchronize()).toBe(8)
        const before = await readMails()
        for (const credentials of [{ password: 'new' }, { username: 'me', password: PASSWORD }]) {
            expect((await change({ credentials, imapPort: getServer().port })).status).toBe(200)
            expect(await readMails()).toEqual(before)
            expect(await synchronize()).toBe(0)
        }
    })

    test('서버가 바뀌면 옛 메일을 비우고 처음부터 받아, 번호가 같은 새 메일을 지우지 않는다', async () => {
        const { sql, waitFor, takeUpstreamRequests } = getHub()
        const other = startImapServer({ INBOX: 4, Drafts: 1 })
        const draft = await post<{ id: number }>('/api/mail/drafts', { accountId: SERVER, subject: '쓰던 글' })
        const [oldMail] = await readMails()
        await sql`INSERT INTO mail_attachments (message_id, remote_attachment_id, r2_key) VALUES (${oldMail?.id ?? 0}, '1', 'mail/attachments/old')`
        await sql`INSERT INTO mail_sync_sessions (account_id, folder_id, sync_type, status, \`cursor\`) VALUES (${SERVER}, 7, 'historical', 'paused', '3')`
        const others = async () => sql`SELECT id FROM mail_messages WHERE account_id <> ${SERVER} ORDER BY id`
        const mailsOfOthers = await others()
        takeUpstreamRequests()

        expect((await change({ imapPort: other.port, ...LOGIN })).status).toBe(200)
        expect(await readMails()).toEqual([{ id: draft.data.id, subject: '쓰던 글', folder: 'Drafts' }])
        const folders = await get<{ remoteFolderId: string; messageCount: number; syncCursor: null }[]>(`/api/mail/folders?accountId=${SERVER}`)
        expect(folders.data).toMatchObject([{ remoteFolderId: 'Drafts', messageCount: 1, syncCursor: null }])
        expect((await get(`/api/mail/sync/status?accountId=${SERVER}`)).data).toMatchObject({ hasMore: false, folderId: null })
        expect(await waitFor(async () => takeUpstreamRequests()[0])).toBe('DELETE /r2/compare-bucket/mail/attachments/old')
        expect(await others()).toEqual(mailsOfOthers)

        expect(await synchronize()).toBe(5)
        const mails = await readMails()
        expect(mails.map(({ subject }) => subject)).toEqual(['쓰던 글', 'Drafts 1', 'INBOX 1', 'INBOX 2', 'INBOX 3', 'INBOX 4'])
        const second = mails.find(({ subject }) => subject === 'INBOX 2')?.id ?? 0
        expect((await post('/api/mail/messages/delete', { messageIds: [second] })).data).toMatchObject({ updatedIds: [second], remoteFailedIds: [] })
        expect([other.list('INBOX'), getServer().list('INBOX')]).toEqual([
            [1, 3, 4],
            [1, 2, 3, 4, 5],
        ])
        other.stop()
    })

    test('아이디가 바뀌어도 옛 메일을 비운다', async () => {
        expect((await change({ imapPort: getServer().port, ...LOGIN })).status).toBe(200)
        expect(await synchronize()).toBe(8)
        expect((await change({ credentials: { username: 'somebody', password: PASSWORD } })).status).toBe(200)
        expect((await readMails()).map(({ subject }) => subject)).toEqual(['쓰던 글'])
    })
})

describe('저장하기 전의 확인과 만들기', () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    const { post } = createCalls(getHub)
    const account = { email: 'new@example.test', credentials: { password: 'p' } }
    const servers = { imapHost: UNKNOWN_HOST, smtpHost: UNKNOWN_HOST }

    test('닿지 않는 서버는 둘 다 실패이고 아무것도 저장하지 않는다', async () => {
        const before = await getHub().readTables()
        const { status, data } = await post<AccountTest>(`${ACCOUNTS}/test`, { provider: 'imap', ...account, ...servers })
        expect([status, data.success, data.imap.success, data.smtp.success]).toEqual([200, false, false, false])
        expect(data.error).toBe(data.imap.error)
        expect(await getHub().readTables()).toEqual(before)
    })

    test.each(['/test', ''])('제공자마다 필요한 값이 다르다: %s', async (path) => {
        const before = await getHub().readTables()
        const { credentials, ...withoutPassword } = account
        for (const [json, ...expected] of [
            [
                { provider: 'naver', ...withoutPassword },
                { path: 'credentials', reason: 'required' },
            ],
            [
                { provider: 'daum', ...withoutPassword, credentials: null },
                { path: 'credentials', reason: 'required' },
            ],
            [
                { provider: 'gmail', ...withoutPassword, credentials },
                { path: 'credentials', reason: 'invalid_value' },
            ],
            [
                { provider: 'imap', ...account },
                { path: 'imapHost', reason: 'required' },
                { path: 'smtpHost', reason: 'required' },
            ],
            [
                { provider: 'imap', ...account, ...servers, smtpHost: '' },
                { path: 'smtpHost', reason: 'required' },
            ],
            [
                { provider: 'imap', ...account, ...servers, imapHost: '127.0.0.1' },
                { path: 'imapHost', reason: 'invalid_value' },
            ],
            [
                { provider: 'imap', ...account, ...servers, smtpHost: 'localhost' },
                { path: 'smtpHost', reason: 'invalid_value' },
            ],
            [
                { provider: 'imap', ...account, imapHost: 'localhost.', smtpHost: 'mysql' },
                { path: 'imapHost', reason: 'invalid_value' },
                { path: 'smtpHost', reason: 'invalid_value' },
            ],
            [
                { provider: 'imap', ...account, imapHost: 'METADATA.google.internal.', smtpHost: 'LOCALHOST.' },
                { path: 'imapHost', reason: 'invalid_value' },
                { path: 'smtpHost', reason: 'invalid_value' },
            ],
            [
                { provider: 'daum', ...account, email: createEmail(256) },
                { path: 'email', reason: 'too_long', limit: 255 },
            ],
            [
                { provider: 'daum', ...account, credentials: { username: 'u'.repeat(256), password: 'p' } },
                { path: 'credentials.username', reason: 'too_long', limit: 255 },
            ],
        ] as const)
            expect(await post(`${ACCOUNTS}${path}`, json, 'admin')).toMatchObject({ status: 400, fields: [...expected] })
        expect(await getHub().readTables()).toEqual(before)
    })

    test('지메일은 연결하기 전에 확인할 수 없다', async () => {
        const refused = await post(`${ACCOUNTS}/test`, { provider: 'gmail', email: 'a@gmail.test' })
        expect(refused).toMatchObject({ status: 400, fields: [{ path: 'provider', reason: 'invalid_value' }] })
    })

    test('필요한 값이 있으면 만든다', async () => {
        for (const json of [
            { provider: 'daum', ...account },
            { provider: 'imap', ...account, ...servers, email: 'imap@example.test' },
            { provider: 'gmail', email: 'gmail@example.test', betterAuthAccountId: 'compare-account-google' },
            { provider: 'daum', email: createEmail(255), credentials: { username: '가'.repeat(255), password: '가'.repeat(256) } },
        ])
            expect((await post(ACCOUNTS, json, 'admin')).status).toBe(200)
    })
})

describe('제공자', () => {
    const PASSWORD_SERVERS = {
        naver: [
            { host: 'imap.naver.com', port: 993, tls: true },
            { host: 'smtp.naver.com', port: 587, tls: true },
        ],
        daum: [
            { host: 'imap.daum.net', port: 993, tls: true },
            { host: 'smtp.daum.net', port: 465, tls: true },
        ],
        imap: [
            { host: null, port: 993, tls: true },
            { host: null, port: 587, tls: true },
        ],
    }
    const describeProviders = (hasGoogle: boolean, hasKey: boolean) => [
        { id: 'gmail', method: 'oauth', isAvailable: hasGoogle, imap: null, smtp: null },
        ...Object.entries(PASSWORD_SERVERS).map(([id, [imap, smtp]]) => ({ id, method: 'password', isAvailable: hasKey, imap, smtp })),
    ]

    describe('모두 설정했을 때', () => {
        const getHub = useHub()
        test('모두 쓸 수 있다', async () => {
            expect((await createCalls(getHub).get('/api/mail/providers')).data).toEqual(describeProviders(true, true))
        })
    })

    describe('비밀 값이 없을 때', () => {
        const getHub = useHub({ environment: { GOOGLE_CLIENT_ID: '', GOOGLE_CLIENT_SECRET: '', MAIL_ENCRYPTION_KEY: '' } })
        const { get, send } = createCalls(getHub)
        test('쓸 수 없다고 알리고, 계정은 그대로 보인다', async () => {
            expect((await get('/api/mail/providers')).data).toEqual(describeProviders(false, false))
            const { status, data } = await get<Account>(`${ACCOUNTS}/${SERVER}`)
            expect([status, data.connection]).toMatchObject([200, { username: 'me@mail.test', hasPassword: false }])
            const changed = await send('PATCH', `${ACCOUNTS}/${SERVER}/connection`, { credentials: { password: 'p' } })
            expect(changed).toMatchObject({ status: 503, code: 'SERVICE_NOT_CONFIGURED' })
        })
    })
})

describe('계정 관리', () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    const { get, manage } = createCalls(getHub)
    const idsOf = (accounts: { id: number }[]) => accounts.map(({ id }) => id)

    test('모두의 계정을 최근에 연결한 것부터 본다', async () => {
        const { data, total, text } = await manage<Overview[]>('/accounts')
        expect([total, idsOf(data)]).toEqual([9, [9, 8, 7, 6, 5, 4, 3, 2, 1]])
        expect(data.at(-1)).toEqual({
            id: 1,
            userId: 'compare-user-normal',
            userEmail: 'user@example.test',
            provider: 'gmail',
            email: 'me@gmail.test',
            isActive: true,
            lastSyncAt: null,
            lastSyncStatus: 'success',
            lastError: null,
            folderCount: 5,
            messageCount: 6,
            createdAt: '2026-08-01T00:00:00.000Z',
        } as unknown as Overview)
        for (const secret of ['127.0.0.1', 'v2:', '서명', 'mail-valid-token']) expect(text).not.toContain(secret)
    })

    test.each([
        ['q=naver', [7, 3]],
        ['q=OTHER%40example', [9, 8]],
        ['q=%25', []],
        ['q=_', []],
        ['userId=compare-user-other', [9, 8]],
        ['provider=naver', [7, 3]],
        ['lastSyncStatus=error', [5]],
        ['lastSyncStatus=success&provider=naver', []],
        ['isActive=false', []],
        ['isActive=true&userId=compare-user-admin', [7]],
        ['limit=2&page=2', [7, 6]],
    ])('조건: %s', async (query, expected) => {
        expect(idsOf((await manage<Overview[]>(`/accounts?${query}`)).data)).toEqual(expected)
    })

    test.each(['provider=yahoo', 'isActive=1', 'lastSyncStatus=paused', 'limit=101', 'limit=0', 'userId='])('받지 않는 조건: %s', async (query) => {
        expect((await manage(`/accounts?${query}`)).status).toBe(400)
    })

    test('폴더별 건수가 메일 목록의 전체 수와 같다', async () => {
        await getHub().sql`UPDATE mail_folders SET message_count = 99, unread_count = 99 WHERE id = 1`
        const { status, data } = await manage<Overview>(`/accounts/${GMAIL}`)
        expect([status, data.folderCount, data.folders.length]).toEqual([200, 5, 5])
        for (const folder of data.folders) {
            const { total } = await get(`/api/mail/messages?folderId=${folder.id}`)
            const unread = await get(`/api/mail/messages?folderId=${folder.id}&isRead=false`)
            expect([folder.messageCount, folder.unreadCount]).toEqual([total ?? -1, unread.total ?? -1])
        }
        expect(data.folders.find(({ id }) => id === 1)).toEqual({
            id: 1,
            name: 'INBOX',
            type: 'inbox',
            messageCount: 2,
            unreadCount: 1,
            lastReceivedAt: '2026-08-02T01:00:05.000Z',
        } as Overview['folders'][number])
    })

    test('메일이 없는 폴더와 폴더가 없는 계정', async () => {
        const empty = await manage<Overview>(`/accounts/${SERVER}`)
        expect(empty.data.folders[0]).toMatchObject({ messageCount: 0, unreadCount: 0, lastReceivedAt: null })
        expect((await manage<Overview>(`/accounts/${NAVER}`)).data).toMatchObject({ folderCount: 0, messageCount: 0, folders: [] })
        expect(await manage('/accounts/999')).toMatchObject({ status: 404, code: 'MAIL_ACCOUNT_NOT_FOUND' })
        expect((await manage('/accounts/first')).status).toBe(400)
    })
})

describe('계정 삭제', () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    const { send, get } = createCalls(getHub)

    test('그 계정의 첨부만 저장소에서 지우고, 지메일의 메일은 건드리지 않는다', async () => {
        const { sql, waitFor, takeUpstreamRequests } = getHub()
        await sql`UPDATE mail_attachments SET r2_key = CONCAT('mail/attachments/', id) WHERE id IN (1, 3, 5)`
        /** Messages also belong to a folder, and those without an account do not appear in any list. */
        const countRows = async () => {
            const [counts]: Record<string, number>[] = await sql`
                SELECT (SELECT COUNT(*) FROM mail_folders) AS folders, (SELECT COUNT(*) FROM mail_messages) AS messages,
                       (SELECT COUNT(*) FROM mail_attachments) AS attachments, (SELECT COUNT(*) FROM mail_sync_logs) AS logs,
                       (SELECT COUNT(*) FROM mail_sync_sessions) AS sessions`
            return { ...counts }
        }
        expect(await countRows()).toEqual({ folders: 12, messages: 7, attachments: 6, logs: 2, sessions: 2 })
        expect(await send('DELETE', `${ACCOUNTS}/7`)).toMatchObject({ status: 404, code: 'MAIL_ACCOUNT_NOT_FOUND' })
        takeUpstreamRequests()
        const deleted = await send('DELETE', `${ACCOUNTS}/${GMAIL}`)
        expect(deleted).toMatchObject({ status: 200, data: { deleted: true } })
        expect(await countRows()).toEqual({ folders: 7, messages: 1, attachments: 1, logs: 0, sessions: 1 })
        const requests: string[] = []
        await waitFor(async () => {
            requests.push(...takeUpstreamRequests())
            return requests.length >= 2 || undefined
        })
        await Bun.sleep(100)
        expect([...requests, ...takeUpstreamRequests()].toSorted()).toEqual([
            'DELETE /r2/compare-bucket/mail/attachments/1',
            'DELETE /r2/compare-bucket/mail/attachments/3',
        ])
        expect((await get(`/api/mail/messages?accountId=${GMAIL}`)).total).toBe(0)
        const [kept]: { r2_key: string }[] = await sql`SELECT r2_key FROM mail_attachments WHERE id = 5`
        expect(kept?.r2_key).toBe('mail/attachments/5')
    })
})
