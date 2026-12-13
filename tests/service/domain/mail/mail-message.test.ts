import { describe, expect, test, mock } from 'bun:test'
import { createMailMessageService } from '../../../../service/domain/mail/mail-message'
import { ATTACHMENT_MAX_SIZE } from '../../../../service/domain/mail/mail-upload'
import { createAppError } from '../../../../lib/error'

const mockMessage = (overrides = {}) => ({
    id: 1,
    accountId: 1,
    folderId: 1,
    remoteMessageId: 'remote-1',
    messageIdHeader: '<msg-1@example.com>',
    threadId: 'thread-1',
    inReplyTo: null,
    referencesHeader: null,
    fromAddress: { name: 'Sender', address: 'sender@test.com' },
    toAddresses: [{ name: 'Receiver', address: 'receiver@test.com' }],
    ccAddresses: [],
    bccAddresses: [],
    subject: 'Test Subject',
    bodyHtml: '<p>Hello</p>',
    bodyText: 'Hello',
    snippet: 'Hello',
    isRead: false,
    isStarred: false,
    isDraft: false,
    hasAttachments: false,
    sentAt: new Date(),
    receivedAt: new Date(),
    uid: null,
    createdAt: new Date(),
    updatedAt: new Date(),
    attachments: [],
    ...overrides,
})

const mockAttachment = (overrides = {}) => ({
    id: 10,
    messageId: 1,
    remoteAttachmentId: 'att-remote-1',
    filename: 'file.pdf',
    mimeType: 'application/pdf',
    sizeBytes: 1024,
    contentId: null,
    isInline: false,
    r2Key: null,
    createdAt: new Date(),
    ...overrides,
})

const createMockDb = () => ({
    list: mock(() => Promise.resolve({ data: [mockMessage()], total: 1 })),
    getById: mock((id: number) => Promise.resolve(id === 1 ? mockMessage() : null)),
    getThread: mock(() => Promise.resolve([mockMessage()])),
    search: mock(() => Promise.resolve({ data: [mockMessage()], total: 1 })),
    updateFlags: mock(() => Promise.resolve()),
    moveMessages: mock(() => Promise.resolve()),
    deleteMessages: mock(() => Promise.resolve()),
    getByIds: mock(() => Promise.resolve([mockMessage()])),
    getAttachment: mock((id: number) => Promise.resolve(id === 10 ? mockAttachment() : null)),
    updateAttachmentR2Key: mock(() => Promise.resolve()),
    getAccountIdsByMessageIds: mock(() => Promise.resolve([{ messageId: 1, accountId: 1, remoteMessageId: 'remote-1', folderId: 1 }])),
    getSenderList: mock(() =>
        Promise.resolve([
            { address: 'alice@test.com', name: 'Alice' },
            { address: 'bob@test.com', name: '' },
        ]),
    ),
    countsByFolder: mock(() => Promise.resolve({ messageCount: 10, unreadCount: 3 })),
    updateFolderCounts: mock(() => Promise.resolve()),
    getFolderById: mock((id: number) => Promise.resolve({ id, accountId: 1, remoteFolderId: 'INBOX' })),
})

const mockProvider = () => ({
    connect: mock(() => Promise.resolve()),
    disconnect: mock(() => Promise.resolve()),
    testConnection: mock(() => Promise.resolve({ success: true })),
    fetchFolders: mock(() => Promise.resolve([])),
    fetchMessages: mock(() => Promise.resolve({ messages: [], deletedIds: [], newSyncCursor: null })),
    fetchMessageDetail: mock(() => Promise.resolve(null)),
    markRead: mock(() => Promise.resolve()),
    markUnread: mock(() => Promise.resolve()),
    markStarred: mock(() => Promise.resolve()),
    unmarkStarred: mock(() => Promise.resolve()),
    moveMessage: mock(() => Promise.resolve()),
    deleteMessage: mock(() => Promise.resolve()),
    downloadAttachment: mock(() => Promise.resolve({ content: Buffer.from('file-data'), filename: 'file.pdf', mimeType: 'application/pdf' })),
    sendMessage: mock(() => Promise.resolve({ messageId: 'sent-1' })),
})

const createMockAccountService = () => {
    const provider = mockProvider()
    return {
        list: mock(() => Promise.resolve([{ id: 1, userId: 'user-1', provider: 'gmail', email: 'test@gmail.com' }])),
        getById: mock(() => Promise.resolve({ id: 1, userId: 'user-1' })),
        create: mock(() => Promise.resolve({ id: 1 })),
        update: mock(() => Promise.resolve()),
        remove: mock(() => Promise.resolve()),
        testConnection: mock(() => Promise.resolve({ success: true })),
        getProvider: mock(() => Promise.resolve({ provider, account: { id: 1, userId: 'user-1' } })),
        updateSyncStatus: mock(() => Promise.resolve()),
        _provider: provider,
    }
}

const createDeps = (
    overrides: {
        db?: Partial<ReturnType<typeof createMockDb>>
        accountService?: Partial<ReturnType<typeof createMockAccountService>>
        storageService?: unknown
    } = {},
) => {
    const accountService = { ...createMockAccountService(), ...overrides.accountService }
    return {
        db: { ...createMockDb(), ...overrides.db } as ReturnType<typeof createMockDb>,
        accountService: accountService as unknown as ReturnType<typeof createMockAccountService>,
        ...(overrides.storageService !== undefined ? { storageService: overrides.storageService as never } : {}),
    }
}

describe('createMailMessageService', () => {
    describe('list', () => {
        test('메시지 목록을 반환한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            const result = await service.list('user-1', {})
            expect(result.data).toHaveLength(1)
            expect(result.total).toBe(1)
        })

        test('기본 페이지네이션을 적용한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await service.list('user-1', {})
            expect(deps.db.list).toHaveBeenCalledWith(expect.objectContaining({ page: 1, limit: 20 }))
        })

        test('필터를 전달한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await service.list('user-1', { accountId: 1, isRead: true, page: 2, limit: 10 })
            expect(deps.db.list).toHaveBeenCalledWith(
                expect.objectContaining({
                    accountId: 1,
                    isRead: true,
                    page: 2,
                    limit: 10,
                }),
            )
        })
    })

    describe('search', () => {
        test('검색 결과를 반환한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            const result = await service.search('user-1', { q: 'hello' })
            expect(result.data).toHaveLength(1)
            expect(result.total).toBe(1)
        })

        test('excludeJunk 기본값 true와 페이지네이션 기본값을 db.search에 전달한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await service.search('user-1', { q: 'hello' })
            expect(deps.db.search).toHaveBeenCalledWith(
                expect.objectContaining({ userId: 'user-1', q: 'hello', excludeJunk: true, page: 1, limit: 20 }),
            )
        })

        test('excludeJunk=false를 그대로 전달한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await service.search('user-1', { q: 'hello', excludeJunk: false })
            expect(deps.db.search).toHaveBeenCalledWith(expect.objectContaining({ excludeJunk: false }))
        })

        test('q 없이 필터만으로 검색할 수 있다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await service.search('user-1', { isStarred: true })
            expect(deps.db.search).toHaveBeenCalledWith(expect.objectContaining({ q: undefined, isStarred: true, excludeJunk: true }))
        })

        test('모든 구조화 필터를 db.search로 전달한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            const dateFrom = new Date('2024-01-01T00:00:00.000Z')
            const dateTo = new Date('2024-02-01T00:00:00.000Z')
            await service.search('user-1', {
                q: 'hi',
                accountId: 2,
                folderId: 5,
                fromAddress: 'alice',
                toAddress: 'bob',
                hasAttachment: true,
                isRead: false,
                isStarred: true,
                dateFrom,
                dateTo,
                excludeJunk: false,
                page: 3,
                limit: 10,
            })
            expect(deps.db.search).toHaveBeenCalledWith({
                userId: 'user-1',
                q: 'hi',
                accountId: 2,
                folderId: 5,
                fromAddress: 'alice',
                toAddress: 'bob',
                hasAttachment: true,
                isRead: false,
                isStarred: true,
                dateFrom,
                dateTo,
                excludeJunk: false,
                page: 3,
                limit: 10,
            })
        })
    })

    describe('getById', () => {
        test('소유한 메시지를 반환한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            const result = await service.getById('user-1', 1)
            expect(result.id).toBe(1)
        })

        test('없는 메시지는 에러를 발생시킨다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await expect(service.getById('user-1', 999)).rejects.toMatchObject({
                code: 'MAIL_MESSAGE_NOT_FOUND',
            })
        })

        test('다른 사용자의 메시지는 에러를 발생시킨다', async () => {
            const deps = createDeps({
                accountService: {
                    list: mock(() => Promise.resolve([{ id: 2, userId: 'user-2' }])),
                } as never,
            })
            const service = createMailMessageService(deps)
            await expect(service.getById('user-2', 1)).rejects.toMatchObject({
                code: 'MAIL_MESSAGE_NOT_FOUND',
            })
        })

        test('안읽은 메시지는 로컬 읽음 갱신을 await 하고 원격 반영은 기다리지 않는다', async () => {
            const accountService = createMockAccountService()
            let releaseProvider = () => {}
            accountService._provider.connect = mock(
                () =>
                    new Promise<void>((resolve) => {
                        releaseProvider = resolve
                    }),
            )
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)

            const result = await service.getById('user-1', 1)

            expect(result.isRead).toBe(false)
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1], { isRead: true })
            expect(deps.db.updateFolderCounts).toHaveBeenCalledWith(1, 10, 3)
            expect(accountService._provider.markRead).not.toHaveBeenCalled()
            releaseProvider()
        })

        test('이미 읽은 메시지는 읽음 갱신을 하지 않는다', async () => {
            const deps = createDeps({ db: { getById: mock(() => Promise.resolve(mockMessage({ isRead: true }))) } as never })
            const service = createMailMessageService(deps)
            await service.getById('user-1', 1)

            expect(deps.db.updateFlags).not.toHaveBeenCalled()
        })

        test('읽음 갱신이 실패해도 상세 조회는 성공한다', async () => {
            const deps = createDeps({ db: { updateFlags: mock(() => Promise.reject(new Error('db down'))) } as never })
            const service = createMailMessageService(deps)
            const result = await service.getById('user-1', 1)

            expect(result.id).toBe(1)
        })

        test('markRead: false 면 안읽은 메시지도 읽음 처리하지 않는다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            const result = await service.getById('user-1', 1, { markRead: false })

            expect(result.isRead).toBe(false)
            expect(deps.db.updateFlags).not.toHaveBeenCalled()
            expect(deps.db.updateFolderCounts).not.toHaveBeenCalled()
            expect(accountService.getProvider).not.toHaveBeenCalled()
        })

        test('markRead: true 는 생략과 같다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await service.getById('user-1', 1, { markRead: true })

            expect(deps.db.updateFlags).toHaveBeenCalledWith([1], { isRead: true })
        })
    })

    describe('일괄 처리에서 일부 id 가 없을 때', () => {
        const onlyFirstFound = {
            getAccountIdsByMessageIds: mock(() => Promise.resolve([{ messageId: 1, accountId: 1, remoteMessageId: 'remote-1', folderId: 1 }])),
        }

        test('플래그는 찾은 메시지만 갱신하고 404 를 내지 않는다', async () => {
            const deps = createDeps({ db: onlyFirstFound as never })
            const service = createMailMessageService(deps)
            await service.markRead('user-1', [1, 99])
            await service.markStarred('user-1', [1, 99])

            expect(deps.db.updateFlags).toHaveBeenCalledWith([1], { isRead: true })
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1], { isStarred: true })
        })

        test('같은 id 가 중복돼도 실패하지 않는다', async () => {
            const deps = createDeps({ db: onlyFirstFound as never })
            const service = createMailMessageService(deps)
            await service.markUnread('user-1', [1, 1])

            expect(deps.db.updateFlags).toHaveBeenCalledWith([1], { isRead: false })
        })

        test('이동은 찾은 메시지만 옮긴다', async () => {
            const deps = createDeps({ db: onlyFirstFound as never })
            const service = createMailMessageService(deps)
            await service.moveToFolder('user-1', [1, 99], 2)

            expect(deps.db.moveMessages).toHaveBeenCalledWith([{ messageId: 1 }], 2)
        })

        test('삭제는 찾은 메시지만 지운다', async () => {
            const deps = createDeps({ db: onlyFirstFound as never })
            const service = createMailMessageService(deps)
            await service.deleteMessages('user-1', [1, 99])

            expect(deps.db.deleteMessages).toHaveBeenCalledWith([1])
        })

        test('하나도 없으면 지금처럼 MAIL_MESSAGE_NOT_FOUND 다', async () => {
            const deps = createDeps({ db: { getAccountIdsByMessageIds: mock(() => Promise.resolve([])) } as never })
            const service = createMailMessageService(deps)

            await expect(service.markRead('user-1', [99])).rejects.toMatchObject({ code: 'MAIL_MESSAGE_NOT_FOUND' })
            await expect(service.moveToFolder('user-1', [99], 2)).rejects.toMatchObject({ code: 'MAIL_MESSAGE_NOT_FOUND' })
            await expect(service.deleteMessages('user-1', [99])).rejects.toMatchObject({ code: 'MAIL_MESSAGE_NOT_FOUND' })
            expect(deps.db.updateFlags).not.toHaveBeenCalled()
            expect(deps.db.moveMessages).not.toHaveBeenCalled()
            expect(deps.db.deleteMessages).not.toHaveBeenCalled()
        })
    })

    describe('이동·삭제 뒤 폴더 카운트 재계산', () => {
        test('이동하면 출발·도착 폴더 카운트를 다시 센다', async () => {
            const deps = createDeps({
                db: {
                    getAccountIdsByMessageIds: mock(() =>
                        Promise.resolve([
                            { messageId: 1, accountId: 1, remoteMessageId: 'remote-1', folderId: 1 },
                            { messageId: 2, accountId: 1, remoteMessageId: 'remote-2', folderId: 3 },
                        ]),
                    ),
                    countsByFolder: mock((folderId: number) => Promise.resolve({ messageCount: folderId * 10, unreadCount: folderId })),
                } as never,
            })
            const service = createMailMessageService(deps)
            await service.moveToFolder('user-1', [1, 2], 2)

            expect(deps.db.updateFolderCounts).toHaveBeenCalledTimes(3)
            expect(deps.db.updateFolderCounts).toHaveBeenCalledWith(1, 10, 1)
            expect(deps.db.updateFolderCounts).toHaveBeenCalledWith(3, 30, 3)
            expect(deps.db.updateFolderCounts).toHaveBeenCalledWith(2, 20, 2)
        })

        test('삭제하면 출발 폴더 카운트를 다시 센다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await service.deleteMessages('user-1', [1])

            expect(deps.db.countsByFolder).toHaveBeenCalledWith(1)
            expect(deps.db.updateFolderCounts).toHaveBeenCalledWith(1, 10, 3)
        })

        test('원격 이동이 실패해도 DB 이동 뒤 카운트를 다시 센다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.moveMessage = mock(() => Promise.reject(createAppError('MAIL_PROVIDER_ERROR')))
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.moveToFolder('user-1', [1], 2)

            expect(deps.db.updateFolderCounts).toHaveBeenCalledWith(1, 10, 3)
            expect(deps.db.updateFolderCounts).toHaveBeenCalledWith(2, 10, 3)
        })
    })

    describe('markAllRead', () => {
        const unreadRows = [
            { id: 1, remoteMessageId: 'r-1', folderId: 1 },
            { id: 2, remoteMessageId: 'r-2', folderId: 2 },
        ]

        test('DB 읽음 갱신과 폴더 카운트를 원격 반영보다 먼저 한다', async () => {
            const order: string[] = []
            const accountService = createMockAccountService()
            accountService._provider.connect = mock(() => {
                order.push('connect')
                return Promise.resolve()
            })
            accountService._provider.markRead = mock(() => {
                order.push('remote')
                return Promise.resolve()
            })
            const deps = createDeps({
                accountService: accountService as never,
                db: {
                    getUnreadMessages: mock(() => Promise.resolve(unreadRows)),
                    updateFlags: mock(() => {
                        order.push('db')
                        return Promise.resolve()
                    }),
                    updateFolderCounts: mock(() => {
                        order.push('count')
                        return Promise.resolve()
                    }),
                } as never,
            })
            const service = createMailMessageService(deps)
            const result = await service.markAllRead('user-1', { accountId: 1 })

            expect(result).toEqual({ updated: 2 })
            expect(order).toEqual(['db', 'count', 'count', 'connect', 'remote', 'remote'])
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1, 2], { isRead: true })
        })

        test('원격 연결이 끝나지 않아도 DB 갱신은 이미 끝나 있다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.connect = mock(() => new Promise<void>(() => {}))
            const deps = createDeps({
                accountService: accountService as never,
                db: { getUnreadMessages: mock(() => Promise.resolve(unreadRows)) } as never,
            })
            const service = createMailMessageService(deps)
            void service.markAllRead('user-1', { accountId: 1 })
            await new Promise((resolve) => setTimeout(resolve, 0))

            expect(accountService._provider.connect).toHaveBeenCalled()
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1, 2], { isRead: true })
            expect(deps.db.updateFolderCounts).toHaveBeenCalledTimes(2)
        })

        test('원격 반영이 실패해도 DB 는 읽음으로 남고 성공 응답한다', async () => {
            const accountService = createMockAccountService()
            accountService.getProvider = mock(() => Promise.reject(createAppError('MAIL_CONNECTION_FAILED'))) as never
            const deps = createDeps({
                accountService: accountService as never,
                db: { getUnreadMessages: mock(() => Promise.resolve(unreadRows)) } as never,
            })
            const service = createMailMessageService(deps)
            const result = await service.markAllRead('user-1', { accountId: 1 })

            expect(result).toEqual({ updated: 2 })
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1, 2], { isRead: true })
        })
    })

    describe('markRead', () => {
        test('DB와 프로바이더를 업데이트한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await service.markRead('user-1', [1])
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1], { isRead: true })
        })

        test('프로바이더 실패 시에도 DB는 업데이트한다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.markRead = mock(() => Promise.reject(new Error('fail')))
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.markRead('user-1', [1])
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1], { isRead: true })
        })

        test('markRead 후 폴더 unread 카운트가 감소한다', async () => {
            const deps = createDeps({
                db: {
                    countsByFolder: mock(() => Promise.resolve({ messageCount: 10, unreadCount: 2 })),
                } as never,
            })
            const service = createMailMessageService(deps)
            await service.markRead('user-1', [1])
            expect(deps.db.updateFolderCounts).toHaveBeenCalledWith(1, 10, 2)
        })
    })

    describe('markUnread', () => {
        test('DB를 업데이트한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await service.markUnread('user-1', [1])
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1], { isRead: false })
        })
    })

    describe('markStarred / unmarkStarred (개별 메시지 단위)', () => {
        test('전달한 메시지에만 isStarred=true가 되고 thread로 확장되지 않는다', async () => {
            const deps = createDeps({
                db: {
                    getAccountIdsByMessageIds: mock(() =>
                        Promise.resolve([{ messageId: 1, accountId: 1, remoteMessageId: 'remote-1', folderId: 1 }]),
                    ),
                } as never,
            })
            const service = createMailMessageService(deps)
            await service.markStarred('user-1', [1])
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1], { isStarred: true })
        })

        test('전달한 메시지에만 isStarred=false가 되고 thread로 확장되지 않는다', async () => {
            const deps = createDeps({
                db: {
                    getAccountIdsByMessageIds: mock(() =>
                        Promise.resolve([{ messageId: 2, accountId: 1, remoteMessageId: 'remote-2', folderId: 1 }]),
                    ),
                } as never,
            })
            const service = createMailMessageService(deps)
            await service.unmarkStarred('user-1', [2])
            expect(deps.db.updateFlags).toHaveBeenCalledWith([2], { isStarred: false })
        })

        test('여러 메시지를 전달하면 그 메시지들에만 별표가 걸린다', async () => {
            const deps = createDeps({
                db: {
                    getAccountIdsByMessageIds: mock(() =>
                        Promise.resolve([
                            { messageId: 1, accountId: 1, remoteMessageId: 'remote-1', folderId: 1 },
                            { messageId: 2, accountId: 1, remoteMessageId: 'remote-2', folderId: 1 },
                        ]),
                    ),
                } as never,
            })
            const service = createMailMessageService(deps)
            await service.markStarred('user-1', [1, 2])
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1, 2], { isStarred: true })
        })
    })

    describe('markRead / markUnread (thread로 확장되지 않음)', () => {
        test('markRead는 주어진 id만 처리한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await service.markRead('user-1', [1])
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1], { isRead: true })
        })

        test('markUnread도 주어진 id만 처리한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await service.markUnread('user-1', [1])
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1], { isRead: false })
        })
    })

    describe('reply', () => {
        test('In-Reply-To와 References 헤더를 설정한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.reply('user-1', 1, { bodyHtml: '<p>Reply</p>' })

            const sendCall = accountService._provider.sendMessage.mock.calls[0][0] as Record<string, unknown>
            expect(sendCall.inReplyTo).toBe('<msg-1@example.com>')
            expect(sendCall.references).toContain('<msg-1@example.com>')
        })

        test('Re: 접두사를 추가한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.reply('user-1', 1, { bodyText: 'Reply' })

            const sendCall = accountService._provider.sendMessage.mock.calls[0][0] as Record<string, unknown>
            expect(sendCall.subject).toBe('Re: Test Subject')
        })

        test('to 미지정 시 원본 발신자를 사용한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.reply('user-1', 1, { bodyText: 'Reply' })

            const sendCall = accountService._provider.sendMessage.mock.calls[0][0] as Record<string, unknown>
            const to = sendCall.to as Array<{ name: string; address: string }>
            expect(to[0].address).toBe('sender@test.com')
        })

        test('원본 메시지가 없으면 에러를 발생시킨다', async () => {
            const deps = createDeps({
                db: { getById: mock(() => Promise.resolve(null)) } as never,
            })
            const service = createMailMessageService(deps)
            await expect(service.reply('user-1', 999, { bodyText: 'Reply' })).rejects.toMatchObject({
                code: 'MAIL_MESSAGE_NOT_FOUND',
            })
        })

        test('원문 threadId 를 provider 에 넘긴다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.reply('user-1', 1, { bodyText: 'Reply' })

            const sendCall = accountService._provider.sendMessage.mock.calls[0][0] as Record<string, unknown>
            expect(sendCall.threadId).toBe('thread-1')
        })

        test('원문 threadId 가 없으면 threadId 를 넘기지 않는다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService: accountService as never,
                db: { getById: mock(() => Promise.resolve(mockMessage({ threadId: null }))) } as never,
            })
            const service = createMailMessageService(deps)
            await service.reply('user-1', 1, { bodyText: 'Reply' })

            const sendCall = accountService._provider.sendMessage.mock.calls[0][0] as Record<string, unknown>
            expect(sendCall.threadId).toBeUndefined()
        })

        test('제목에 이미 답장 접두가 있으면 다시 붙이지 않는다', async () => {
            for (const subject of ['RE: 회의', 're:회의', 'Re : 회의', '회신: 회의', '답장: 회의']) {
                const accountService = createMockAccountService()
                const deps = createDeps({
                    accountService: accountService as never,
                    db: { getById: mock(() => Promise.resolve(mockMessage({ subject }))) } as never,
                })
                const service = createMailMessageService(deps)
                await service.reply('user-1', 1, { bodyText: 'Reply' })

                const sendCall = accountService._provider.sendMessage.mock.calls[0][0] as Record<string, unknown>
                expect(sendCall.subject).toBe(subject)
            }
        })

        test('전달 접두만 있는 제목에는 답장 접두를 붙인다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService: accountService as never,
                db: { getById: mock(() => Promise.resolve(mockMessage({ subject: 'Fwd: 회의' }))) } as never,
            })
            const service = createMailMessageService(deps)
            await service.reply('user-1', 1, { bodyText: 'Reply' })

            const sendCall = accountService._provider.sendMessage.mock.calls[0][0] as Record<string, unknown>
            expect(sendCall.subject).toBe('Re: Fwd: 회의')
        })
    })

    describe('forward', () => {
        test('Fwd: 접두사를 추가한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.forward('user-1', 1, {
                to: [{ name: 'Third', address: 'third@test.com' }],
            })

            const sendCall = accountService._provider.sendMessage.mock.calls[0][0] as Record<string, unknown>
            expect(sendCall.subject).toBe('Fwd: Test Subject')
        })

        test('원본 본문을 포함한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.forward('user-1', 1, {
                to: [{ name: 'Third', address: 'third@test.com' }],
            })

            const sendCall = accountService._provider.sendMessage.mock.calls[0][0] as Record<string, unknown>
            expect(sendCall.bodyHtml as string).toContain('Forwarded message')
            expect(sendCall.bodyHtml as string).toContain('sender@test.com')
        })

        test('보낸 본문 + Forwarded 머리 + 원문 본문 순서로 조립한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService: accountService as never,
                db: { getById: mock(() => Promise.resolve(mockMessage({ bodyHtml: '<p>ORIG</p>' }))) } as never,
            })
            const service = createMailMessageService(deps)
            await service.forward('user-1', 1, {
                to: [{ name: 'Third', address: 'third@test.com' }],
                bodyHtml: '<p>COMMENT</p>',
            })

            const body = (accountService._provider.sendMessage.mock.calls[0][0] as Record<string, unknown>).bodyHtml as string
            const commentIndex = body.indexOf('<p>COMMENT</p>')
            const headerIndex = body.indexOf('---------- Forwarded message ----------')
            const originalIndex = body.indexOf('<p>ORIG</p>')
            expect(commentIndex).toBe(0)
            expect(headerIndex).toBeGreaterThan(commentIndex)
            expect(originalIndex).toBeGreaterThan(headerIndex)
        })

        test('보낸 본문이 없으면 Forwarded 머리부터 시작하고 원문을 싣는다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService: accountService as never,
                db: { getById: mock(() => Promise.resolve(mockMessage({ bodyHtml: '<p>ORIG</p>' }))) } as never,
            })
            const service = createMailMessageService(deps)
            await service.forward('user-1', 1, { to: [{ name: 'Third', address: 'third@test.com' }] })

            const body = (accountService._provider.sendMessage.mock.calls[0][0] as Record<string, unknown>).bodyHtml as string
            expect(body.startsWith('<br/><br/>---------- Forwarded message ----------')).toBe(true)
            expect(body).toContain('<p>ORIG</p>')
        })

        test('원문에 HTML 이 없으면 bodyText 를 이스케이프해 싣는다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService: accountService as never,
                db: { getById: mock(() => Promise.resolve(mockMessage({ bodyHtml: null, bodyText: '1 < 2\n<script>x</script>' }))) } as never,
            })
            const service = createMailMessageService(deps)
            await service.forward('user-1', 1, { to: [{ name: 'Third', address: 'third@test.com' }], bodyHtml: '<p>COMMENT</p>' })

            const body = (accountService._provider.sendMessage.mock.calls[0][0] as Record<string, unknown>).bodyHtml as string
            expect(body).toContain('1 &lt; 2<br/>&lt;script&gt;x&lt;/script&gt;')
            expect(body).not.toContain('<script>')
        })

        test('제목에 이미 전달 접두가 있으면 다시 붙이지 않는다', async () => {
            for (const subject of ['Fwd: a', 'FW: a', 'fwd:a', '전달: a']) {
                const accountService = createMockAccountService()
                const deps = createDeps({
                    accountService: accountService as never,
                    db: { getById: mock(() => Promise.resolve(mockMessage({ subject }))) } as never,
                })
                const service = createMailMessageService(deps)
                await service.forward('user-1', 1, { to: [{ name: 'Third', address: 'third@test.com' }] })

                const sendCall = accountService._provider.sendMessage.mock.calls[0][0] as Record<string, unknown>
                expect(sendCall.subject).toBe(subject)
            }
        })

        describe('원문 첨부', () => {
            const logoAttachment = mockAttachment({
                id: 10,
                remoteAttachmentId: 'att-logo',
                filename: 'logo.png',
                mimeType: 'image/png',
                contentId: 'logo@x',
                isInline: true,
            })
            const pdfAttachment = mockAttachment({ id: 11, remoteAttachmentId: 'att-pdf', filename: 'report.pdf', contentId: 'f_report' })
            const originalWithAttachments = mockMessage({
                bodyHtml: '<p><img src="cid:logo@x"></p>',
                isRead: true,
                attachments: [logoAttachment, pdfAttachment],
            })
            const attachmentDb = {
                getById: mock(() => Promise.resolve(originalWithAttachments)),
                getAttachment: mock((id: number) => Promise.resolve([logoAttachment, pdfAttachment].find((a) => a.id === id) ?? null)),
            }
            const createAttachmentAccountService = (sizes: Record<string, number> = {}) => {
                const accountService = createMockAccountService()
                accountService._provider.downloadAttachment = mock((_messageId: string, remoteAttachmentId: string) =>
                    Promise.resolve({
                        content: sizes[remoteAttachmentId] ? Buffer.alloc(sizes[remoteAttachmentId]) : Buffer.from(`bytes-${remoteAttachmentId}`),
                        filename: 'ignored',
                        mimeType: 'application/octet-stream',
                    }),
                ) as never
                return accountService
            }

            test('본문이 cid 로 참조하는 파트는 같은 Content-ID 로, 나머지는 일반 첨부로 싣는다', async () => {
                const accountService = createAttachmentAccountService()
                const deps = createDeps({ accountService: accountService as never, db: attachmentDb as never })
                const service = createMailMessageService(deps)
                await service.forward('user-1', 1, { to: [{ name: 'Third', address: 'third@test.com' }] })

                const sendCall = accountService._provider.sendMessage.mock.calls[0][0] as { attachments: Record<string, unknown>[] }
                expect(sendCall.attachments).toEqual([
                    { content: Buffer.from('bytes-att-logo'), filename: 'logo.png', mimeType: 'image/png', contentId: 'logo@x' },
                    { content: Buffer.from('bytes-att-pdf'), filename: 'report.pdf', mimeType: 'application/pdf', contentId: undefined },
                ])
            })

            test('사용자가 올린 첨부(attachmentIds)를 원문 첨부 뒤에 합친다', async () => {
                const accountService = createAttachmentAccountService()
                const uploadService = {
                    resolveForSend: mock(() => Promise.resolve([{ content: Buffer.from('upload'), filename: 'mine.txt', mimeType: 'text/plain' }])),
                }
                const deps = {
                    ...createDeps({ accountService: accountService as never, db: attachmentDb as never }),
                    uploadService: uploadService as never,
                }
                const service = createMailMessageService(deps)
                await service.forward('user-1', 1, { to: [{ name: 'Third', address: 'third@test.com' }], attachmentIds: [5] })

                expect(uploadService.resolveForSend).toHaveBeenCalledWith([5], 'user-1')
                const sendCall = accountService._provider.sendMessage.mock.calls[0][0] as { attachments: { filename: string }[] }
                expect(sendCall.attachments.map((a) => a.filename)).toEqual(['logo.png', 'report.pdf', 'mine.txt'])
            })

            test('합계가 업로드 상한을 넘으면 MAIL_UPLOAD_TOO_LARGE 로 발송하지 않는다', async () => {
                const accountService = createAttachmentAccountService({ 'att-pdf': ATTACHMENT_MAX_SIZE })
                const uploadService = {
                    resolveForSend: mock(() => Promise.resolve([{ content: Buffer.from('x'), filename: 'mine.txt', mimeType: 'text/plain' }])),
                }
                const deps = {
                    ...createDeps({ accountService: accountService as never, db: attachmentDb as never }),
                    uploadService: uploadService as never,
                }
                const service = createMailMessageService(deps)

                await expect(
                    service.forward('user-1', 1, { to: [{ name: 'Third', address: 'third@test.com' }], attachmentIds: [5] }),
                ).rejects.toMatchObject({ code: 'MAIL_UPLOAD_TOO_LARGE' })
                expect(accountService._provider.sendMessage).not.toHaveBeenCalled()
            })

            test('조립한 본문의 바이트 수도 합계에 넣어, 본문과 첨부가 각각 상한 아래여도 합이 넘으면 발송하지 않는다', async () => {
                const halfLimit = ATTACHMENT_MAX_SIZE / 2
                const accountService = createAttachmentAccountService({ 'att-pdf': halfLimit })
                const largeBodyOriginal = mockMessage({
                    bodyHtml: `<p>${'가'.repeat(Math.ceil(halfLimit / 3))}</p>`,
                    isRead: true,
                    attachments: [pdfAttachment],
                })
                const deps = createDeps({
                    accountService: accountService as never,
                    db: { ...attachmentDb, getById: mock(() => Promise.resolve(largeBodyOriginal)) } as never,
                })
                const service = createMailMessageService(deps)

                await expect(service.forward('user-1', 1, { to: [{ name: 'Third', address: 'third@test.com' }] })).rejects.toMatchObject({
                    code: 'MAIL_UPLOAD_TOO_LARGE',
                })
                expect(accountService._provider.sendMessage).not.toHaveBeenCalled()
            })

            test('원문 첨부를 내려받지 못하면 발송하지 않고 실패한다', async () => {
                const accountService = createMockAccountService()
                accountService._provider.downloadAttachment = mock(() => Promise.reject({ status: 500 })) as never
                const deps = createDeps({ accountService: accountService as never, db: attachmentDb as never })
                const service = createMailMessageService(deps)

                await expect(service.forward('user-1', 1, { to: [{ name: 'Third', address: 'third@test.com' }] })).rejects.toMatchObject({
                    code: 'MAIL_ATTACHMENT_DOWNLOAD_FAILED',
                })
                expect(accountService._provider.sendMessage).not.toHaveBeenCalled()
            })
        })
    })

    describe('send 첨부 병합', () => {
        test('업로드 첨부를 기존 attachments 뒤에 합친다', async () => {
            const accountService = createMockAccountService()
            const uploadService = {
                resolveForSend: mock(() => Promise.resolve([{ content: Buffer.from('upload'), filename: 'mine.txt', mimeType: 'text/plain' }])),
            }
            const deps = { ...createDeps({ accountService: accountService as never }), uploadService: uploadService as never }
            const service = createMailMessageService(deps)
            await service.send('user-1', 1, {
                to: [{ name: 'To', address: 'to@test.com' }],
                subject: 'Hi',
                attachments: [{ content: Buffer.from('orig'), filename: 'orig.pdf', mimeType: 'application/pdf' }],
                attachmentIds: [5],
            })

            const sendCall = accountService._provider.sendMessage.mock.calls[0][0] as { attachments: { filename: string }[] }
            expect(sendCall.attachments.map((a) => a.filename)).toEqual(['orig.pdf', 'mine.txt'])
        })
    })

    describe('downloadAttachment', () => {
        test('R2 캐시 히트 시 R2에서 반환한다', async () => {
            const storageService = {
                upload: mock(() => Promise.resolve()),
                getUrl: mock(() => 'https://r2.example.com/file'),
                download: mock(() => Promise.resolve(Buffer.from('cached'))),
            }
            const deps = createDeps({
                db: { getAttachment: mock(() => Promise.resolve(mockAttachment({ r2Key: 'mail/att/1' }))) } as never,
                storageService,
            })
            const service = createMailMessageService(deps)
            const result = await service.downloadAttachment('user-1', 1, 10)
            expect(result.content.toString()).toBe('cached')
            expect(storageService.download).toHaveBeenCalledWith('mail/att/1')
        })

        test('R2 미스 시 프로바이더에서 가져와 R2에 저장한다', async () => {
            const storageService = {
                upload: mock(() => Promise.resolve()),
                getUrl: mock(() => 'https://r2.example.com/file'),
                download: mock(() => Promise.resolve(null)),
            }
            const accountService = createMockAccountService()
            const deps = createDeps({
                db: { getAttachment: mock(() => Promise.resolve(mockAttachment({ r2Key: 'mail/att/1' }))) } as never,
                accountService: accountService as never,
                storageService,
            })
            const service = createMailMessageService(deps)
            const result = await service.downloadAttachment('user-1', 1, 10)
            expect(result.filename).toBe('file.pdf')
            expect(storageService.upload).toHaveBeenCalledTimes(1)
        })

        test('storageService 없으면 프로바이더에서 직접 반환한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            const result = await service.downloadAttachment('user-1', 1, 10)
            expect(result.filename).toBe('file.pdf')
        })

        test('프로바이더 다운로드 실패는 MAIL_ATTACHMENT_DOWNLOAD_FAILED로 변환된다 (INTERNAL_ERROR 아님)', async () => {
            const accountService = createMockAccountService()
            accountService._provider.downloadAttachment = mock(() => Promise.reject(new Error('Gmail API error 404'))) as never
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await expect(service.downloadAttachment('user-1', 1, 10)).rejects.toMatchObject({ code: 'MAIL_ATTACHMENT_DOWNLOAD_FAILED' })
        })

        test('R2 캐시 저장이 실패해도 내려받은 콘텐츠를 반환한다', async () => {
            const storageService = {
                upload: mock(() => Promise.reject(new Error('R2 upload down'))),
                getUrl: mock(() => 'https://r2.example.com/file'),
                download: mock(() => Promise.resolve(null)),
            }
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService: accountService as never, storageService })
            const service = createMailMessageService(deps)
            const result = await service.downloadAttachment('user-1', 1, 10)
            expect(result.content.toString()).toBe('file-data')
            expect(result.filename).toBe('file.pdf')
        })

        test('R2 캐시 읽기가 실패하면 프로바이더로 폴백한다', async () => {
            const storageService = {
                upload: mock(() => Promise.resolve()),
                getUrl: mock(() => 'https://r2.example.com/file'),
                download: mock(() => Promise.reject(new Error('R2 read down'))),
            }
            const accountService = createMockAccountService()
            const deps = createDeps({
                db: { getAttachment: mock(() => Promise.resolve(mockAttachment({ r2Key: 'mail/att/1' }))) } as never,
                accountService: accountService as never,
                storageService,
            })
            const service = createMailMessageService(deps)
            const result = await service.downloadAttachment('user-1', 1, 10)
            expect(result.filename).toBe('file.pdf')
            expect(accountService._provider.downloadAttachment).toHaveBeenCalled()
        })

        test('메시지 폴더의 remoteFolderId를 provider.downloadAttachment에 전달한다 (IMAP UID 조회용)', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                db: { getFolderById: mock(() => Promise.resolve({ id: 7, accountId: 1, remoteFolderId: 'Archive' })) } as never,
                accountService: accountService as never,
            })
            const service = createMailMessageService(deps)
            await service.downloadAttachment('user-1', 1, 10)
            expect(accountService._provider.downloadAttachment).toHaveBeenCalledWith(expect.anything(), expect.anything(), 'Archive')
        })

        test('stale remote id면 메시지를 재조회해 fresh id로 재시도한다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.downloadAttachment = mock((_mid: string, aid: string) =>
                aid === 'att-remote-FRESH'
                    ? Promise.resolve({ content: Buffer.from('recovered'), filename: 'file.pdf', mimeType: 'application/pdf' })
                    : Promise.reject(new Error('Gmail API error 404')),
            ) as never
            accountService._provider.fetchMessageDetail = mock(() =>
                Promise.resolve({
                    attachments: [
                        {
                            id: 'att-remote-FRESH',
                            filename: 'file.pdf',
                            mimeType: 'application/pdf',
                            sizeBytes: 1024,
                            contentId: null,
                            isInline: false,
                        },
                    ],
                }),
            ) as never
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            const result = await service.downloadAttachment('user-1', 1, 10)
            expect(result.content.toString()).toBe('recovered')
        })

        test('재조회로도 매칭 실패하면 원본 에러를 MAIL_ATTACHMENT_DOWNLOAD_FAILED로 던진다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.downloadAttachment = mock(() => Promise.reject(new Error('Gmail API error 404'))) as never
            accountService._provider.fetchMessageDetail = mock(() => Promise.resolve({ attachments: [] })) as never
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await expect(service.downloadAttachment('user-1', 1, 10)).rejects.toMatchObject({ code: 'MAIL_ATTACHMENT_DOWNLOAD_FAILED' })
        })

        test('재조회 결과 id가 동일하면 재시도하지 않고 실패한다 (무한 루프 방지)', async () => {
            const accountService = createMockAccountService()
            const dl = mock(() => Promise.reject(new Error('Gmail API error 403')))
            accountService._provider.downloadAttachment = dl as never
            accountService._provider.fetchMessageDetail = mock(() =>
                Promise.resolve({
                    attachments: [
                        { id: 'att-remote-1', filename: 'file.pdf', mimeType: 'application/pdf', sizeBytes: 1024, contentId: null, isInline: false },
                    ],
                }),
            ) as never
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await expect(service.downloadAttachment('user-1', 1, 10)).rejects.toMatchObject({ code: 'MAIL_ATTACHMENT_DOWNLOAD_FAILED' })
            expect(dl).toHaveBeenCalledTimes(1)
        })
    })

    describe('moveToFolder', () => {
        test('프로바이더에 source folder remoteFolderId를 전달한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.moveToFolder('user-1', [1], 2)

            expect(accountService._provider.moveMessage).toHaveBeenCalled()
            expect(deps.db.moveMessages).toHaveBeenCalledWith([{ messageId: 1 }], 2)
        })

        test('프로바이더 실패 시에도 DB는 업데이트한다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.moveMessage = mock(() => Promise.reject(new Error('fail')))
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.moveToFolder('user-1', [1], 2)
            expect(deps.db.moveMessages).toHaveBeenCalledWith([{ messageId: 1 }], 2)
        })

        test('다른 계정의 targetFolderId로 이동 시 에러를 발생시킨다 (IDOR 방어)', async () => {
            const deps = createDeps({
                db: {
                    getFolderById: mock(() => Promise.resolve({ id: 99, accountId: 999, remoteFolderId: 'OTHER' })),
                } as never,
            })
            const service = createMailMessageService(deps)
            await expect(service.moveToFolder('user-1', [1], 99)).rejects.toMatchObject({
                code: 'MAIL_FOLDER_NOT_FOUND',
            })
        })

        test('선택한 메일에 대상 폴더와 다른 계정 메일이 섞이면 거부하고 DB·원격을 바꾸지 않는다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService: accountService as never,
                db: {
                    getAccountIdsByMessageIds: mock(() =>
                        Promise.resolve([
                            { messageId: 1, accountId: 1, remoteMessageId: 'remote-1', folderId: 1 },
                            { messageId: 2, accountId: 2, remoteMessageId: 'remote-2', folderId: 5 },
                        ]),
                    ),
                    getFolderById: mock((id: number) => Promise.resolve({ id, accountId: 2, remoteFolderId: 'ARCHIVE' })),
                } as never,
            })
            const service = createMailMessageService(deps)

            await expect(service.moveToFolder('user-1', [1, 2], 6)).rejects.toMatchObject({ code: 'MAIL_FOLDER_NOT_FOUND' })
            expect(deps.db.moveMessages).not.toHaveBeenCalled()
            expect(deps.db.updateFolderCounts).not.toHaveBeenCalled()
            expect(accountService._provider.moveMessage).not.toHaveBeenCalled()
        })

        test('같은 계정의 targetFolderId는 성공한다', async () => {
            const deps = createDeps({
                db: {
                    getFolderById: mock(() => Promise.resolve({ id: 2, accountId: 1, remoteFolderId: 'SENT' })),
                } as never,
            })
            const service = createMailMessageService(deps)
            await service.moveToFolder('user-1', [1], 2)
            expect(deps.db.moveMessages).toHaveBeenCalledWith([{ messageId: 1 }], 2)
        })

        test('moveToFolder에서 원본 폴더의 remoteFolderId를 조회한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService: accountService as never,
                db: {
                    getFolderById: mock((id: number) => {
                        if (id === 1) return Promise.resolve({ id: 1, accountId: 1, remoteFolderId: 'INBOX' })
                        if (id === 2) return Promise.resolve({ id: 2, accountId: 1, remoteFolderId: 'ARCHIVE' })
                        return Promise.resolve(null)
                    }),
                } as never,
            })
            const service = createMailMessageService(deps)
            await service.moveToFolder('user-1', [1], 2)

            expect(accountService._provider.moveMessage).toHaveBeenCalledWith(['remote-1'], 'ARCHIVE', 'INBOX')
        })
    })

    describe('프로바이더 연결 정리', () => {
        test('플래그 처리 실패 시에도 disconnect한다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.markRead = mock(() => Promise.reject(new Error('IMAP fail')))
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.markRead('user-1', [1])

            expect(accountService._provider.disconnect).toHaveBeenCalled()
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1], { isRead: true })
        })

        test('이동 실패 시에도 disconnect한다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.moveMessage = mock(() => Promise.reject(new Error('IMAP fail')))
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.moveToFolder('user-1', [1], 2)

            expect(accountService._provider.disconnect).toHaveBeenCalled()
        })

        test('삭제 실패 시에도 disconnect한다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.deleteMessage = mock(() => Promise.reject(new Error('IMAP fail')))
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.deleteMessages('user-1', [1])

            expect(accountService._provider.disconnect).toHaveBeenCalled()
            expect(deps.db.deleteMessages).toHaveBeenCalledWith([1])
        })
    })

    describe('플래그 원격 반영 시 프로바이더 재사용', () => {
        const twoFolderInfos = [
            { messageId: 1, accountId: 1, remoteMessageId: 'r-1', folderId: 1 },
            { messageId: 2, accountId: 1, remoteMessageId: 'r-2', folderId: 2 },
        ]

        test('같은 계정의 여러 폴더를 연결 한 번으로 처리한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService: accountService as never,
                db: { getAccountIdsByMessageIds: mock(() => Promise.resolve(twoFolderInfos)) } as never,
            })
            const service = createMailMessageService(deps)
            await service.markRead('user-1', [1, 2])

            expect(accountService.getProvider).toHaveBeenCalledTimes(1)
            expect(accountService._provider.connect).toHaveBeenCalledTimes(1)
            expect(accountService._provider.disconnect).toHaveBeenCalledTimes(1)
            expect(accountService._provider.markRead).toHaveBeenCalledTimes(2)
            expect(accountService._provider.markRead).toHaveBeenNthCalledWith(1, ['r-1'], 'INBOX')
            expect(accountService._provider.markRead).toHaveBeenNthCalledWith(2, ['r-2'], 'INBOX')
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1, 2], { isRead: true })
        })

        test('한 폴더의 원격 반영이 실패해도 나머지 폴더는 계속 처리한다', async () => {
            const accountService = createMockAccountService()
            let markReadCalls = 0
            accountService._provider.markRead = mock(() => {
                markReadCalls += 1
                return markReadCalls === 1 ? Promise.reject(new Error('IMAP fail')) : Promise.resolve()
            })
            const deps = createDeps({
                accountService: accountService as never,
                db: { getAccountIdsByMessageIds: mock(() => Promise.resolve(twoFolderInfos)) } as never,
            })
            const service = createMailMessageService(deps)
            await service.markRead('user-1', [1, 2])

            expect(markReadCalls).toBe(2)
            expect(accountService._provider.disconnect).toHaveBeenCalledTimes(1)
            expect(deps.db.updateFlags).toHaveBeenCalledWith([1, 2], { isRead: true })
        })

        test('계정이 다르면 계정마다 연결한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService: accountService as never,
                db: {
                    getAccountIdsByMessageIds: mock(() =>
                        Promise.resolve([
                            { messageId: 1, accountId: 1, remoteMessageId: 'r-1', folderId: 1 },
                            { messageId: 2, accountId: 2, remoteMessageId: 'r-2', folderId: 1 },
                        ]),
                    ),
                } as never,
            })
            const service = createMailMessageService(deps)
            await service.markRead('user-1', [1, 2])

            expect(accountService.getProvider).toHaveBeenCalledTimes(2)
            expect(accountService._provider.connect).toHaveBeenCalledTimes(2)
            expect(accountService._provider.disconnect).toHaveBeenCalledTimes(2)
        })
    })

    describe('deleteMessages', () => {
        test('폴더의 remoteFolderId를 프로바이더에 전달한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.deleteMessages('user-1', [1])

            expect(accountService._provider.deleteMessage).toHaveBeenCalledWith(['remote-1'], 'INBOX')
        })

        test('계정·폴더 단위로 묶어 호출한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService: accountService as never,
                db: {
                    getAccountIdsByMessageIds: mock(() =>
                        Promise.resolve([
                            { messageId: 1, accountId: 1, remoteMessageId: 'remote-1', folderId: 1 },
                            { messageId: 2, accountId: 1, remoteMessageId: 'remote-2', folderId: 1 },
                            { messageId: 3, accountId: 1, remoteMessageId: 'remote-3', folderId: 2 },
                        ]),
                    ),
                    getFolderById: mock((id: number) => Promise.resolve({ id, accountId: 1, remoteFolderId: id === 1 ? 'INBOX' : 'ARCHIVE' })),
                } as never,
            })
            const service = createMailMessageService(deps)
            await service.deleteMessages('user-1', [1, 2, 3])

            expect(accountService._provider.deleteMessage).toHaveBeenCalledTimes(2)
            expect(accountService._provider.deleteMessage).toHaveBeenCalledWith(['remote-1', 'remote-2'], 'INBOX')
            expect(accountService._provider.deleteMessage).toHaveBeenCalledWith(['remote-3'], 'ARCHIVE')
        })
    })

    describe('이동 후 uidMap 반영', () => {
        test('uidMap이 오면 remoteMessageId와 uid를 갱신한다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.moveMessage = mock(() => Promise.resolve({ uidMap: { 'remote-1': '90' } }))
            const deps = createDeps({
                accountService: accountService as never,
                db: {
                    getFolderById: mock((id: number) => Promise.resolve({ id, accountId: 1, remoteFolderId: id === 1 ? 'INBOX' : 'ARCHIVE' })),
                } as never,
            })
            const service = createMailMessageService(deps)
            await service.moveToFolder('user-1', [1], 2)

            expect(deps.db.moveMessages).toHaveBeenCalledWith([{ messageId: 1, remoteMessageId: '90', uid: 90 }], 2)
        })

        test('uidMap이 없으면 folderId만 갱신하도록 remoteMessageId 없이 넘긴다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await service.moveToFolder('user-1', [1], 2)

            expect(deps.db.moveMessages).toHaveBeenCalledWith([{ messageId: 1 }], 2)
        })

        test('uidMap에 없는 메시지는 remoteMessageId 없이, 한 번의 moveMessages 호출로 넘긴다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.moveMessage = mock(() => Promise.resolve({ uidMap: { 'remote-2': '91' } }))
            const deps = createDeps({
                accountService: accountService as never,
                db: {
                    getAccountIdsByMessageIds: mock(() =>
                        Promise.resolve([
                            { messageId: 1, accountId: 1, remoteMessageId: 'remote-1', folderId: 1 },
                            { messageId: 2, accountId: 1, remoteMessageId: 'remote-2', folderId: 1 },
                        ]),
                    ),
                    getFolderById: mock((id: number) => Promise.resolve({ id, accountId: 1, remoteFolderId: id === 1 ? 'INBOX' : 'ARCHIVE' })),
                } as never,
            })
            const service = createMailMessageService(deps)
            await service.moveToFolder('user-1', [1, 2], 2)

            expect(deps.db.moveMessages).toHaveBeenCalledTimes(1)
            expect(deps.db.moveMessages).toHaveBeenCalledWith([{ messageId: 1 }, { messageId: 2, remoteMessageId: '91', uid: 91 }], 2)
        })

        test('uidMap 값이 숫자가 아니면 uid를 null로 넘긴다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.moveMessage = mock(() => Promise.resolve({ uidMap: { 'remote-1': 'gmail-id' } }))
            const deps = createDeps({
                accountService: accountService as never,
                db: {
                    getFolderById: mock((id: number) => Promise.resolve({ id, accountId: 1, remoteFolderId: id === 1 ? 'INBOX' : 'ARCHIVE' })),
                } as never,
            })
            const service = createMailMessageService(deps)
            await service.moveToFolder('user-1', [1], 2)

            expect(deps.db.moveMessages).toHaveBeenCalledWith([{ messageId: 1, remoteMessageId: 'gmail-id', uid: null }], 2)
        })
    })

    describe('getSenderList', () => {
        test('발신자 목록을 반환한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            const result = await service.getSenderList('user-1', {})
            expect(result).toHaveLength(2)
            expect(result[0].address).toBe('alice@test.com')
            expect(result[1].name).toBe('')
        })

        test('기본 limit 10000을 적용한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await service.getSenderList('user-1', {})
            expect(deps.db.getSenderList).toHaveBeenCalledWith({
                userId: 'user-1',
                accountId: undefined,
                limit: 10000,
            })
        })

        test('accountId와 limit를 전달한다', async () => {
            const deps = createDeps()
            const service = createMailMessageService(deps)
            await service.getSenderList('user-1', { accountId: 2, limit: 500 })
            expect(deps.db.getSenderList).toHaveBeenCalledWith({
                userId: 'user-1',
                accountId: 2,
                limit: 500,
            })
        })
    })

    describe('send', () => {
        test('메일을 발송한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            const result = await service.send('user-1', 1, {
                to: [{ name: 'To', address: 'to@test.com' }],
                subject: 'Hi',
                bodyText: 'Hello',
            })
            expect(result.messageId).toBe('sent-1')
        })

        test('실패 시 disconnect하고 에러를 발생시킨다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.sendMessage = mock(() => Promise.reject(new Error('SMTP error')))
            const deps = createDeps({ accountService: accountService as never })
            const service = createMailMessageService(deps)
            await expect(
                service.send('user-1', 1, {
                    to: [{ name: 'To', address: 'to@test.com' }],
                    subject: 'Hi',
                    bodyText: 'Hello',
                }),
            ).rejects.toMatchObject({ code: 'MAIL_SEND_FAILED' })
            expect(accountService._provider.disconnect).toHaveBeenCalled()
        })
    })
})
