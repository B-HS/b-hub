import type { MailMessage, MailAttachment } from '../../../db/schema'
import type { MailAccountService } from './mail-account'
import type { AttachmentData, ComposeAttachment, ComposeEmailData, EmailAddress, MailProvider, ProviderAttachment } from './mail-provider'
import type { MailUploadService } from './mail-upload'
import { ATTACHMENT_MAX_SIZE } from './mail-upload'
import { createAppError, isAppError } from '../../../lib/error'
import { captureException } from '../../../lib/sentry'
import { escapeHtml, extractReferencedContentIds, sanitizeFilename, sanitizeHeaderValue, maskProviderError } from '../../../lib/mail-utils'

const REPLY_SUBJECT_PREFIX_PATTERN = /^\s*(re|회신|답장)\s*:/i
const FORWARD_SUBJECT_PREFIX_PATTERN = /^\s*(fwd?|전달)\s*:/i

const withSubjectPrefix = (subject: string | null, prefix: string, existingPrefixPattern: RegExp) => {
    const originalSubject = subject ?? ''
    return sanitizeHeaderValue(existingPrefixPattern.test(originalSubject) ? originalSubject : `${prefix} ${originalSubject}`)
}

type MailMessageSummary = Omit<MailMessage, 'bodyHtml' | 'bodyText'>

type MailMessageDb = {
    list: (params: {
        accountId?: number
        folderId?: number
        isRead?: boolean
        isStarred?: boolean
        userId: string
        page: number
        limit: number
    }) => Promise<{ data: MailMessageSummary[]; total: number }>
    getById: (id: number) => Promise<(MailMessage & { attachments: MailAttachment[] }) | null>
    getThread: (accountId: number, threadId: string) => Promise<MailMessageSummary[]>
    search: (params: {
        q?: string
        accountId?: number
        folderId?: number
        fromAddress?: string
        toAddress?: string
        hasAttachment?: boolean
        isRead?: boolean
        isStarred?: boolean
        dateFrom?: Date
        dateTo?: Date
        excludeJunk?: boolean
        userId: string
        page: number
        limit: number
    }) => Promise<{ data: MailMessageSummary[]; total: number }>
    updateFlags: (messageIds: number[], flags: Partial<Pick<MailMessage, 'isRead' | 'isStarred'>>) => Promise<void>
    moveMessages: (items: { messageId: number; remoteMessageId?: string; uid?: number | null }[], targetFolderId: number) => Promise<void>
    deleteMessages: (messageIds: number[]) => Promise<void>
    getByIds: (ids: number[]) => Promise<MailMessage[]>
    getAttachment: (attachmentId: number) => Promise<MailAttachment | null>
    updateAttachmentR2Key: (attachmentId: number, r2Key: string) => Promise<void>
    getAccountIdsByMessageIds: (
        messageIds: number[],
        userId: string,
    ) => Promise<{ messageId: number; accountId: number; remoteMessageId: string; folderId: number }[]>
    getUnreadMessages: (params: {
        userId: string
        accountId?: number
        folderId?: number
    }) => Promise<{ id: number; remoteMessageId: string; folderId: number }[]>
    getSenderList: (params: { userId: string; accountId?: number; limit: number }) => Promise<{ address: string; name: string }[]>
    countsByFolder: (folderId: number) => Promise<{ messageCount: number; unreadCount: number }>
    updateFolderCounts: (folderId: number, messageCount: number, unreadCount: number) => Promise<void>
    getFolderById: (id: number) => Promise<{ id: number; accountId: number; remoteFolderId: string } | null>
}

type MailMessageInfo = Awaited<ReturnType<MailMessageDb['getAccountIdsByMessageIds']>>[number]

type FlagAction = 'markRead' | 'markUnread' | 'markStarred' | 'unmarkStarred'

type StorageService = {
    upload: (key: string, body: Buffer, contentType: string) => Promise<void>
    getUrl: (key: string) => string
    download: (key: string) => Promise<Buffer | null>
}

type MailMessageServiceDeps = {
    db: MailMessageDb
    accountService: MailAccountService
    storageService?: StorageService
    uploadService?: MailUploadService
}

const groupByAccountFolder = (infos: MailMessageInfo[]) => {
    const grouped = new Map<string, { accountId: number; folderId: number; infos: MailMessageInfo[] }>()
    for (const info of infos) {
        const key = `${info.accountId}:${info.folderId}`
        const group = grouped.get(key) ?? { accountId: info.accountId, folderId: info.folderId, infos: [] }
        group.infos.push(info)
        grouped.set(key, group)
    }
    return [...grouped.values()]
}

const groupByAccount = (infos: MailMessageInfo[]) => {
    const grouped = new Map<number, Map<number, MailMessageInfo[]>>()
    for (const info of infos) {
        const folderGroups = grouped.get(info.accountId) ?? new Map<number, MailMessageInfo[]>()
        const group = folderGroups.get(info.folderId) ?? []
        group.push(info)
        folderGroups.set(info.folderId, group)
        grouped.set(info.accountId, folderGroups)
    }
    return [...grouped.entries()].map(([accountId, folderGroups]) => ({
        accountId,
        folderGroups: [...folderGroups.entries()].map(([folderId, infos]) => ({ folderId, infos })),
    }))
}

const matchAttachmentRef = (refs: ProviderAttachment[], attachment: MailAttachment): ProviderAttachment | null => {
    if (attachment.contentId) {
        const byContentId = refs.find((r) => r.contentId && r.contentId === attachment.contentId)
        if (byContentId) return byContentId
    }
    if (attachment.filename) {
        const byName = refs.filter((r) => r.filename === attachment.filename)
        if (byName.length === 1) return byName[0]
        const bySize = byName.find((r) => attachment.sizeBytes != null && r.sizeBytes === attachment.sizeBytes)
        if (bySize) return bySize
        if (byName.length > 0) return byName[0]
    }
    if (refs.length === 1) return refs[0]
    return null
}

const downloadAttachmentViaProvider = async (
    provider: MailProvider,
    remoteMessageId: string,
    remoteAttachmentId: string,
    attachment: MailAttachment,
    remoteFolderId?: string,
): Promise<AttachmentData> => {
    try {
        return await provider.downloadAttachment(remoteMessageId, remoteAttachmentId, remoteFolderId)
    } catch (firstError) {
        const detail = await provider.fetchMessageDetail(remoteMessageId).catch(() => null)
        const match = detail ? matchAttachmentRef(detail.attachments, attachment) : null
        if (!match || match.id === remoteAttachmentId) throw firstError
        return await provider.downloadAttachment(remoteMessageId, match.id, remoteFolderId)
    }
}

export const createMailMessageService = (deps: MailMessageServiceDeps) => {
    const list = async (
        userId: string,
        query: {
            accountId?: number
            folderId?: number
            isRead?: boolean
            isStarred?: boolean
            page?: number
            limit?: number
        },
    ) => {
        return deps.db.list({
            userId,
            accountId: query.accountId,
            folderId: query.folderId,
            isRead: query.isRead,
            isStarred: query.isStarred,
            page: query.page ?? 1,
            limit: query.limit ?? 20,
        })
    }

    const recountFolders = async (folderIds: number[]) => {
        await Promise.all(
            [...new Set(folderIds)].map(async (folderId) => {
                const counts = await deps.db.countsByFolder(folderId)
                await deps.db.updateFolderCounts(folderId, counts.messageCount, counts.unreadCount)
            }),
        )
    }

    const getById = async (userId: string, messageId: number, options: { markRead?: boolean } = {}) => {
        const msg = await deps.db.getById(messageId)
        if (!msg) throw createAppError('MAIL_MESSAGE_NOT_FOUND')

        const accounts = await deps.accountService.list(userId)
        if (!accounts.some((a) => a.id === msg.accountId)) throw createAppError('MAIL_MESSAGE_NOT_FOUND')

        if (!msg.isRead && options.markRead !== false) {
            await applyFlagAction(userId, [messageId], 'markRead', { remoteSync: 'background' }).catch(captureException)
        }

        return msg
    }

    const getThread = async (userId: string, accountId: number, threadId: string) => {
        await deps.accountService.getById(accountId, userId)
        return deps.db.getThread(accountId, threadId)
    }

    const syncFlagActionToProvider = async (userId: string, msgInfos: MailMessageInfo[], action: FlagAction) => {
        for (const { accountId, folderGroups } of groupByAccount(msgInfos)) {
            try {
                const { provider } = await deps.accountService.getProvider(accountId, userId)
                await provider.connect()
                try {
                    for (const { folderId, infos } of folderGroups) {
                        try {
                            const folder = await deps.db.getFolderById(folderId)
                            await provider[action](
                                infos.map((info) => info.remoteMessageId),
                                folder?.remoteFolderId,
                            )
                        } catch (error) {
                            captureException(error)
                        }
                    }
                } finally {
                    await provider.disconnect().catch(captureException)
                }
            } catch (error) {
                captureException(error)
            }
        }
    }

    const applyFlagAction = async (userId: string, messageIds: number[], action: FlagAction, options: { remoteSync?: 'background' } = {}) => {
        const msgInfos = await deps.db.getAccountIdsByMessageIds(messageIds, userId)
        if (msgInfos.length === 0) throw createAppError('MAIL_MESSAGE_NOT_FOUND')

        const flagUpdate: Partial<Pick<MailMessage, 'isRead' | 'isStarred'>> =
            action === 'markRead'
                ? { isRead: true }
                : action === 'markUnread'
                  ? { isRead: false }
                  : action === 'markStarred'
                    ? { isStarred: true }
                    : { isStarred: false }

        if (options.remoteSync === 'background') syncFlagActionToProvider(userId, msgInfos, action).catch(captureException)
        else await syncFlagActionToProvider(userId, msgInfos, action)

        await deps.db.updateFlags(
            msgInfos.map((info) => info.messageId),
            flagUpdate,
        )

        if (action === 'markRead' || action === 'markUnread') await recountFolders(msgInfos.map((m) => m.folderId))
    }

    const markRead = (userId: string, messageIds: number[]) => applyFlagAction(userId, messageIds, 'markRead')
    const markUnread = (userId: string, messageIds: number[]) => applyFlagAction(userId, messageIds, 'markUnread')

    const markAllRead = async (userId: string, params: { accountId?: number; folderId?: number }) => {
        let accountId: number
        if (params.folderId) {
            const folder = await deps.db.getFolderById(params.folderId)
            if (!folder) throw createAppError('MAIL_FOLDER_NOT_FOUND')
            await deps.accountService.getById(folder.accountId, userId)
            accountId = folder.accountId
        } else if (params.accountId) {
            await deps.accountService.getById(params.accountId, userId)
            accountId = params.accountId
        } else {
            throw createAppError('VALIDATION_ERROR')
        }

        const unread = await deps.db.getUnreadMessages({ userId, accountId: params.accountId, folderId: params.folderId })
        if (unread.length === 0) return { updated: 0 }

        const grouped = new Map<number, string[]>()
        for (const m of unread) {
            const arr = grouped.get(m.folderId) ?? []
            arr.push(m.remoteMessageId)
            grouped.set(m.folderId, arr)
        }

        await deps.db.updateFlags(
            unread.map((m) => m.id),
            { isRead: true },
        )
        await recountFolders([...grouped.keys()])

        try {
            const { provider } = await deps.accountService.getProvider(accountId, userId)
            await provider.connect()
            try {
                for (const [fid, remoteIds] of grouped) {
                    const folder = await deps.db.getFolderById(fid)
                    await provider.markRead(remoteIds, folder?.remoteFolderId).catch(captureException)
                }
            } finally {
                await provider.disconnect().catch(captureException)
            }
        } catch (error) {
            captureException(error)
        }

        return { updated: unread.length }
    }

    const markStarred = (userId: string, messageIds: number[]) => applyFlagAction(userId, messageIds, 'markStarred')
    const unmarkStarred = (userId: string, messageIds: number[]) => applyFlagAction(userId, messageIds, 'unmarkStarred')

    const moveToFolder = async (userId: string, messageIds: number[], targetFolderId: number) => {
        const msgInfos = await deps.db.getAccountIdsByMessageIds(messageIds, userId)
        if (msgInfos.length === 0) throw createAppError('MAIL_MESSAGE_NOT_FOUND')

        const targetFolder = await deps.db.getFolderById(targetFolderId)
        if (!targetFolder) throw createAppError('MAIL_FOLDER_NOT_FOUND')
        if (msgInfos.some((info) => info.accountId !== targetFolder.accountId)) throw createAppError('MAIL_FOLDER_NOT_FOUND')

        const movedRemoteIds = new Map<number, { remoteMessageId: string; uid: number | null }>()

        for (const { accountId, folderId, infos } of groupByAccountFolder(msgInfos)) {
            try {
                const { provider } = await deps.accountService.getProvider(accountId, userId)
                const sourceFolder = await deps.db.getFolderById(folderId)
                await provider.connect()
                try {
                    const moved = await provider.moveMessage(
                        infos.map((info) => info.remoteMessageId),
                        targetFolder.remoteFolderId,
                        sourceFolder?.remoteFolderId,
                    )
                    const uidMap = moved?.uidMap
                    if (uidMap) {
                        for (const info of infos) {
                            const movedRemoteId = uidMap[info.remoteMessageId]
                            if (!movedRemoteId) continue
                            const movedUid = Number.parseInt(movedRemoteId, 10)
                            movedRemoteIds.set(info.messageId, {
                                remoteMessageId: movedRemoteId,
                                uid: Number.isNaN(movedUid) ? null : movedUid,
                            })
                        }
                    }
                } finally {
                    await provider.disconnect().catch(captureException)
                }
            } catch (error) {
                captureException(error)
            }
        }

        await deps.db.moveMessages(
            msgInfos.map(({ messageId }) => {
                const moved = movedRemoteIds.get(messageId)
                if (!moved) return { messageId }
                return { messageId, remoteMessageId: moved.remoteMessageId, uid: moved.uid }
            }),
            targetFolderId,
        )
        await recountFolders([...msgInfos.map((info) => info.folderId), targetFolderId])
    }

    const deleteMessages = async (userId: string, messageIds: number[]) => {
        const msgInfos = await deps.db.getAccountIdsByMessageIds(messageIds, userId)
        if (msgInfos.length === 0) throw createAppError('MAIL_MESSAGE_NOT_FOUND')

        for (const { accountId, folderId, infos } of groupByAccountFolder(msgInfos)) {
            try {
                const { provider } = await deps.accountService.getProvider(accountId, userId)
                const folder = await deps.db.getFolderById(folderId)
                await provider.connect()
                try {
                    await provider.deleteMessage(
                        infos.map((info) => info.remoteMessageId),
                        folder?.remoteFolderId,
                    )
                } finally {
                    await provider.disconnect().catch(captureException)
                }
            } catch (error) {
                captureException(error)
            }
        }

        await deps.db.deleteMessages(msgInfos.map((info) => info.messageId))
        await recountFolders(msgInfos.map((info) => info.folderId))
    }

    const search = async (
        userId: string,
        query: {
            q?: string
            accountId?: number
            folderId?: number
            fromAddress?: string
            toAddress?: string
            hasAttachment?: boolean
            isRead?: boolean
            isStarred?: boolean
            dateFrom?: Date
            dateTo?: Date
            excludeJunk?: boolean
            page?: number
            limit?: number
        },
    ) => {
        return deps.db.search({
            q: query.q,
            accountId: query.accountId,
            folderId: query.folderId,
            fromAddress: query.fromAddress,
            toAddress: query.toAddress,
            hasAttachment: query.hasAttachment,
            isRead: query.isRead,
            isStarred: query.isStarred,
            dateFrom: query.dateFrom,
            dateTo: query.dateTo,
            excludeJunk: query.excludeJunk ?? true,
            userId,
            page: query.page ?? 1,
            limit: query.limit ?? 20,
        })
    }

    const downloadAttachment = async (userId: string, messageId: number, attachmentId: number) => {
        const msg = await getById(userId, messageId)
        const attachment = await deps.db.getAttachment(attachmentId)
        if (!attachment || attachment.messageId !== messageId) throw createAppError('MAIL_ATTACHMENT_NOT_FOUND')

        if (attachment.r2Key && deps.storageService) {
            try {
                const cached = await deps.storageService.download(attachment.r2Key)
                if (cached) {
                    return {
                        content: cached,
                        filename: attachment.filename ?? 'attachment',
                        mimeType: attachment.mimeType ?? 'application/octet-stream',
                    }
                }
            } catch (error) {
                console.error('[mail] cached attachment read failed, refetching from provider', {
                    attachmentId,
                    reason: error instanceof Error ? error.message : 'unknown',
                })
            }
        }

        if (!attachment.remoteAttachmentId) throw createAppError('MAIL_ATTACHMENT_NOT_FOUND')

        let data: AttachmentData
        try {
            const folder = await deps.db.getFolderById(msg.folderId)
            const { provider } = await deps.accountService.getProvider(msg.accountId, userId)
            await provider.connect()
            try {
                data = await downloadAttachmentViaProvider(
                    provider,
                    msg.remoteMessageId,
                    attachment.remoteAttachmentId,
                    attachment,
                    folder?.remoteFolderId,
                )
            } finally {
                await provider.disconnect().catch(() => {})
            }
        } catch (error) {
            if (isAppError(error)) throw error
            console.error('[mail] attachment download failed', {
                messageId,
                attachmentId,
                reason: error instanceof Error ? error.message : 'unknown',
            })
            throw createAppError('MAIL_ATTACHMENT_DOWNLOAD_FAILED', {
                message: maskProviderError(error instanceof Error ? error.message : 'Unknown error'),
            })
        }

        const filename = attachment.filename ?? data.filename
        const mimeType = attachment.mimeType ?? data.mimeType

        if (deps.storageService) {
            try {
                const r2Key = `mail/attachments/${messageId}/${attachmentId}/${sanitizeFilename(filename)}`
                await deps.storageService.upload(r2Key, data.content, mimeType)
                await deps.db.updateAttachmentR2Key(attachmentId, r2Key)
            } catch (error) {
                console.error('[mail] attachment cache write failed, returning content anyway', {
                    attachmentId,
                    reason: error instanceof Error ? error.message : 'unknown',
                })
            }
        }

        return { content: data.content, filename, mimeType }
    }

    const resolveUploadedAttachments = async (userId: string, attachmentIds: number[] | undefined) => {
        if (!attachmentIds?.length || !deps.uploadService) return []
        return deps.uploadService.resolveForSend(attachmentIds, userId)
    }

    const send = async (userId: string, accountId: number, data: ComposeEmailData) => {
        const uploaded = await resolveUploadedAttachments(userId, data.attachmentIds)
        if (uploaded.length > 0) data = { ...data, attachments: [...(data.attachments ?? []), ...uploaded] }

        const { provider } = await deps.accountService.getProvider(accountId, userId)
        try {
            await provider.connect()
            const result = await provider.sendMessage(data)
            await provider.disconnect()
            return result
        } catch (error) {
            await provider.disconnect().catch(() => {})
            throw createAppError('MAIL_SEND_FAILED', {
                message: maskProviderError(error instanceof Error ? error.message : 'Unknown error'),
            })
        }
    }

    const reply = async (
        userId: string,
        messageId: number,
        data: {
            bodyHtml?: string
            bodyText?: string
            to?: EmailAddress[]
            cc?: EmailAddress[]
            bcc?: EmailAddress[]
            attachmentIds?: number[]
        },
    ) => {
        const original = await getById(userId, messageId)

        const to = data.to ?? (original.fromAddress ? [original.fromAddress] : [])
        const inReplyTo = original.messageIdHeader ?? undefined
        const references = [original.referencesHeader, original.messageIdHeader].filter(Boolean).join(' ') || undefined

        return send(userId, original.accountId, {
            to,
            cc: data.cc,
            bcc: data.bcc,
            subject: withSubjectPrefix(original.subject, 'Re:', REPLY_SUBJECT_PREFIX_PATTERN),
            bodyHtml: data.bodyHtml,
            bodyText: data.bodyText,
            inReplyTo,
            references,
            threadId: original.threadId ?? undefined,
            attachmentIds: data.attachmentIds,
        })
    }

    const forward = async (
        userId: string,
        messageId: number,
        data: {
            to: EmailAddress[]
            cc?: EmailAddress[]
            bcc?: EmailAddress[]
            bodyHtml?: string
            attachmentIds?: number[]
        },
    ) => {
        const original = await getById(userId, messageId)

        const originalBody = original.bodyHtml ?? (original.bodyText ? escapeHtml(original.bodyText).replace(/\r?\n/g, '<br/>') : '')
        const forwardBody = `${data.bodyHtml ?? ''}<br/><br/>---------- Forwarded message ----------<br/>From: ${escapeHtml(original.fromAddress?.address ?? '')}<br/>Subject: ${escapeHtml(original.subject ?? '')}<br/><br/>${originalBody}`

        const uploaded = await resolveUploadedAttachments(userId, data.attachmentIds)
        let totalBytes = Buffer.byteLength(forwardBody) + uploaded.reduce((sum, attachment) => sum + attachment.content.length, 0)
        if (totalBytes > ATTACHMENT_MAX_SIZE) throw createAppError('MAIL_UPLOAD_TOO_LARGE')

        const referencedContentIds = extractReferencedContentIds(original.bodyHtml)
        const forwardedAttachments: ComposeAttachment[] = []
        for (const attachment of original.attachments) {
            const file = await downloadAttachment(userId, messageId, attachment.id)
            totalBytes += file.content.length
            if (totalBytes > ATTACHMENT_MAX_SIZE) throw createAppError('MAIL_UPLOAD_TOO_LARGE')
            const contentId = attachment.contentId && referencedContentIds.has(attachment.contentId) ? attachment.contentId : undefined
            forwardedAttachments.push({ content: file.content, filename: file.filename, mimeType: file.mimeType, contentId })
        }

        return send(userId, original.accountId, {
            to: data.to,
            cc: data.cc,
            bcc: data.bcc,
            subject: withSubjectPrefix(original.subject, 'Fwd:', FORWARD_SUBJECT_PREFIX_PATTERN),
            bodyHtml: forwardBody,
            attachments: [...forwardedAttachments, ...uploaded],
        })
    }

    const getSenderList = async (userId: string, query: { accountId?: number; limit?: number }) => {
        return deps.db.getSenderList({
            userId,
            accountId: query.accountId,
            limit: query.limit ?? 10000,
        })
    }

    return {
        list,
        getById,
        getThread,
        markRead,
        markUnread,
        markAllRead,
        markStarred,
        unmarkStarred,
        moveToFolder,
        deleteMessages,
        search,
        downloadAttachment,
        send,
        reply,
        forward,
        getSenderList,
    }
}

export type MailMessageService = ReturnType<typeof createMailMessageService>
