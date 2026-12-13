import { describe, expect, test, mock } from 'bun:test'
import { createMailSyncService } from '../../../../service/domain/mail/mail-sync'

const mockFolder = (overrides = {}) => ({
    id: 1,
    accountId: 1,
    remoteFolderId: 'INBOX',
    name: 'Inbox',
    type: 'inbox',
    parentId: null,
    messageCount: 10,
    unreadCount: 2,
    uidValidity: null,
    syncCursor: null,
    createdAt: new Date(),
    updatedAt: new Date(),
    ...overrides,
})

const mockSyncLog = (overrides = {}) => ({
    id: 1,
    accountId: 1,
    syncType: 'incremental',
    status: 'running',
    folderId: null,
    messagesAdded: 0,
    messagesUpdated: 0,
    messagesDeleted: 0,
    durationMs: null,
    errorMessage: null,
    startedAt: new Date(),
    completedAt: null,
    createdAt: new Date(),
    ...overrides,
})

const mockSession = (overrides = {}) => ({
    id: 1,
    accountId: 1,
    folderId: 1,
    syncType: 'historical',
    status: 'running',
    totalEstimate: 100,
    syncedCount: 50,
    cursor: 'page-token',
    startedAt: new Date(),
    lastBatchAt: null,
    completedAt: null,
    createdAt: new Date(),
    ...overrides,
})

const mockMessage = (id: string) => ({
    id,
    threadId: 'thread-1',
    from: { name: 'Sender', address: 'sender@test.com' },
    to: [{ name: 'To', address: 'to@test.com' }],
    cc: [],
    bcc: [],
    subject: 'Test',
    bodyHtml: '<p>Test</p>',
    bodyText: 'Test',
    snippet: 'Test',
    isRead: false,
    isStarred: false,
    isDraft: false,
    sentAt: new Date(),
    receivedAt: new Date(),
    attachments: [],
})

const createMockDb = () => ({
    upsertFolder: mock(() => Promise.resolve(mockFolder())),
    getFoldersByAccount: mock(() => Promise.resolve([mockFolder()])),
    getFolderById: mock(() => Promise.resolve(mockFolder())),
    updateFolderCounts: mock(() => Promise.resolve()),
    updateFolderSyncCursor: mock(() => Promise.resolve()),
    upsertMessages: mock((params: { messages: { remoteMessageId: string }[] }) =>
        Promise.resolve(params.messages.map((_, index) => ({ id: index + 1, isNew: true }))),
    ),
    deleteMessagesByRemoteIds: mock(() => Promise.resolve()),
    relocateMessagesFromFolder: mock(() => Promise.resolve()),
    upsertAttachments: mock(() => Promise.resolve()),
    createSyncLog: mock(() => Promise.resolve(mockSyncLog())),
    updateSyncLog: mock(() => Promise.resolve()),
    getLatestSyncLog: mock(() => Promise.resolve(mockSyncLog({ status: 'success', completedAt: new Date() }))),
    tryAcquireSyncLock: mock(() => Promise.resolve(true)),
    releaseSyncLock: mock(() => Promise.resolve()),
    getActiveSession: mock(() => Promise.resolve(null)),
    createSession: mock(() => Promise.resolve(mockSession())),
    updateSession: mock(() => Promise.resolve()),
    countsByFolder: mock(() => Promise.resolve({ messageCount: 10, unreadCount: 2 })),
})

const mockProvider = () => ({
    connect: mock(() => Promise.resolve()),
    disconnect: mock(() => Promise.resolve()),
    testConnection: mock(() => Promise.resolve({ success: true })),
    fetchFolders: mock(() => Promise.resolve([{ id: 'INBOX', name: 'Inbox', type: 'inbox' as const, messageCount: 10, unreadCount: 2 }])),
    fetchMessages: mock(() =>
        Promise.resolve({
            messages: [mockMessage('msg-1'), mockMessage('msg-2')],
            deletedIds: [],
            newSyncCursor: 'new-cursor',
            totalEstimate: 50,
        }),
    ),
    fetchMessageDetail: mock(() => Promise.resolve(null)),
    markRead: mock(() => Promise.resolve()),
    markUnread: mock(() => Promise.resolve()),
    markStarred: mock(() => Promise.resolve()),
    unmarkStarred: mock(() => Promise.resolve()),
    moveMessage: mock(() => Promise.resolve()),
    deleteMessage: mock(() => Promise.resolve()),
    downloadAttachment: mock(() => Promise.resolve({ content: Buffer.from(''), filename: '', mimeType: '' })),
    sendMessage: mock(() => Promise.resolve({ messageId: 'msg-1' })),
})

const createMockAccountService = (accountProvider = 'imap') => {
    const provider = mockProvider()
    return {
        list: mock(() => Promise.resolve([])),
        getById: mock(() =>
            Promise.resolve({
                id: 1,
                userId: 'user-1',
                lastSyncAt: null,
                lastSyncStatus: 'pending',
            }),
        ),
        create: mock(() => Promise.resolve({ id: 1 })),
        update: mock(() => Promise.resolve()),
        remove: mock(() => Promise.resolve()),
        testConnection: mock(() => Promise.resolve({ success: true })),
        getProvider: mock(() =>
            Promise.resolve({
                provider,
                account: { id: 1, userId: 'user-1', syncCursor: null, provider: accountProvider },
            }),
        ),
        updateSyncStatus: mock(() => Promise.resolve()),
        _provider: provider,
    }
}

const createDeps = (overrides: { db?: Partial<ReturnType<typeof createMockDb>>; accountService?: unknown } = {}) => ({
    db: { ...createMockDb(), ...overrides.db } as ReturnType<typeof createMockDb>,
    accountService: (overrides.accountService ?? createMockAccountService()) as unknown as ReturnType<typeof createMockAccountService>,
})

describe('createMailSyncService', () => {
    describe('syncAccount', () => {
        test('폴더 동기화, 메시지 upsert, 로그 생성/완료', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            const result = await service.syncAccount(1, 'user-1')

            expect(result.added).toBeGreaterThanOrEqual(0)
            expect(deps.db.createSyncLog).toHaveBeenCalledTimes(1)
            expect(deps.db.updateSyncLog).toHaveBeenCalledWith(1, expect.objectContaining({ status: 'success' }))
            expect(accountService.updateSyncStatus).toHaveBeenCalledWith(1, 'success')
        })

        test('새 메시지와 업데이트를 구분하여 카운트한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: {
                    upsertMessages: mock((params: { messages: { remoteMessageId: string }[] }) =>
                        Promise.resolve(params.messages.map((_, index) => ({ id: index + 1, isNew: index === 0 }))),
                    ),
                },
            })
            const service = createMailSyncService(deps)
            const result = await service.syncAccount(1, 'user-1')

            expect(result.added).toBe(1)
            expect(result.updated).toBe(1)
        })

        test('삭제 처리', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchMessages = mock(() =>
                Promise.resolve({
                    messages: [],
                    deletedIds: ['del-1', 'del-2'],
                    newSyncCursor: 'cursor',
                }),
            )
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            const result = await service.syncAccount(1, 'user-1')

            expect(result.deleted).toBe(2)
            expect(deps.db.deleteMessagesByRemoteIds).toHaveBeenCalledWith({
                accountId: 1,
                folderId: 1,
                identityScope: 'folder',
                remoteIds: ['del-1', 'del-2'],
            })
        })

        test('스테일 running 세션이 있어도 정상 진행한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: { getActiveSession: mock(() => Promise.resolve(mockSession({ status: 'running' }))) },
            })
            const service = createMailSyncService(deps)
            const result = await service.syncAccount(1, 'user-1')

            expect(deps.db.updateSession).toHaveBeenCalledWith(1, { status: 'error' })
            expect(result.added).toBeGreaterThanOrEqual(0)
        })

        test('삭제된 메시지와 새 메시지를 동시에 처리한다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchMessages = mock(() =>
                Promise.resolve({
                    messages: [mockMessage('new-1'), mockMessage('new-2')],
                    deletedIds: ['del-1', 'del-3'],
                    newSyncCursor: 'cursor-mix',
                }),
            )
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            const result = await service.syncAccount(1, 'user-1')

            expect(result.added).toBeGreaterThanOrEqual(0)
            expect(result.deleted).toBe(2)
            expect(deps.db.deleteMessagesByRemoteIds).toHaveBeenCalledWith({
                accountId: 1,
                folderId: 1,
                identityScope: 'folder',
                remoteIds: ['del-1', 'del-3'],
            })
            expect(deps.db.upsertMessages).toHaveBeenCalledTimes(1)
            expect(deps.db.upsertMessages).toHaveBeenCalledWith(
                expect.objectContaining({
                    messages: [expect.objectContaining({ remoteMessageId: 'new-1' }), expect.objectContaining({ remoteMessageId: 'new-2' })],
                }),
            )
        })

        test('첨부파일이 있는 메시지를 처리한다', async () => {
            const accountService = createMockAccountService()
            const msgWithAttachment = {
                ...mockMessage('msg-att-1'),
                attachments: [
                    { id: 'att-1', filename: 'doc.pdf', mimeType: 'application/pdf', sizeBytes: 2048, contentId: null, isInline: false },
                    { id: 'att-2', filename: 'img.png', mimeType: 'image/png', sizeBytes: 4096, contentId: 'cid-1', isInline: true },
                ],
            }
            accountService._provider.fetchMessages = mock(() =>
                Promise.resolve({
                    messages: [msgWithAttachment],
                    deletedIds: [],
                    newSyncCursor: 'cursor-att',
                }),
            )
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.upsertAttachments).toHaveBeenCalledTimes(1)
            expect(deps.db.upsertAttachments).toHaveBeenCalledWith([
                expect.objectContaining({ messageId: 1, filename: 'doc.pdf', isInline: false }),
                expect.objectContaining({ messageId: 1, filename: 'img.png', isInline: true }),
            ])
        })

        test('hasAttachments 는 inline 이 아닌 첨부가 있을 때만 true 다', async () => {
            const accountService = createMockAccountService()
            const inlineOnly = {
                ...mockMessage('msg-inline-only'),
                attachments: [{ id: 'att-logo', filename: 'logo.png', mimeType: 'image/png', sizeBytes: 10, contentId: 'logo', isInline: true }],
            }
            const withFile = {
                ...mockMessage('msg-with-file'),
                attachments: [
                    { id: 'att-logo', filename: 'logo.png', mimeType: 'image/png', sizeBytes: 10, contentId: 'logo', isInline: true },
                    { id: 'att-pdf', filename: 'doc.pdf', mimeType: 'application/pdf', sizeBytes: 20, contentId: null, isInline: false },
                ],
            }
            accountService._provider.fetchMessages = mock(() =>
                Promise.resolve({ messages: [inlineOnly, withFile, mockMessage('msg-plain')], deletedIds: [], newSyncCursor: 'cursor-has-att' }),
            )
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            const upserted = deps.db.upsertMessages.mock.calls[0][0] as { messages: { remoteMessageId: string; hasAttachments: boolean }[] }
            expect(upserted.messages.map((m) => [m.remoteMessageId, m.hasAttachments])).toEqual([
                ['msg-inline-only', false],
                ['msg-with-file', true],
                ['msg-plain', false],
            ])
        })

        test('삭제를 folderId 스코프로 위임한다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchFolders = mock(() =>
                Promise.resolve([{ id: 'ARCHIVE', name: 'Archive', type: 'archive' as const, messageCount: 0, unreadCount: 0 }]),
            ) as never
            accountService._provider.fetchMessages = mock(() =>
                Promise.resolve({
                    messages: [],
                    deletedIds: ['del-9'],
                    newSyncCursor: 'cursor',
                }),
            )
            const deps = createDeps({
                accountService,
                db: { getFoldersByAccount: mock(() => Promise.resolve([mockFolder({ id: 7, remoteFolderId: 'ARCHIVE', type: 'archive' })])) },
            })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.deleteMessagesByRemoteIds).toHaveBeenCalledWith({
                accountId: 1,
                folderId: 7,
                identityScope: 'folder',
                remoteIds: ['del-9'],
            })
        })

        test('메시지를 folderId 와 함께 upsert 한다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchFolders = mock(() =>
                Promise.resolve([{ id: 'ARCHIVE', name: 'Archive', type: 'archive' as const, messageCount: 0, unreadCount: 0 }]),
            ) as never
            const deps = createDeps({
                accountService,
                db: { getFoldersByAccount: mock(() => Promise.resolve([mockFolder({ id: 7, remoteFolderId: 'ARCHIVE', type: 'archive' })])) },
            })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.upsertMessages).toHaveBeenCalledWith(
                expect.objectContaining({
                    accountId: 1,
                    folderId: 7,
                    messages: expect.arrayContaining([expect.objectContaining({ remoteMessageId: 'msg-1' })]),
                }),
            )
        })

        test('__local_ 접두 폴더는 동기화 대상에서 제외한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: {
                    getFoldersByAccount: mock(() =>
                        Promise.resolve([mockFolder(), mockFolder({ id: 2, remoteFolderId: '__local_drafts__', name: 'Drafts', type: 'drafts' })]),
                    ),
                },
            })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(accountService._provider.fetchMessages).toHaveBeenCalledTimes(1)
            expect(accountService._provider.fetchMessages).toHaveBeenCalledWith(expect.objectContaining({ folderId: 'INBOX' }))
        })

        test('folderId 로 로컬 폴더를 지정해도 동기화하지 않는다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: {
                    getFoldersByAccount: mock(() =>
                        Promise.resolve([mockFolder(), mockFolder({ id: 2, remoteFolderId: '__local_drafts__', type: 'drafts' })]),
                    ),
                },
            })
            const service = createMailSyncService(deps)
            const result = await service.syncAccount(1, 'user-1', 2)

            expect(accountService._provider.fetchMessages).not.toHaveBeenCalled()
            expect(result.added).toBe(0)
        })

        test('증분 동기화에서도 폴더 목록을 갱신한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: { getFoldersByAccount: mock(() => Promise.resolve([mockFolder({ syncCursor: 'history-1' })])) },
            })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(accountService._provider.fetchFolders).toHaveBeenCalledTimes(1)
            expect(deps.db.upsertFolder).toHaveBeenCalledWith(expect.objectContaining({ accountId: 1, remoteFolderId: 'INBOX' }))
        })

        test('증분 동기화면 폴더 카운트 조회를 생략하도록 fetchFolders 를 호출한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: { getFoldersByAccount: mock(() => Promise.resolve([mockFolder({ syncCursor: 'history-1' })])) },
            })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(accountService._provider.fetchFolders).toHaveBeenCalledWith({ includeCounts: false })
        })

        test('초기 동기화면 폴더 카운트를 포함해 fetchFolders 를 호출한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(accountService._provider.fetchFolders).toHaveBeenCalledWith({ includeCounts: true })
        })

        test('에러 시 error 상태로 로그 업데이트', async () => {
            const accountService = createMockAccountService()
            accountService._provider.connect = mock(() => Promise.reject(new Error('Connection failed')))
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)

            await expect(service.syncAccount(1, 'user-1')).rejects.toMatchObject({
                code: 'MAIL_PROVIDER_ERROR',
            })
            expect(deps.db.updateSyncLog).toHaveBeenCalledWith(1, expect.objectContaining({ status: 'error', errorMessage: 'Connection failed' }))
            expect(accountService.updateSyncStatus).toHaveBeenCalledWith(1, 'error')
        })

        test('동기화 실패 시에도 disconnect한다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchFolders = mock(() => Promise.reject(new Error('Fetch failed')))
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)

            await expect(service.syncAccount(1, 'user-1')).rejects.toMatchObject({ code: 'MAIL_PROVIDER_ERROR' })
            expect(accountService._provider.disconnect).toHaveBeenCalled()
        })

        test('성공 시에도 disconnect한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(accountService._provider.disconnect).toHaveBeenCalled()
        })

        test('같은 계정 동기화가 진행 중이면 0 결과로 즉시 성공 반환한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService, db: { tryAcquireSyncLock: mock(() => Promise.resolve(false)) } })
            const service = createMailSyncService(deps)
            const result = await service.syncAccount(1, 'user-1')

            expect(result.added).toBe(0)
            expect(result.updated).toBe(0)
            expect(result.deleted).toBe(0)
            expect(typeof result.durationMs).toBe('number')
            expect(deps.db.createSyncLog).not.toHaveBeenCalled()
            expect(accountService._provider.connect).not.toHaveBeenCalled()
            expect(deps.db.releaseSyncLock).not.toHaveBeenCalled()
        })

        test('락은 계정 소유 확인 뒤에 시도한다', async () => {
            const accountService = createMockAccountService()
            accountService.getProvider = mock(() => Promise.reject({ code: 'MAIL_ACCOUNT_NOT_FOUND' })) as never
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)

            await expect(service.syncAccount(1, 'user-2')).rejects.toMatchObject({ code: 'MAIL_ACCOUNT_NOT_FOUND' })
            expect(deps.db.tryAcquireSyncLock).not.toHaveBeenCalled()
        })

        test('성공/실패와 무관하게 락을 해제한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')
            expect(deps.db.releaseSyncLock).toHaveBeenCalledWith(1)

            const failingAccountService = createMockAccountService()
            failingAccountService._provider.connect = mock(() => Promise.reject(new Error('Connection failed')))
            const failingDeps = createDeps({ accountService: failingAccountService })
            const failingService = createMailSyncService(failingDeps)

            await expect(failingService.syncAccount(1, 'user-1')).rejects.toMatchObject({ code: 'MAIL_PROVIDER_ERROR' })
            expect(failingDeps.db.releaseSyncLock).toHaveBeenCalledWith(1)
        })

        test('증분 동기화에서 한 폴더가 실패해도 나머지 폴더를 끝까지 동기화한 뒤 MAIL_PROVIDER_ERROR 를 던진다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchFolders = mock(() =>
                Promise.resolve([
                    { id: 'BROKEN', name: 'Broken', type: 'custom' as const, messageCount: 0, unreadCount: 0 },
                    { id: 'INBOX', name: 'Inbox', type: 'inbox' as const, messageCount: 0, unreadCount: 0 },
                ]),
            ) as never
            accountService._provider.fetchMessages = mock((params: { folderId: string }) =>
                params.folderId === 'BROKEN'
                    ? Promise.reject(new Error('folder failed'))
                    : Promise.resolve({ messages: [mockMessage('ok-1')], deletedIds: [], newSyncCursor: 'cursor-ok' }),
            ) as never
            const deps = createDeps({
                accountService,
                db: {
                    getFoldersByAccount: mock(() =>
                        Promise.resolve([
                            mockFolder({ id: 1, remoteFolderId: 'BROKEN', syncCursor: 'history-1' }),
                            mockFolder({ id: 2, remoteFolderId: 'INBOX', syncCursor: 'history-2' }),
                        ]),
                    ),
                },
            })
            const service = createMailSyncService(deps)

            await expect(service.syncAccount(1, 'user-1')).rejects.toMatchObject({ code: 'MAIL_PROVIDER_ERROR' })
            expect(accountService._provider.fetchMessages).toHaveBeenCalledTimes(2)
            expect(deps.db.upsertMessages).toHaveBeenCalledWith(
                expect.objectContaining({
                    folderId: 2,
                    messages: expect.arrayContaining([expect.objectContaining({ remoteMessageId: 'ok-1' })]),
                }),
            )
            expect(deps.db.updateSyncLog).toHaveBeenCalledWith(1, expect.objectContaining({ status: 'error', errorMessage: 'folder failed' }))
        })

        test('헤더 유래 값을 컬럼 길이에 맞게 절단한다', async () => {
            const accountService = createMockAccountService()
            const longHeader = 'a'.repeat(600)
            accountService._provider.fetchMessages = mock(() =>
                Promise.resolve({
                    messages: [
                        {
                            ...mockMessage('msg-long'),
                            messageIdHeader: longHeader,
                            inReplyTo: longHeader,
                            attachments: [
                                {
                                    id: 'att-1',
                                    filename: 'f'.repeat(300),
                                    mimeType: 'm'.repeat(120),
                                    sizeBytes: 10,
                                    contentId: 'c'.repeat(300),
                                    isInline: false,
                                },
                            ],
                        },
                    ],
                    deletedIds: [],
                    newSyncCursor: 'cursor',
                }),
            ) as never
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.upsertMessages).toHaveBeenCalledWith(
                expect.objectContaining({
                    messages: [expect.objectContaining({ messageIdHeader: 'a'.repeat(500), inReplyTo: 'a'.repeat(500) })],
                }),
            )
            expect(deps.db.upsertAttachments).toHaveBeenCalledWith([
                expect.objectContaining({ filename: 'f'.repeat(255), mimeType: 'm'.repeat(100), contentId: 'c'.repeat(255) }),
            ])
        })

        test('폴더 카운트를 한 번의 집계 쿼리로 조회해 반영한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: { countsByFolder: mock(() => Promise.resolve({ messageCount: 12, unreadCount: 4 })) },
            })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.countsByFolder).toHaveBeenCalledTimes(1)
            expect(deps.db.countsByFolder).toHaveBeenCalledWith(1)
            expect(deps.db.updateFolderCounts).toHaveBeenCalledWith(1, 12, 4)
        })

        test('메시지가 없으면 upsert 를 호출하지 않는다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchMessages = mock(() => Promise.resolve({ messages: [], deletedIds: [], newSyncCursor: 'cursor' }))
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.upsertMessages).not.toHaveBeenCalled()
            expect(deps.db.upsertAttachments).not.toHaveBeenCalled()
        })

        test('첨부가 없으면 첨부 배치 upsert 를 호출하지 않는다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.upsertAttachments).not.toHaveBeenCalled()
        })

        test('upsert 가 id 를 돌려주지 못한 메시지의 첨부는 저장 대상에서 제외한다(message_id NOT NULL)', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchMessages = mock(() =>
                Promise.resolve({
                    messages: [
                        {
                            ...mockMessage('msg-no-id'),
                            attachments: [
                                { id: 'att-1', filename: 'doc.pdf', mimeType: 'application/pdf', sizeBytes: 1, contentId: null, isInline: false },
                            ],
                        },
                    ],
                    deletedIds: [],
                    newSyncCursor: 'cursor',
                }),
            ) as never
            const deps = createDeps({
                accountService,
                db: { upsertMessages: mock(() => Promise.resolve([{ id: null, isNew: true }])) },
            })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.upsertAttachments).not.toHaveBeenCalled()
        })

        test('동기화 실패 메시지는 2000자로 절단해 로그에 기록하고 원래 오류 코드를 던진다', async () => {
            const accountService = createMockAccountService()
            const longMessage = 'x'.repeat(10_000)
            accountService._provider.connect = mock(() => Promise.reject(new Error(longMessage)))
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)

            await expect(service.syncAccount(1, 'user-1')).rejects.toMatchObject({ code: 'MAIL_PROVIDER_ERROR' })
            const [, logUpdate] = deps.db.updateSyncLog.mock.calls[0] as unknown as [number, { errorMessage: string }]
            expect(logUpdate.errorMessage).toHaveLength(2000)
        })

        test('실패 로그 기록 자체가 실패해도 원래 MAIL_PROVIDER_ERROR 를 그대로 던진다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.connect = mock(() => Promise.reject(new Error('Connection failed')))
            const deps = createDeps({ accountService, db: { updateSyncLog: mock(() => Promise.reject(new Error('log write failed'))) } })
            const service = createMailSyncService(deps)

            await expect(service.syncAccount(1, 'user-1')).rejects.toMatchObject({
                code: 'MAIL_PROVIDER_ERROR',
                details: { message: 'Connection failed' },
            })
        })

        test('원격 폴더 id 는 255자로 절단해 upsert 한다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchFolders = mock(() =>
                Promise.resolve([{ id: 'F'.repeat(300), name: 'Long', type: 'custom' as const, messageCount: 0, unreadCount: 0 }]),
            ) as never
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.upsertFolder).toHaveBeenCalledWith(expect.objectContaining({ remoteFolderId: 'F'.repeat(255) }))
        })
    })

    describe('syncHistorical', () => {
        test('세션을 생성하고 메시지를 동기화한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            const result = await service.syncHistorical(1, 'user-1', {})

            expect(result.synced).toBeGreaterThanOrEqual(0)
            expect(result.hasMore).toBe(true)
            expect(result.cursor).toBe('new-cursor')
            expect(deps.db.createSession).toHaveBeenCalledTimes(1)
        })

        test('기존 세션을 재개한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: { getActiveSession: mock(() => Promise.resolve(mockSession({ status: 'paused' }))) },
            })
            const service = createMailSyncService(deps)
            await service.syncHistorical(1, 'user-1', {})

            expect(deps.db.createSession).not.toHaveBeenCalled()
            expect(deps.db.updateSession).toHaveBeenCalled()
        })

        test('커서 없으면 completed', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchMessages = mock(() =>
                Promise.resolve({
                    messages: [],
                    deletedIds: [],
                    newSyncCursor: null,
                }),
            )
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            const result = await service.syncHistorical(1, 'user-1', {})

            expect(result.hasMore).toBe(false)
            expect(deps.db.updateSession).toHaveBeenCalledWith(1, expect.objectContaining({ status: 'completed' }))
        })

        test('커서 있으면 paused 상태로 저장한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            const result = await service.syncHistorical(1, 'user-1', {})

            expect(result.hasMore).toBe(true)
            expect(deps.db.updateSession).toHaveBeenCalledWith(1, expect.objectContaining({ status: 'paused' }))
        })

        test('inbox 자동 선택', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            const result = await service.syncHistorical(1, 'user-1', {})

            expect(result.folderId).toBeDefined()
        })

        test('fetchMessages에 direction: backward를 전달한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncHistorical(1, 'user-1', {})

            expect(accountService._provider.fetchMessages).toHaveBeenCalledWith(expect.objectContaining({ direction: 'backward' }))
        })

        test('스테일 running 세션을 리셋하고 새 세션을 생성한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: { getActiveSession: mock(() => Promise.resolve(mockSession({ status: 'running' }))) },
            })
            const service = createMailSyncService(deps)
            await service.syncHistorical(1, 'user-1', {})

            expect(deps.db.updateSession).toHaveBeenCalledWith(1, { status: 'error' })
            expect(deps.db.createSession).toHaveBeenCalledTimes(1)
        })

        test('로컬 폴더만 있으면 MAIL_FOLDER_NOT_FOUND 를 던진다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: {
                    getFoldersByAccount: mock(() => Promise.resolve([mockFolder({ id: 2, remoteFolderId: '__local_drafts__', type: 'drafts' })])),
                },
            })
            const service = createMailSyncService(deps)

            await expect(service.syncHistorical(1, 'user-1', {})).rejects.toMatchObject({ code: 'MAIL_FOLDER_NOT_FOUND' })
        })

        test('로컬 폴더를 folderId 로 지정하면 MAIL_FOLDER_NOT_FOUND 를 던진다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: {
                    getFolderById: mock(() => Promise.resolve(mockFolder({ id: 2, remoteFolderId: '__local_drafts__', type: 'drafts' }))),
                },
            })
            const service = createMailSyncService(deps)

            await expect(service.syncHistorical(1, 'user-1', { folderId: 2 })).rejects.toMatchObject({ code: 'MAIL_FOLDER_NOT_FOUND' })
            expect(accountService._provider.fetchMessages).not.toHaveBeenCalled()
        })

        test('다른 계정의 폴더를 folderId 로 지정하면 MAIL_FOLDER_NOT_FOUND 를 던진다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: { getFolderById: mock(() => Promise.resolve(mockFolder({ id: 99, accountId: 2 }))) },
            })
            const service = createMailSyncService(deps)

            await expect(service.syncHistorical(1, 'user-1', { folderId: 99 })).rejects.toMatchObject({ code: 'MAIL_FOLDER_NOT_FOUND' })
            expect(accountService._provider.fetchMessages).not.toHaveBeenCalled()
        })

        test('세션의 folderId 가 대상 폴더와 다르면 세션 커서를 쓰지 않는다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: {
                    getActiveSession: mock(() =>
                        Promise.resolve(mockSession({ id: 7, status: 'paused', folderId: 5, cursor: 'other-folder-cursor' })),
                    ),
                    getFolderById: mock(() => Promise.resolve(mockFolder({ id: 1, remoteFolderId: 'INBOX' }))),
                },
            })
            const service = createMailSyncService(deps)
            await service.syncHistorical(1, 'user-1', { folderId: 1 })

            expect(accountService._provider.fetchMessages).toHaveBeenCalledWith(expect.objectContaining({ cursor: undefined }))
        })

        test('세션의 folderId 가 대상 폴더와 다르면 기존 세션을 재사용하지 않고 새 세션을 만든다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: {
                    getActiveSession: mock(() =>
                        Promise.resolve(mockSession({ id: 7, status: 'paused', folderId: 5, cursor: 'other-folder-cursor', syncedCount: 50 })),
                    ),
                    getFolderById: mock(() => Promise.resolve(mockFolder({ id: 1, remoteFolderId: 'INBOX' }))),
                    createSession: mock(() =>
                        Promise.resolve(mockSession({ id: 9, folderId: 1, cursor: null, syncedCount: 0, totalEstimate: null })),
                    ),
                },
            })
            const service = createMailSyncService(deps)
            const result = await service.syncHistorical(1, 'user-1', { folderId: 1 })

            expect(deps.db.createSession).toHaveBeenCalledWith(expect.objectContaining({ folderId: 1, status: 'running' }))
            expect(result.sessionId).toBe(9)
            expect(result.syncedSoFar).toBe(2)
            expect(deps.db.updateSession).not.toHaveBeenCalledWith(7, expect.anything())
            expect(deps.db.updateSession).toHaveBeenCalledWith(9, expect.objectContaining({ cursor: 'new-cursor' }))
        })

        test('세션의 folderId 가 대상 폴더와 같으면 세션 커서를 이어 쓴다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: {
                    getActiveSession: mock(() => Promise.resolve(mockSession({ status: 'paused', folderId: 1, cursor: 'same-folder-cursor' }))),
                    getFolderById: mock(() => Promise.resolve(mockFolder({ id: 1, remoteFolderId: 'INBOX' }))),
                },
            })
            const service = createMailSyncService(deps)
            await service.syncHistorical(1, 'user-1', { folderId: 1 })

            expect(accountService._provider.fetchMessages).toHaveBeenCalledWith(expect.objectContaining({ cursor: 'same-folder-cursor' }))
        })

        test('에러 시 세션 error 상태', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchMessages = mock(() => Promise.reject(new Error('Fetch failed')))
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)

            await expect(service.syncHistorical(1, 'user-1', {})).rejects.toMatchObject({
                code: 'MAIL_PROVIDER_ERROR',
            })
            expect(deps.db.updateSession).toHaveBeenCalledWith(1, { status: 'error' })
        })
    })

    describe('getSyncStatus', () => {
        test('진행률을 계산한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: {
                    getActiveSession: mock(() => Promise.resolve(mockSession({ totalEstimate: 100, syncedCount: 50 }))),
                },
            })
            const service = createMailSyncService(deps)
            const result = await service.getSyncStatus(1, 'user-1')

            expect(result.historicalSync).not.toBeNull()
            expect(result.historicalSync!.progressPercent).toBe(50)
        })

        test('totalEstimate null이면 progressPercent null', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({
                accountService,
                db: {
                    getActiveSession: mock(() => Promise.resolve(mockSession({ totalEstimate: null, syncedCount: 10 }))),
                },
            })
            const service = createMailSyncService(deps)
            const result = await service.getSyncStatus(1, 'user-1')

            expect(result.historicalSync!.progressPercent).toBeNull()
        })

        test('30분 이상 무활동 세션은 error 로 만료시키고 historicalSync null 반환', async () => {
            const accountService = createMockAccountService()
            const staleDate = new Date(Date.now() - 31 * 60 * 1000)
            const updateSession = mock(() => Promise.resolve())
            const deps = createDeps({
                accountService,
                db: {
                    getActiveSession: mock(() => Promise.resolve(mockSession({ status: 'paused', startedAt: staleDate, lastBatchAt: staleDate }))),
                    updateSession,
                },
            })
            const service = createMailSyncService(deps)
            const result = await service.getSyncStatus(1, 'user-1')

            expect(result.historicalSync).toBeNull()
            expect(updateSession).toHaveBeenCalledWith(1, expect.objectContaining({ status: 'error' }))
        })

        test('최근 활동한 세션은 만료시키지 않는다', async () => {
            const accountService = createMockAccountService()
            const updateSession = mock(() => Promise.resolve())
            const deps = createDeps({
                accountService,
                db: {
                    getActiveSession: mock(() => Promise.resolve(mockSession({ status: 'paused', lastBatchAt: new Date() }))),
                    updateSession,
                },
            })
            const service = createMailSyncService(deps)
            const result = await service.getSyncStatus(1, 'user-1')

            expect(result.historicalSync).not.toBeNull()
            expect(updateSession).not.toHaveBeenCalled()
        })

        test('세션 없으면 historicalSync null', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            const result = await service.getSyncStatus(1, 'user-1')

            expect(result.historicalSync).toBeNull()
        })

        test('latestLog를 반환한다', async () => {
            const accountService = createMockAccountService()
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            const result = await service.getSyncStatus(1, 'user-1')

            expect(result.latestLog).not.toBeNull()
            expect(result.latestLog!.status).toBe('success')
        })
    })

    describe('identityScope', () => {
        test('gmail 계정은 계정 범위 식별자로 upsert 한다', async () => {
            const accountService = createMockAccountService('gmail')
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.upsertMessages).toHaveBeenCalledWith(expect.objectContaining({ identityScope: 'account' }))
        })

        test('imap 계정은 폴더 범위 식별자로 upsert 한다', async () => {
            const accountService = createMockAccountService('imap')
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.upsertMessages).toHaveBeenCalledWith(expect.objectContaining({ identityScope: 'folder' }))
        })

        test('gmail 외 provider 는 모두 폴더 범위 식별자를 쓴다', async () => {
            const accountService = createMockAccountService('naver')
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.upsertMessages).toHaveBeenCalledWith(expect.objectContaining({ identityScope: 'folder' }))
        })

        test('gmail 계정의 삭제는 계정 범위로 위임한다', async () => {
            const accountService = createMockAccountService('gmail')
            accountService._provider.fetchMessages = mock(() =>
                Promise.resolve({
                    messages: [],
                    deletedIds: ['del-g1'],
                    newSyncCursor: 'cursor',
                }),
            )
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.deleteMessagesByRemoteIds).toHaveBeenCalledWith({
                accountId: 1,
                folderId: 1,
                identityScope: 'account',
                remoteIds: ['del-g1'],
            })
        })

        test('syncHistorical 도 계정 provider 기준으로 식별자 범위를 정한다', async () => {
            const accountService = createMockAccountService('gmail')
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncHistorical(1, 'user-1', {})

            expect(deps.db.upsertMessages).toHaveBeenCalledWith(expect.objectContaining({ identityScope: 'account' }))
        })

        test('IMAP 결과에는 라벨 제거가 없으므로 폴더 이동 반영을 호출하지 않는다', async () => {
            const accountService = createMockAccountService('imap')
            const deps = createDeps({ accountService })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(deps.db.relocateMessagesFromFolder).not.toHaveBeenCalled()
        })
    })

    describe('원격 폴더 목록 기준 동기화 대상', () => {
        const remoteFolder = (id: string, type: 'inbox' | 'custom' = 'custom') => ({ id, name: id, type, messageCount: 0, unreadCount: 0 })

        test('증분 동기화는 원격에서 사라진 폴더를 건너뛰고 성공으로 끝내며 그 폴더 행은 지우지 않는다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchFolders = mock(() => Promise.resolve([remoteFolder('INBOX', 'inbox')])) as never
            const deps = createDeps({
                accountService,
                db: {
                    getFoldersByAccount: mock(() =>
                        Promise.resolve([
                            mockFolder({ id: 1, remoteFolderId: 'INBOX', syncCursor: '10' }),
                            mockFolder({ id: 2, remoteFolderId: 'OLD', type: 'custom', syncCursor: '20' }),
                        ]),
                    ),
                },
            })
            const service = createMailSyncService(deps)
            await service.syncAccount(1, 'user-1')

            expect(accountService._provider.fetchMessages).toHaveBeenCalledTimes(1)
            expect(accountService._provider.fetchMessages).toHaveBeenCalledWith(expect.objectContaining({ folderId: 'INBOX' }))
            expect(accountService.updateSyncStatus).toHaveBeenCalledWith(1, 'success')
            expect(deps.db.upsertFolder).not.toHaveBeenCalledWith(expect.objectContaining({ remoteFolderId: 'OLD' }))
            expect(deps.db.updateFolderCounts).not.toHaveBeenCalledWith(2, expect.anything(), expect.anything())
        })

        test('초기 동기화(순차)도 사라진 폴더 때문에 뒤 폴더 동기화가 멈추지 않는다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchFolders = mock(() => Promise.resolve([remoteFolder('INBOX', 'inbox')])) as never
            accountService._provider.fetchMessages = mock((params: { folderId: string }) =>
                params.folderId === 'OLD'
                    ? Promise.reject(new Error('Mailbox does not exist'))
                    : Promise.resolve({ messages: [mockMessage('ok-1')], deletedIds: [], newSyncCursor: '5' }),
            ) as never
            const deps = createDeps({
                accountService,
                db: {
                    getFoldersByAccount: mock(() =>
                        Promise.resolve([
                            mockFolder({ id: 2, remoteFolderId: 'OLD', type: 'custom' }),
                            mockFolder({ id: 1, remoteFolderId: 'INBOX' }),
                        ]),
                    ),
                },
            })
            const service = createMailSyncService(deps)
            const result = await service.syncAccount(1, 'user-1')

            expect(result.added).toBe(1)
            expect(accountService._provider.fetchMessages).toHaveBeenCalledTimes(1)
            expect(deps.db.updateFolderSyncCursor).toHaveBeenCalledWith(1, '5')
        })

        test('folderId 로 원격에 없는 폴더를 지정하면 동기화하지 않고 0 결과로 끝낸다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchFolders = mock(() => Promise.resolve([remoteFolder('INBOX', 'inbox')])) as never
            const deps = createDeps({
                accountService,
                db: {
                    getFoldersByAccount: mock(() =>
                        Promise.resolve([
                            mockFolder({ id: 1, remoteFolderId: 'INBOX' }),
                            mockFolder({ id: 2, remoteFolderId: 'OLD', type: 'custom' }),
                        ]),
                    ),
                },
            })
            const service = createMailSyncService(deps)
            const result = await service.syncAccount(1, 'user-1', 2)

            expect(accountService._provider.fetchMessages).not.toHaveBeenCalled()
            expect(result.added).toBe(0)
        })

        test('historical 의 대상 폴더 자동 선택도 원격 목록에 있는 폴더 중에서 고른다', async () => {
            const accountService = createMockAccountService()
            accountService._provider.fetchFolders = mock(() => Promise.resolve([remoteFolder('INBOX', 'inbox')])) as never
            const folders = [
                mockFolder({ id: 1, remoteFolderId: 'OLD_INBOX', type: 'inbox' }),
                mockFolder({ id: 2, remoteFolderId: 'INBOX', type: 'inbox' }),
            ]
            const deps = createDeps({
                accountService,
                db: {
                    getFoldersByAccount: mock(() => Promise.resolve(folders)),
                    getFolderById: mock((id: number) => Promise.resolve(folders.find((folder) => folder.id === id) ?? null)) as never,
                },
            })
            const service = createMailSyncService(deps)
            const result = await service.syncHistorical(1, 'user-1', {})

            expect(result.folderId).toBe(2)
            expect(accountService._provider.fetchMessages).toHaveBeenCalledWith(expect.objectContaining({ folderId: 'INBOX' }))
        })
    })

    describe('Gmail 라벨 제거와 실제 삭제 구분', () => {
        type StoredRow = { id: number; folderId: number; remoteMessageId: string }
        type FolderScript = {
            messages?: ReturnType<typeof mockMessage>[]
            deletedIds?: string[]
            removedFromFolder?: { id: string; remainingFolderIds: string[] }[]
            delayMs?: number
        }

        const INBOX_FOLDER_ID = 1
        const WORK_FOLDER_ID = 2
        const TRASH_FOLDER_ID = 3
        const gmailFolders = [
            mockFolder({ id: INBOX_FOLDER_ID, remoteFolderId: 'INBOX', type: 'inbox', syncCursor: 'h-1' }),
            mockFolder({ id: WORK_FOLDER_ID, remoteFolderId: 'Label_Work', name: 'Work', type: 'custom', syncCursor: 'h-1' }),
            mockFolder({ id: TRASH_FOLDER_ID, remoteFolderId: 'TRASH', name: 'Trash', type: 'trash', syncCursor: 'h-1' }),
        ]
        const gmailRemoteFolders = [
            { id: 'INBOX', name: 'INBOX', type: 'inbox' as const, messageCount: 0, unreadCount: 0 },
            { id: 'Label_Work', name: 'Work', type: 'custom' as const, messageCount: 0, unreadCount: 0 },
            { id: 'TRASH', name: 'TRASH', type: 'trash' as const, messageCount: 0, unreadCount: 0 },
        ]

        const createRowStore = (initialRows: Omit<StoredRow, 'id'>[]) => {
            let nextId = 100
            let rows: StoredRow[] = initialRows.map((row) => ({ ...row, id: nextId++ }))
            const isSameMessage = (row: StoredRow, remoteMessageId: string, identityScope: 'account' | 'folder', folderId: number) =>
                row.remoteMessageId === remoteMessageId && (identityScope === 'account' || row.folderId === folderId)

            return {
                rows: () => rows,
                db: {
                    upsertMessages: mock(
                        (params: { folderId: number; identityScope: 'account' | 'folder'; messages: { remoteMessageId: string }[] }) =>
                            Promise.resolve(
                                params.messages.map((message) => {
                                    const existing = rows.find((row) =>
                                        isSameMessage(row, message.remoteMessageId, params.identityScope, params.folderId),
                                    )
                                    if (existing) return { id: existing.id, isNew: false }
                                    const inserted = { id: nextId++, folderId: params.folderId, remoteMessageId: message.remoteMessageId }
                                    rows = [...rows, inserted]
                                    return { id: inserted.id, isNew: true }
                                }),
                            ),
                    ),
                    deleteMessagesByRemoteIds: mock((params: { folderId: number; identityScope: 'account' | 'folder'; remoteIds: string[] }) => {
                        rows = rows.filter(
                            (row) => !params.remoteIds.some((remoteId) => isSameMessage(row, remoteId, params.identityScope, params.folderId)),
                        )
                        return Promise.resolve()
                    }),
                    relocateMessagesFromFolder: mock(
                        (params: { fromFolderId: number; moves: { remoteMessageId: string; toFolderId: number | null }[] }) => {
                            for (const move of params.moves) {
                                const source = rows.find(
                                    (row) => row.remoteMessageId === move.remoteMessageId && row.folderId === params.fromFolderId,
                                )
                                if (!source) continue
                                const toFolderId = move.toFolderId
                                const hasTargetRow = rows.some((row) => row.remoteMessageId === move.remoteMessageId && row.folderId === toFolderId)
                                rows =
                                    toFolderId === null || hasTargetRow
                                        ? rows.filter((row) => row !== source)
                                        : rows.map((row) => (row === source ? { ...row, folderId: toFolderId } : row))
                            }
                            return Promise.resolve()
                        },
                    ),
                    countsByFolder: mock((folderId: number) =>
                        Promise.resolve({ messageCount: rows.filter((row) => row.folderId === folderId).length, unreadCount: 0 }),
                    ),
                },
            }
        }

        const runGmailSync = async (initialRows: Omit<StoredRow, 'id'>[], scripts: Record<string, FolderScript>) => {
            const store = createRowStore(initialRows)
            const accountService = createMockAccountService('gmail')
            accountService._provider.fetchFolders = mock(() => Promise.resolve(gmailRemoteFolders)) as never
            accountService._provider.fetchMessages = mock(async (params: { folderId: string }) => {
                const script = scripts[params.folderId] ?? {}
                if (script.delayMs) await new Promise((resolve) => setTimeout(resolve, script.delayMs))
                return {
                    messages: script.messages ?? [],
                    deletedIds: script.deletedIds ?? [],
                    removedFromFolder: script.removedFromFolder ?? [],
                    newSyncCursor: 'h-2',
                }
            }) as never
            const deps = createDeps({ accountService, db: { getFoldersByAccount: mock(() => Promise.resolve(gmailFolders)), ...store.db } })
            const service = createMailSyncService(deps)
            const result = await service.syncAccount(1, 'user-1')
            return { result, rows: store.rows(), deps }
        }

        test('받은편지함에서만 빠진(보관) 메일은 그 폴더 행만 지우고 계정 전체 삭제를 하지 않는다', async () => {
            const { result, rows, deps } = await runGmailSync([{ folderId: INBOX_FOLDER_ID, remoteMessageId: 'm1' }], {
                INBOX: { removedFromFolder: [{ id: 'm1', remainingFolderIds: ['CATEGORY_UPDATES', 'IMPORTANT'] }] },
            })

            expect(rows).toEqual([])
            expect(result.deleted).toBe(1)
            expect(deps.db.deleteMessagesByRemoteIds).not.toHaveBeenCalled()
            expect(deps.db.relocateMessagesFromFolder).toHaveBeenCalledWith({
                accountId: 1,
                fromFolderId: INBOX_FOLDER_ID,
                moves: [{ remoteMessageId: 'm1', toFolderId: null }],
            })
        })

        test('다른 동기화 대상 라벨에 남아 있으면 같은 행(PK)을 그 폴더로 옮기고 두 폴더 카운트를 다시 센다', async () => {
            const { result, rows, deps } = await runGmailSync([{ folderId: INBOX_FOLDER_ID, remoteMessageId: 'm1' }], {
                INBOX: { removedFromFolder: [{ id: 'm1', remainingFolderIds: ['Label_Work', 'IMPORTANT'] }] },
            })

            expect(rows).toEqual([{ id: 100, folderId: WORK_FOLDER_ID, remoteMessageId: 'm1' }])
            expect(result.deleted).toBe(0)
            expect(deps.db.updateFolderCounts).toHaveBeenCalledWith(INBOX_FOLDER_ID, 0, 0)
            expect(deps.db.updateFolderCounts).toHaveBeenCalledWith(WORK_FOLDER_ID, 1, 0)
        })

        test('행이 이미 다른 폴더에 있으면 라벨 제거는 그 행을 건드리지 않는다', async () => {
            const { rows } = await runGmailSync([{ folderId: WORK_FOLDER_ID, remoteMessageId: 'm1' }], {
                INBOX: { removedFromFolder: [{ id: 'm1', remainingFolderIds: [] }] },
            })

            expect(rows).toEqual([{ id: 100, folderId: WORK_FOLDER_ID, remoteMessageId: 'm1' }])
        })

        test('같은 회차에 INBOX 제거와 Work 추가가 오면 어느 폴더가 먼저 끝나도 행은 하나이고 Work 에 남는다', async () => {
            const scenarios = [
                { inboxDelayMs: 0, workDelayMs: 20 },
                { inboxDelayMs: 20, workDelayMs: 0 },
            ]
            for (const { inboxDelayMs, workDelayMs } of scenarios) {
                const { rows } = await runGmailSync([{ folderId: INBOX_FOLDER_ID, remoteMessageId: 'm1' }], {
                    INBOX: { removedFromFolder: [{ id: 'm1', remainingFolderIds: ['Label_Work'] }], delayMs: inboxDelayMs },
                    Label_Work: { messages: [mockMessage('m1')], delayMs: workDelayMs },
                })

                expect(rows).toEqual([{ id: 100, folderId: WORK_FOLDER_ID, remoteMessageId: 'm1' }])
            }
        })

        test('휴지통으로 옮긴 메일은 다른 라벨이 남아 있어도 휴지통 폴더로 옮긴다', async () => {
            const { rows } = await runGmailSync([{ folderId: INBOX_FOLDER_ID, remoteMessageId: 'm1' }], {
                INBOX: { removedFromFolder: [{ id: 'm1', remainingFolderIds: ['Label_Work', 'TRASH'] }], delayMs: 10 },
                TRASH: { messages: [mockMessage('m1')] },
            })

            expect(rows).toEqual([{ id: 100, folderId: TRASH_FOLDER_ID, remoteMessageId: 'm1' }])
        })

        test('실제 삭제(messagesDeleted)는 계정 범위로 지워 다른 폴더 행도 사라진다', async () => {
            const { result, rows, deps } = await runGmailSync([{ folderId: WORK_FOLDER_ID, remoteMessageId: 'm1' }], {
                INBOX: { deletedIds: ['m1'] },
            })

            expect(rows).toEqual([])
            expect(result.deleted).toBe(1)
            expect(deps.db.deleteMessagesByRemoteIds).toHaveBeenCalledWith({
                accountId: 1,
                folderId: INBOX_FOLDER_ID,
                identityScope: 'account',
                remoteIds: ['m1'],
            })
        })

        test('옮길 폴더에 같은 메시지 행이 이미 있으면 unique 충돌 대신 옮기던 행을 지우고 대상 행을 남긴다', async () => {
            const { rows } = await runGmailSync(
                [
                    { folderId: INBOX_FOLDER_ID, remoteMessageId: 'm1' },
                    { folderId: WORK_FOLDER_ID, remoteMessageId: 'm1' },
                ],
                { INBOX: { removedFromFolder: [{ id: 'm1', remainingFolderIds: ['Label_Work'] }] } },
            )

            expect(rows).toEqual([{ id: 101, folderId: WORK_FOLDER_ID, remoteMessageId: 'm1' }])
        })

        test('남은 라벨이 여러 동기화 폴더면 휴지통·스팸이 아니면 가장 먼저 만든(id 가 작은) 폴더로 정한다', async () => {
            const { deps } = await runGmailSync([{ folderId: TRASH_FOLDER_ID, remoteMessageId: 'm1' }], {
                TRASH: { removedFromFolder: [{ id: 'm1', remainingFolderIds: ['Label_Work', 'INBOX'] }] },
            })

            expect(deps.db.relocateMessagesFromFolder).toHaveBeenCalledWith(
                expect.objectContaining({ fromFolderId: TRASH_FOLDER_ID, moves: [{ remoteMessageId: 'm1', toFolderId: INBOX_FOLDER_ID }] }),
            )
        })

        test('라벨 제거 반영이 실패하면 그 폴더 커서를 전진시키지 않는다', async () => {
            const accountService = createMockAccountService('gmail')
            accountService._provider.fetchFolders = mock(() => Promise.resolve(gmailRemoteFolders)) as never
            accountService._provider.fetchMessages = mock((params: { folderId: string }) =>
                Promise.resolve({
                    messages: [],
                    deletedIds: [],
                    removedFromFolder: params.folderId === 'INBOX' ? [{ id: 'm1', remainingFolderIds: [] }] : [],
                    newSyncCursor: 'h-2',
                }),
            ) as never
            const deps = createDeps({
                accountService,
                db: {
                    getFoldersByAccount: mock(() => Promise.resolve(gmailFolders)),
                    relocateMessagesFromFolder: mock(() => Promise.reject(new Error('lock wait timeout'))),
                },
            })
            const service = createMailSyncService(deps)

            await expect(service.syncAccount(1, 'user-1')).rejects.toMatchObject({ code: 'MAIL_PROVIDER_ERROR' })
            expect(deps.db.updateFolderSyncCursor).not.toHaveBeenCalledWith(INBOX_FOLDER_ID, 'h-2')
            expect(deps.db.updateFolderSyncCursor).toHaveBeenCalledWith(WORK_FOLDER_ID, 'h-2')
        })
    })
})
