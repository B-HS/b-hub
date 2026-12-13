import { describe, expect, test, mock, beforeEach } from 'bun:test'
import { EventEmitter } from 'node:events'

let capturedImapClients: EventEmitter[] = []
let capturedImapConfig: Record<string, unknown> | null = null
let capturedSmtpConfig: Record<string, unknown> | null = null
let capturedFetchQueries: unknown[] = []

const mockImapConnect = mock(() => Promise.resolve())
const mockImapLogout = mock(() => Promise.resolve())

let mockUids: number[] = []
let mockMessageCount: number | null = null
let capturedFetchFields: unknown[] = []
let mockEnvelopeByUid: Record<number, Record<string, unknown>> = {}
let mockReferencesByUid: Record<number, string> = {}
let mockInternalDateByUid: Record<number, string> = {}
let capturedLockPaths: string[] = []
let capturedMailboxOps: { op: string; range: unknown; arg?: unknown; lockedPaths: string[] }[] = []
let mockMoveResult: unknown = false
let mockMailboxes: { path: string; name: string; parentPath?: string; specialUse?: string; flags?: Set<string> }[] = []
let capturedStatusPaths: string[] = []
let mockBodyStructureByUid: Record<number, Record<string, unknown>> = {}
let mockSourceByUid: Record<number, Buffer> = {}
let capturedSendMailOptions: Record<string, unknown> | null = null

mock.module('imapflow', () => ({
    ImapFlow: class extends EventEmitter {
        constructor(config: Record<string, unknown>) {
            super()
            capturedImapConfig = config
            capturedImapClients.push(this)
        }
        connect = mockImapConnect
        logout = mockImapLogout
        getMailboxLock = mock((path: string) => {
            capturedLockPaths.push(path)
            return Promise.resolve({
                release: () => {
                    capturedLockPaths = capturedLockPaths.filter((p) => p !== path)
                },
            })
        })
        messageFlagsAdd = mock((range: unknown, flags: unknown) => {
            capturedMailboxOps.push({ op: 'flagsAdd', range, arg: flags, lockedPaths: [...capturedLockPaths] })
            return Promise.resolve(true)
        })
        messageFlagsRemove = mock((range: unknown, flags: unknown) => {
            capturedMailboxOps.push({ op: 'flagsRemove', range, arg: flags, lockedPaths: [...capturedLockPaths] })
            return Promise.resolve(true)
        })
        messageMove = mock((range: unknown, destination: unknown) => {
            capturedMailboxOps.push({ op: 'move', range, arg: destination, lockedPaths: [...capturedLockPaths] })
            return Promise.resolve(mockMoveResult)
        })
        messageDelete = mock((range: unknown) => {
            capturedMailboxOps.push({ op: 'delete', range, lockedPaths: [...capturedLockPaths] })
            return Promise.resolve(true)
        })
        list = mock(() => Promise.resolve(mockMailboxes))
        status = mock((path: string) => {
            capturedStatusPaths.push(path)
            return Promise.resolve({ messages: mockMessageCount ?? mockUids.length })
        })
        fetch(range: unknown, fields: unknown, _options?: unknown) {
            capturedFetchQueries.push(range)
            capturedFetchFields.push(fields)
            let uids = mockUids
            if (typeof range === 'string' && range.includes(',')) {
                const allowed = new Set(range.split(',').map(Number))
                uids = mockUids.filter((u) => allowed.has(u))
            }
            let index = 0
            return {
                [Symbol.asyncIterator]() {
                    return {
                        next() {
                            if (index < uids.length) {
                                const uid = uids[index++]
                                const references = mockReferencesByUid[uid]
                                return Promise.resolve({
                                    done: false,
                                    value: {
                                        uid,
                                        flags: new Set(),
                                        envelope: mockEnvelopeByUid[uid] ?? {
                                            from: [{ name: 'Test', address: 'test@test.com' }],
                                            to: [{ name: 'To', address: 'to@test.com' }],
                                            cc: [],
                                            bcc: [],
                                            subject: `Mail ${uid}`,
                                            date: new Date().toISOString(),
                                        },
                                        bodyStructure: mockBodyStructureByUid[uid] ?? {},
                                        source: mockSourceByUid[uid] ?? Buffer.from(''),
                                        internalDate: mockInternalDateByUid[uid] ?? new Date().toISOString(),
                                        headers: references ? Buffer.from(`References: ${references}\r\n`) : undefined,
                                    },
                                })
                            }
                            return Promise.resolve({ done: true, value: undefined })
                        },
                    }
                },
            }
        }
    },
}))

mock.module('nodemailer', () => ({
    default: {
        createTransport: (config: Record<string, unknown>) => {
            capturedSmtpConfig = config
            return {
                sendMail: mock((options: Record<string, unknown>) => {
                    capturedSendMailOptions = options
                    return Promise.resolve({ messageId: '<test@msg>' })
                }),
            }
        },
    },
}))

const { createImapProvider } = await import('../../../../../service/domain/mail/providers/imap-provider')

const baseDeps = {
    email: 'bbb301@naver.com',
    password: 'app-password',
    imapHost: 'imap.naver.com',
    imapPort: 993,
    imapTls: true,
    smtpHost: 'smtp.naver.com',
    smtpPort: 587,
    smtpTls: true,
}

beforeEach(() => {
    capturedImapClients = []
    capturedImapConfig = null
    capturedSmtpConfig = null
    capturedFetchQueries = []
    capturedFetchFields = []
    mockUids = []
    mockMessageCount = null
    mockEnvelopeByUid = {}
    mockReferencesByUid = {}
    mockInternalDateByUid = {}
    capturedLockPaths = []
    capturedMailboxOps = []
    mockMoveResult = false
    mockMailboxes = []
    capturedStatusPaths = []
    mockBodyStructureByUid = {}
    mockSourceByUid = {}
    capturedSendMailOptions = null
})

describe('createImapProvider auth.user', () => {
    test('username이 있으면 IMAP auth.user로 사용한다', async () => {
        const provider = createImapProvider({ ...baseDeps, username: 'bbb301' })
        await provider.connect()

        expect(capturedImapConfig).not.toBeNull()
        const auth = capturedImapConfig!.auth as { user: string; pass: string }
        expect(auth.user).toBe('bbb301')
        expect(auth.pass).toBe('app-password')
    })

    test('username이 없으면 email을 IMAP auth.user로 사용한다', async () => {
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()

        const auth = capturedImapConfig!.auth as { user: string; pass: string }
        expect(auth.user).toBe('bbb301@naver.com')
    })

    test('username이 있으면 SMTP auth.user로 사용한다', async () => {
        const provider = createImapProvider({ ...baseDeps, username: 'bbb301' })
        await provider.sendMessage({
            to: [{ name: '', address: 'to@test.com' }],
            subject: 'test',
            bodyHtml: '<p>hi</p>',
        })

        expect(capturedSmtpConfig).not.toBeNull()
        const auth = capturedSmtpConfig!.auth as { user: string; pass: string }
        expect(auth.user).toBe('bbb301')
    })

    test('username이 없으면 email을 SMTP auth.user로 사용한다', async () => {
        const provider = createImapProvider({ ...baseDeps })
        await provider.sendMessage({
            to: [{ name: '', address: 'to@test.com' }],
            subject: 'test',
            bodyHtml: '<p>hi</p>',
        })

        const auth = capturedSmtpConfig!.auth as { user: string; pass: string }
        expect(auth.user).toBe('bbb301@naver.com')
    })

    test('testConnection에서도 username을 사용한다', async () => {
        const provider = createImapProvider({ ...baseDeps, username: 'bbb301' })
        await provider.testConnection()

        const auth = capturedImapConfig!.auth as { user: string; pass: string }
        expect(auth.user).toBe('bbb301')
    })
})

describe('ImapFlow error 이벤트', () => {
    test('connect 가 만든 클라이언트에 error 리스너를 등록해 연결 후 소켓 오류가 프로세스를 죽이지 않는다', async () => {
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()

        const [client] = capturedImapClients
        expect(client.listenerCount('error')).toBeGreaterThan(0)
        expect(() => client.emit('error', Object.assign(new Error('socket closed'), { code: 'ECONNRESET' }))).not.toThrow()
    })

    test('testConnection 이 만든 클라이언트에도 error 리스너를 등록한다', async () => {
        const provider = createImapProvider({ ...baseDeps })
        await provider.testConnection()

        const [client] = capturedImapClients
        expect(client.listenerCount('error')).toBeGreaterThan(0)
        expect(() => client.emit('error', new Error('timeout'))).not.toThrow()
    })
})

describe('fetchMessages direction', () => {
    test('forward: cursor 없으면 시퀀스 "1:*"로 전체 조회한다', async () => {
        mockUids = [10, 20, 30]
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', batchSize: 100 })

        expect(capturedFetchQueries[0]).toBe('1:*')
        expect(result.messages.length).toBe(3)
        expect(result.newSyncCursor).toBe('30')
    })

    test('forward: cursor 있으면 UID range "cursor+1:*"로 조회한다', async () => {
        mockUids = [31, 32]
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '30', batchSize: 100 })

        expect(capturedFetchQueries[0]).toBe('31:*')
        expect(result.newSyncCursor).toBe('32')
    })

    test('backward: cursor 없으면 시퀀스 "1:*"로 전체 조회, cursor = min UID', async () => {
        mockUids = [10, 20, 30]
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', batchSize: 2, direction: 'backward' })

        expect(capturedFetchQueries[0]).toBe('1:*')
        expect(result.messages.length).toBe(2)
        expect(result.newSyncCursor).toBe('20')
    })

    test('backward: cursor 있으면 UID range "1:cursor-1"로 조회한다', async () => {
        mockUids = [5, 10, 15]
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '20', batchSize: 2, direction: 'backward' })

        expect(capturedFetchQueries[0]).toBe('1:19')
        expect(result.newSyncCursor).toBe('10')
    })

    test('backward: 마지막 배치면 cursor null 반환 (hasMore=false)', async () => {
        mockUids = [1, 2]
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '10', batchSize: 100, direction: 'backward' })

        expect(result.messages.length).toBe(2)
        expect(result.newSyncCursor).toBeNull()
    })

    test('backward: 범위에 메시지가 없으면 cursor null 반환으로 종결한다', async () => {
        mockUids = []
        mockMessageCount = 3
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '10', batchSize: 100, direction: 'backward' })

        expect(result.messages.length).toBe(0)
        expect(result.newSyncCursor).toBeNull()
    })

    test('forward: 범위에 메시지가 없으면 기존 cursor를 유지한다', async () => {
        mockUids = []
        mockMessageCount = 3
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '30', batchSize: 100 })

        expect(result.messages.length).toBe(0)
        expect(result.newSyncCursor).toBe('30')
    })

    test('forward: 마지막 배치여도 cursor를 유지한다 (incremental용)', async () => {
        mockUids = [31, 32]
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '30', batchSize: 100, direction: 'forward' })

        expect(result.newSyncCursor).toBe('32')
    })

    test('빈 메일함이면 fetch 없이 빈 결과 반환', async () => {
        mockUids = []
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', batchSize: 100, direction: 'backward' })

        expect(result.messages.length).toBe(0)
        expect(result.newSyncCursor).toBeNull()
        expect(capturedFetchQueries.length).toBe(0)
    })
})

describe('threadId derive', () => {
    test('References 헤더의 첫 토큰을 threadId로 매핑한다', async () => {
        mockUids = [100]
        mockReferencesByUid = { 100: '<root@a.com> <reply1@b.com>' }
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', batchSize: 100 })

        expect(result.messages[0].references).toBe('<root@a.com> <reply1@b.com>')
        expect(result.messages[0].threadId).toBe('<root@a.com>')
    })

    test('References가 없고 inReplyTo가 있으면 inReplyTo를 threadId로 매핑한다', async () => {
        mockUids = [101]
        mockEnvelopeByUid = {
            101: {
                from: [{ name: 'Test', address: 'test@test.com' }],
                to: [],
                cc: [],
                bcc: [],
                subject: 'Re: hi',
                messageId: '<self@d.com>',
                inReplyTo: '<parent@b.com>',
                date: new Date().toISOString(),
            },
        }
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', batchSize: 100 })

        expect(result.messages[0].threadId).toBe('<parent@b.com>')
    })

    test('References와 inReplyTo가 없으면 messageId를 threadId로 매핑한다 (대화 root)', async () => {
        mockUids = [102]
        mockEnvelopeByUid = {
            102: {
                from: [{ name: 'Test', address: 'test@test.com' }],
                to: [],
                cc: [],
                bcc: [],
                subject: 'hi',
                messageId: '<self@d.com>',
                date: new Date().toISOString(),
            },
        }
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', batchSize: 100 })

        expect(result.messages[0].threadId).toBe('<self@d.com>')
    })

    test('fetch 쿼리에 references 헤더 요청을 포함한다', async () => {
        mockUids = [103]
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        await provider.fetchMessages({ folderId: 'INBOX', batchSize: 100 })

        const detailFetch = capturedFetchFields.find((f) => f && typeof f === 'object' && 'headers' in (f as object)) as
            { headers?: unknown } | undefined
        expect(detailFetch?.headers).toEqual(['references'])
    })

    test('fetchMessageDetail도 References 첫 토큰을 threadId로 매핑한다', async () => {
        mockUids = [104]
        mockReferencesByUid = { 104: '<root@a.com> <reply1@b.com> <reply2@c.com>' }
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const msg = await provider.fetchMessageDetail('104')

        expect(msg?.threadId).toBe('<root@a.com>')
        expect(msg?.references).toBe('<root@a.com> <reply1@b.com> <reply2@c.com>')
    })
})

describe('무효한 날짜 처리', () => {
    test('envelope.date 와 internalDate 가 무효하면 sentAt/receivedAt 을 null 로 둔다', async () => {
        mockUids = [200]
        mockEnvelopeByUid = {
            200: {
                from: [{ name: 'Test', address: 'test@test.com' }],
                to: [],
                cc: [],
                bcc: [],
                subject: 'bad date',
                messageId: '<bad@d.com>',
                date: 'not-a-date',
            },
        }
        mockInternalDateByUid = { 200: 'not-a-date' }
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', batchSize: 100 })

        expect(result.messages).toHaveLength(1)
        expect(result.messages[0].sentAt).toBeNull()
        expect(result.messages[0].receivedAt).toBeNull()
        expect(result.messages[0].subject).toBe('bad date')
    })

    test('fetchMessageDetail 도 무효한 날짜를 null 로 둔다', async () => {
        mockUids = [201]
        mockEnvelopeByUid = {
            201: {
                from: [{ name: 'Test', address: 'test@test.com' }],
                to: [],
                cc: [],
                bcc: [],
                subject: 'bad date detail',
                messageId: '<bad2@d.com>',
                date: 'not-a-date',
            },
        }
        mockInternalDateByUid = { 201: 'not-a-date' }
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const msg = await provider.fetchMessageDetail('201')

        expect(msg?.sentAt).toBeNull()
        expect(msg?.receivedAt).toBeNull()
    })
})

describe('메일함 선택 후 플래그/이동/삭제 실행', () => {
    test('markRead는 폴더 lock 안에서 \\Seen 플래그를 추가한다', async () => {
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        await provider.markRead(['10', '11'], 'INBOX')

        expect(capturedMailboxOps).toHaveLength(2)
        expect(capturedMailboxOps[0]).toMatchObject({ op: 'flagsAdd', range: '10', arg: ['\\Seen'], lockedPaths: ['INBOX'] })
        expect(capturedMailboxOps[1].lockedPaths).toEqual(['INBOX'])
        expect(capturedLockPaths).toEqual([])
    })

    test('unmarkStarred는 폴더 lock 안에서 \\Flagged 플래그를 제거한다', async () => {
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        await provider.unmarkStarred(['12'], 'INBOX')

        expect(capturedMailboxOps[0]).toMatchObject({ op: 'flagsRemove', arg: ['\\Flagged'], lockedPaths: ['INBOX'] })
    })

    test('moveMessage는 원본 폴더 lock 안에서 한 번에 이동한다', async () => {
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        await provider.moveMessage(['10', '11'], 'ARCHIVE', 'INBOX')

        expect(capturedMailboxOps).toHaveLength(1)
        expect(capturedMailboxOps[0]).toMatchObject({ op: 'move', range: '10,11', arg: 'ARCHIVE', lockedPaths: ['INBOX'] })
    })

    test('moveMessage는 uidMap을 문자열 맵으로 반환한다', async () => {
        mockMoveResult = {
            uidMap: new Map([
                [10, 90],
                [11, 91],
            ]),
        }
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.moveMessage(['10', '11'], 'ARCHIVE', 'INBOX')

        expect(result).toEqual({ uidMap: { '10': '90', '11': '91' } })
    })

    test('moveMessage는 uidMap이 없으면 빈 객체를 반환한다', async () => {
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.moveMessage(['10'], 'ARCHIVE', 'INBOX')

        expect(result).toEqual({})
    })

    test('deleteMessage는 폴더 lock 안에서 \\Deleted 플래그 후 삭제한다', async () => {
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        await provider.deleteMessage(['10', '11'], 'INBOX')

        expect(capturedMailboxOps.map((o) => o.op)).toEqual(['flagsAdd', 'delete'])
        expect(capturedMailboxOps[0]).toMatchObject({ range: '10,11', arg: ['\\Deleted'], lockedPaths: ['INBOX'] })
        expect(capturedMailboxOps[1]).toMatchObject({ range: '10,11', lockedPaths: ['INBOX'] })
        expect(capturedLockPaths).toEqual([])
    })

    test('빈 messageIds면 서버 호출을 하지 않는다', async () => {
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        await provider.deleteMessage([], 'INBOX')
        await provider.moveMessage([], 'ARCHIVE', 'INBOX')

        expect(capturedMailboxOps).toHaveLength(0)
    })
})

describe('fetchMessages 증분(forward) 배치', () => {
    test('N:* 가 되돌려준 마지막 UID(=cursor)를 다시 수신하지 않는다', async () => {
        mockUids = [30]
        mockMessageCount = 30
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '30', batchSize: 100 })

        expect(result.messages.length).toBe(0)
        expect(result.newSyncCursor).toBe('30')
    })

    test('batchSize 를 초과하면 오래된 UID 부터 batchSize 만큼 가져오고 커서를 그만큼만 전진시킨다', async () => {
        mockUids = [30, 31, 32, 33, 34, 35, 36]
        mockMessageCount = 36
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '30', batchSize: 3 })

        expect(result.messages.map((m) => m.id)).toEqual(['31', '32', '33'])
        expect(result.newSyncCursor).toBe('33')
    })

    test('다음 실행에서 남은 UID 를 이어서 가져온다', async () => {
        mockUids = [33, 34, 35, 36]
        mockMessageCount = 36
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '33', batchSize: 3 })

        expect(result.messages.map((m) => m.id)).toEqual(['34', '35', '36'])
        expect(result.newSyncCursor).toBe('36')
    })

    test('초기(cursor 없음) 동기화는 최신 UID 부터 batchSize 만큼 가져온다', async () => {
        mockUids = [10, 20, 30, 40]
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', batchSize: 2 })

        expect([...result.messages.map((m) => m.id)].sort()).toEqual(['30', '40'])
        expect(result.newSyncCursor).toBe('40')
    })
})

describe('fetchFolders includeCounts', () => {
    const mailboxes = [
        { path: 'INBOX', name: 'INBOX', specialUse: '\\Inbox' },
        { path: 'Sent', name: 'Sent', specialUse: '\\Sent' },
    ]

    test('includeCounts 가 false 면 status 를 호출하지 않고 카운트를 0 으로 둔다', async () => {
        mockMailboxes = mailboxes
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const folders = await provider.fetchFolders({ includeCounts: false })

        expect(capturedStatusPaths).toEqual([])
        expect(folders.map((f) => f.id)).toEqual(['INBOX', 'Sent'])
        expect(folders.every((f) => f.messageCount === 0 && f.unreadCount === 0)).toBe(true)
    })

    test('옵션이 없으면 폴더마다 status 를 호출한다', async () => {
        mockMailboxes = mailboxes
        mockMessageCount = 7
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const folders = await provider.fetchFolders()

        expect(capturedStatusPaths).toEqual(['INBOX', 'Sent'])
        expect(folders[0].messageCount).toBe(7)
    })

    test('\\Noselect · \\NonExistent 메일함은 선택할 수 없으므로 폴더 목록에서 뺀다', async () => {
        mockMailboxes = [
            { path: 'INBOX', name: 'INBOX', specialUse: '\\Inbox', flags: new Set(['\\HasNoChildren']) },
            { path: '[Gmail]', name: '[Gmail]', flags: new Set(['\\Noselect', '\\HasChildren']) },
            { path: 'Ghost', name: 'Ghost', flags: new Set(['\\NonExistent']) },
            { path: 'Work', name: 'Work', flags: new Set() },
        ]
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const folders = await provider.fetchFolders()

        expect(folders.map((f) => f.id)).toEqual(['INBOX', 'Work'])
        expect(capturedStatusPaths).toEqual(['INBOX', 'Work'])
    })
})

describe('첨부 isInline 판정', () => {
    const RELATED_AND_INLINE_PDF_SOURCE = [
        'From: a@x.com',
        'To: b@y.com',
        'Subject: inline test',
        'MIME-Version: 1.0',
        'Content-Type: multipart/mixed; boundary="mix"',
        '',
        '--mix',
        'Content-Type: multipart/related; boundary="rel"',
        '',
        '--rel',
        'Content-Type: text/html; charset=utf-8',
        '',
        '<p><img src="cid:logo@x"></p>',
        '--rel',
        'Content-Type: image/png; name="logo.png"',
        'Content-Transfer-Encoding: base64',
        'Content-ID: <logo@x>',
        'Content-Disposition: inline; filename="logo.png"',
        '',
        'iVBORw0KGgo=',
        '--rel--',
        '--mix',
        'Content-Type: application/pdf; name="report.pdf"',
        'Content-Transfer-Encoding: base64',
        'Content-ID: <apple-pdf@x>',
        'Content-Disposition: inline; filename="report.pdf"',
        '',
        'JVBERi0=',
        '--mix--',
        '',
    ].join('\r\n')

    const RELATED_AND_INLINE_PDF_STRUCTURE = {
        type: 'multipart/mixed',
        childNodes: [
            {
                type: 'multipart/related',
                part: '1',
                childNodes: [
                    { type: 'text/html', part: '1.1' },
                    {
                        type: 'image/png',
                        part: '1.2',
                        disposition: 'inline',
                        dispositionParameters: { filename: 'logo.png' },
                        id: '<logo@x>',
                        size: 12,
                    },
                ],
            },
            {
                type: 'application/pdf',
                part: '2',
                disposition: 'inline',
                dispositionParameters: { filename: 'report.pdf' },
                id: '<apple-pdf@x>',
                size: 8,
            },
        ],
    }

    test('multipart/related 안의 cid 파트만 inline 이고, Content-Disposition: inline 인 PDF 는 첨부로 남는다', async () => {
        mockUids = [7]
        mockSourceByUid = { 7: Buffer.from(RELATED_AND_INLINE_PDF_SOURCE) }
        mockBodyStructureByUid = { 7: RELATED_AND_INLINE_PDF_STRUCTURE }
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', batchSize: 100 })

        expect(result.messages[0].attachments.map((a) => [a.id, a.filename, a.contentId, a.isInline])).toEqual([
            ['1.2', 'logo.png', 'logo@x', true],
            ['2', 'report.pdf', 'apple-pdf@x', false],
        ])
    })

    test('원문이 없으면 inline 으로 판정하지 않는다', async () => {
        mockUids = [8]
        mockBodyStructureByUid = { 8: RELATED_AND_INLINE_PDF_STRUCTURE }
        const provider = createImapProvider({ ...baseDeps })
        await provider.connect()
        const result = await provider.fetchMessages({ folderId: 'INBOX', batchSize: 100 })

        expect(result.messages[0].attachments.every((a) => !a.isInline)).toBe(true)
    })
})

describe('sendMessage 첨부 Content-ID', () => {
    test('contentId 가 있는 첨부는 nodemailer cid 로 넘긴다', async () => {
        const provider = createImapProvider({ ...baseDeps })
        const logo = Buffer.from('png-bytes')
        const report = Buffer.from('pdf-bytes')
        await provider.sendMessage({
            to: [{ name: '', address: 'to@test.com' }],
            subject: 'Fwd: Report',
            bodyHtml: '<p><img src="cid:logo@x"></p>',
            attachments: [
                { content: logo, filename: 'logo.png', mimeType: 'image/png', contentId: 'logo@x' },
                { content: report, filename: 'report.pdf', mimeType: 'application/pdf' },
            ],
        })

        expect(capturedSendMailOptions!.attachments).toEqual([
            { filename: 'logo.png', content: logo, contentType: 'image/png', cid: 'logo@x' },
            { filename: 'report.pdf', content: report, contentType: 'application/pdf', cid: undefined },
        ])
    })
})
