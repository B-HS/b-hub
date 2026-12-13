import type {
    MailProvider,
    ProviderFolder,
    ProviderMessage,
    ProviderSyncResult,
    ProviderFolderRemoval,
    FetchMessagesOptions,
    FetchFoldersOptions,
    ComposeAttachment,
    ComposeEmailData,
    AttachmentData,
    EmailAddress,
} from '../mail-provider'
import { parseEmailAddress, getHeader, getBody, getAttachments } from './gmail-helpers'
import { sanitizeHeaderValue, sanitizeQuotedFilename, encodeMimeWord, formatMailAddress, htmlToPlainText } from '../../../../lib/mail-utils'
import { captureException } from '../../../../lib/sentry'

type GmailProviderDeps = {
    email: string
    betterAuthAccountId: string
    getOAuthToken: (accountId: string) => Promise<{ accessToken: string; refreshToken?: string; accessTokenExpiresAt?: Date | null } | null>
    refreshOAuthToken: (betterAuthAccountId: string, refreshToken: string) => Promise<string>
}

type GmailFetchedMessage = {
    message: ProviderMessage
    labelIds: string[]
}

const GMAIL_API = 'https://gmail.googleapis.com/gmail/v1/users/me'
const TOKEN_REFRESH_MARGIN_MS = 5 * 60 * 1000
const GMAIL_NOT_FOUND_STATUS = 404
const GMAIL_HISTORY_CURSOR_EXPIRED_STATUSES = [400, 404]
const GMAIL_RETRYABLE_CLIENT_ERROR_STATUSES = [401, 403, 429]
const GMAIL_SERVER_ERROR_MIN_STATUS = 500
const MESSAGE_STATE_LABEL_IDS = ['UNREAD', 'STARRED']

const createGmailApiError = (status: number) => Object.assign(new Error(`Gmail API error ${status}`), { gmailApiStatus: status })

const getGmailApiStatus = (error: unknown) =>
    error instanceof Error && 'gmailApiStatus' in error && typeof error.gmailApiStatus === 'number' ? error.gmailApiStatus : null

const isRetryableGmailFetchError = (error: unknown) => {
    const status = getGmailApiStatus(error)
    if (status === null) return true
    return GMAIL_RETRYABLE_CLIENT_ERROR_STATUSES.includes(status) || status >= GMAIL_SERVER_ERROR_MIN_STATUS
}

const hasMessageStateLabel = (labelIds: string[] | undefined) => !!labelIds?.some((labelId) => MESSAGE_STATE_LABEL_IDS.includes(labelId))

const toValidDate = (value: string | number) => {
    const date = new Date(value)
    return Number.isNaN(date.getTime()) ? null : date
}

const LABEL_TYPE_MAP: Record<string, ProviderFolder['type']> = {
    INBOX: 'inbox',
    SENT: 'sent',
    DRAFT: 'drafts',
    TRASH: 'trash',
    SPAM: 'spam',
}

export const createGmailProvider = (deps: GmailProviderDeps): MailProvider => {
    let accessToken: string | null = null
    let refreshToken: string | null = null
    let accessTokenExpiresAt: Date | null = null
    let refreshPromise: Promise<string> | null = null

    const refreshAccessToken = (currentRefreshToken: string) => {
        if (!refreshPromise) {
            refreshPromise = deps
                .refreshOAuthToken(deps.betterAuthAccountId, currentRefreshToken)
                .then((newToken) => {
                    accessToken = newToken
                    accessTokenExpiresAt = null
                    refreshPromise = null
                    return newToken
                })
                .catch((err) => {
                    accessToken = null
                    refreshToken = null
                    accessTokenExpiresAt = null
                    refreshPromise = null
                    throw err
                })
        }
        return refreshPromise
    }

    const getToken = async (): Promise<string> => {
        if (!accessToken) {
            const tokens = await deps.getOAuthToken(deps.betterAuthAccountId)
            if (!tokens) throw new Error('OAuth token not found')
            accessToken = tokens.accessToken
            refreshToken = tokens.refreshToken ?? null
            accessTokenExpiresAt = tokens.accessTokenExpiresAt ?? null
        }

        if (!refreshToken || !accessTokenExpiresAt) return accessToken
        if (accessTokenExpiresAt.getTime() - Date.now() > TOKEN_REFRESH_MARGIN_MS) return accessToken

        const previousToken = accessToken
        const previousRefreshToken = refreshToken
        try {
            return await refreshAccessToken(previousRefreshToken)
        } catch {
            accessToken = previousToken
            refreshToken = previousRefreshToken
            accessTokenExpiresAt = null
            return previousToken
        }
    }

    const gmailFetch = async (path: string, options: RequestInit = {}, retries = 3): Promise<Response> => {
        let token = await getToken()
        let res = await fetch(`${GMAIL_API}${path}`, {
            ...options,
            headers: { Authorization: `Bearer ${token}`, ...options.headers },
        })

        if (res.status === 401 && refreshToken) {
            token = await refreshAccessToken(refreshToken)
            res = await fetch(`${GMAIL_API}${path}`, {
                ...options,
                headers: { Authorization: `Bearer ${token}`, ...options.headers },
            })
        }

        if (res.status === 429 && retries > 0) {
            const delay = (4 - retries) * 1000
            await new Promise((r) => setTimeout(r, delay))
            return gmailFetch(path, options, retries - 1)
        }

        if (!res.ok) {
            await res.text()
            console.error(`Gmail API error ${res.status}`)
            throw createGmailApiError(res.status)
        }
        return res
    }

    const parseMessage = (raw: Record<string, unknown>): ProviderMessage => {
        const payload = raw.payload as Record<string, unknown>
        const headers = (payload.headers as { name: string; value: string }[]) ?? []
        const labelIds = (raw.labelIds as string[]) ?? []
        const { html, text } = getBody(payload)
        const snippet = (raw.snippet as string) ?? null
        const fromHeader = getHeader(headers, 'From')
        const fromParsed = parseEmailAddress(fromHeader)

        return {
            id: raw.id as string,
            threadId: (raw.threadId as string) ?? undefined,
            messageIdHeader: getHeader(headers, 'Message-Id') || undefined,
            inReplyTo: getHeader(headers, 'In-Reply-To') || undefined,
            references: getHeader(headers, 'References') || undefined,
            from: fromParsed[0] ?? null,
            to: parseEmailAddress(getHeader(headers, 'To')),
            cc: parseEmailAddress(getHeader(headers, 'Cc')),
            bcc: parseEmailAddress(getHeader(headers, 'Bcc')),
            subject: getHeader(headers, 'Subject') || null,
            bodyHtml: html,
            bodyText: text ?? (html ? htmlToPlainText(html) : null),
            snippet,
            isRead: !labelIds.includes('UNREAD'),
            isStarred: labelIds.includes('STARRED'),
            isDraft: labelIds.includes('DRAFT'),
            sentAt: getHeader(headers, 'Date') ? toValidDate(getHeader(headers, 'Date')) : null,
            receivedAt: raw.internalDate ? toValidDate(parseInt(raw.internalDate as string, 10)) : null,
            attachments: getAttachments(payload, html),
        }
    }

    const fetchMessagesBatch = async (ids: string[], skipNotFound = false) => {
        const entries: GmailFetchedMessage[] = []
        for (let i = 0; i < ids.length; i += 15) {
            const batch = ids.slice(i, i + 15)
            const results = await Promise.all(
                batch.map(async (id) => {
                    let hasReceivedBody = false
                    try {
                        const res = await gmailFetch(`/messages/${id}?format=full`)
                        const body = await res.text()
                        hasReceivedBody = true
                        const raw = JSON.parse(body) as Record<string, unknown>
                        return { message: parseMessage(raw), labelIds: (raw.labelIds as string[]) ?? [] }
                    } catch (error) {
                        if (!skipNotFound) throw new Error(`Failed to fetch message ${id}`)
                        if (getGmailApiStatus(error) === GMAIL_NOT_FOUND_STATUS) return null
                        if (!hasReceivedBody && isRetryableGmailFetchError(error)) throw error
                        captureException(error)
                        return null
                    }
                }),
            )
            entries.push(...results.filter((entry): entry is GmailFetchedMessage => entry !== null))
        }
        return entries
    }

    const listHistoryChanges = async (folderId: string, cursor: string, batchSize: number) => {
        const changedIds = new Set<string>()
        const labelRemovedIds = new Set<string>()
        const deletedIds = new Set<string>()
        let latestHistoryId: string | null = null
        let pageToken: string | undefined

        try {
            do {
                const params = new URLSearchParams({
                    startHistoryId: cursor,
                    maxResults: batchSize.toString(),
                })
                if (folderId) params.set('labelId', folderId)
                if (pageToken) params.set('pageToken', pageToken)

                const historyRes = await gmailFetch(`/history?${params}`)
                const historyData = (await historyRes.json()) as Record<string, unknown>
                const history = (historyData.history as Record<string, unknown>[]) ?? []
                latestHistoryId = (historyData.historyId as string) ?? null
                pageToken = historyData.nextPageToken as string | undefined

                for (const entry of history) {
                    const msgsAdded = entry.messagesAdded as { message: { id: string } }[] | undefined
                    const msgsDeleted = entry.messagesDeleted as { message: { id: string } }[] | undefined
                    const lblsAdded = entry.labelsAdded as { message: { id: string }; labelIds: string[] }[] | undefined
                    const lblsRemoved = entry.labelsRemoved as { message: { id: string }; labelIds: string[] }[] | undefined
                    if (msgsAdded) msgsAdded.forEach((m) => changedIds.add(m.message.id))
                    if (msgsDeleted) msgsDeleted.forEach((m) => deletedIds.add(m.message.id))
                    if (lblsAdded) {
                        lblsAdded.forEach((m) => {
                            if (!folderId || m.labelIds?.includes(folderId) || hasMessageStateLabel(m.labelIds)) {
                                changedIds.add(m.message.id)
                            }
                        })
                    }
                    if (lblsRemoved) {
                        lblsRemoved.forEach((m) => {
                            if (folderId && m.labelIds?.includes(folderId)) labelRemovedIds.add(m.message.id)
                            else if (hasMessageStateLabel(m.labelIds)) changedIds.add(m.message.id)
                        })
                    }
                }
            } while (pageToken)
        } catch (error) {
            const status = getGmailApiStatus(error)
            if (status !== null && GMAIL_HISTORY_CURSOR_EXPIRED_STATUSES.includes(status)) return null
            throw error
        }

        return { changedIds, labelRemovedIds, deletedIds, latestHistoryId }
    }

    return {
        async connect() {
            await getToken()
        },

        async disconnect() {
            accessToken = null
            refreshToken = null
            accessTokenExpiresAt = null
        },

        async testConnection() {
            try {
                await gmailFetch('/profile')
                return { success: true }
            } catch (e) {
                return { success: false, error: e instanceof Error ? e.message : 'Unknown error' }
            }
        },

        async fetchFolders(options?: FetchFoldersOptions): Promise<ProviderFolder[]> {
            const includeCounts = options?.includeCounts ?? true
            const res = await gmailFetch('/labels')
            const data = (await res.json()) as { labels: Record<string, unknown>[] }

            const SKIP_LABELS = new Set([
                'IMPORTANT',
                'CHAT',
                'CATEGORY_PERSONAL',
                'CATEGORY_SOCIAL',
                'CATEGORY_PROMOTIONS',
                'CATEGORY_UPDATES',
                'CATEGORY_FORUMS',
                'STARRED',
                'UNREAD',
            ])

            const filtered = data.labels.filter((label) => !SKIP_LABELS.has(label.id as string))

            const folders = await Promise.all(
                filtered.map(async (label) => {
                    const id = label.id as string
                    const name = label.name as string
                    const type = LABEL_TYPE_MAP[id] ?? 'custom'

                    if (!includeCounts) return { id, name, type, messageCount: 0, unreadCount: 0 } as ProviderFolder

                    const detailRes = await gmailFetch(`/labels/${id}`)
                    const detail = (await detailRes.json()) as Record<string, unknown>

                    return {
                        id,
                        name,
                        type,
                        messageCount: (detail.messagesTotal as number) ?? 0,
                        unreadCount: (detail.messagesUnread as number) ?? 0,
                    } as ProviderFolder
                }),
            )

            return folders
        },

        async fetchMessages(options: FetchMessagesOptions): Promise<ProviderSyncResult> {
            const { folderId, cursor, batchSize = 100, direction = 'forward' } = options

            if (direction === 'backward') {
                const params = new URLSearchParams({ maxResults: batchSize.toString() })
                if (folderId) params.set('labelIds', folderId)
                if (cursor) params.set('pageToken', cursor)

                const listRes = await gmailFetch(`/messages?${params}`)
                const listData = (await listRes.json()) as Record<string, unknown>
                const messageRefs = (listData.messages as { id: string }[]) ?? []

                const entries = await fetchMessagesBatch(messageRefs.map((r) => r.id))

                return {
                    messages: entries.map((entry) => entry.message),
                    deletedIds: [],
                    newSyncCursor: (listData.nextPageToken as string) ?? null,
                    totalEstimate: (listData.resultSizeEstimate as number) ?? undefined,
                }
            }

            if (cursor) {
                const changes = await listHistoryChanges(folderId, cursor, batchSize)
                if (changes) {
                    const { changedIds, labelRemovedIds, deletedIds } = changes
                    for (const id of deletedIds) {
                        changedIds.delete(id)
                        labelRemovedIds.delete(id)
                    }
                    for (const id of labelRemovedIds) changedIds.delete(id)

                    const fetched = await fetchMessagesBatch([...changedIds, ...labelRemovedIds], true)
                    const fetchedById = new Map(fetched.map((entry) => [entry.message.id, entry]))
                    const messages = [...changedIds].flatMap((id) => fetchedById.get(id)?.message ?? [])
                    const removedFromFolder: ProviderFolderRemoval[] = []
                    for (const id of labelRemovedIds) {
                        const entry = fetchedById.get(id)
                        if (!entry) deletedIds.add(id)
                        else if (entry.labelIds.includes(folderId)) messages.push(entry.message)
                        else removedFromFolder.push({ id, remainingFolderIds: entry.labelIds })
                    }

                    return {
                        messages,
                        deletedIds: Array.from(deletedIds),
                        removedFromFolder,
                        newSyncCursor: changes.latestHistoryId ?? cursor,
                    }
                }
            }

            const profileRes = await gmailFetch('/profile')
            const profile = (await profileRes.json()) as Record<string, unknown>
            const baselineHistoryId = (profile.historyId as string)?.toString() ?? null

            const params = new URLSearchParams({ maxResults: batchSize.toString() })
            if (folderId) params.set('labelIds', folderId)

            const listRes = await gmailFetch(`/messages?${params}`)
            const listData = (await listRes.json()) as Record<string, unknown>
            const messageRefs = (listData.messages as { id: string }[]) ?? []

            const entries = await fetchMessagesBatch(messageRefs.map((r) => r.id))

            return {
                messages: entries.map((entry) => entry.message),
                deletedIds: [],
                newSyncCursor: baselineHistoryId,
                totalEstimate: (listData.resultSizeEstimate as number) ?? undefined,
            }
        },

        async fetchMessageDetail(messageId: string): Promise<ProviderMessage | null> {
            try {
                const res = await gmailFetch(`/messages/${messageId}?format=full`)
                return parseMessage((await res.json()) as Record<string, unknown>)
            } catch {
                return null
            }
        },

        async markRead(messageIds: string[]) {
            for (const id of messageIds) {
                await gmailFetch(`/messages/${id}/modify`, {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({ removeLabelIds: ['UNREAD'] }),
                })
            }
        },

        async markUnread(messageIds: string[]) {
            for (const id of messageIds) {
                await gmailFetch(`/messages/${id}/modify`, {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({ addLabelIds: ['UNREAD'] }),
                })
            }
        },

        async markStarred(messageIds: string[]) {
            for (const id of messageIds) {
                await gmailFetch(`/messages/${id}/modify`, {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({ addLabelIds: ['STARRED'] }),
                })
            }
        },

        async unmarkStarred(messageIds: string[]) {
            for (const id of messageIds) {
                await gmailFetch(`/messages/${id}/modify`, {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({ removeLabelIds: ['STARRED'] }),
                })
            }
        },

        async moveMessage(messageIds: string[], targetFolderId: string, sourceFolderId?: string) {
            for (const id of messageIds) {
                const body: Record<string, string[]> = { addLabelIds: [targetFolderId] }
                if (sourceFolderId) body.removeLabelIds = [sourceFolderId]
                await gmailFetch(`/messages/${id}/modify`, {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify(body),
                })
            }
        },

        async deleteMessage(messageIds: string[]) {
            for (const id of messageIds) {
                await gmailFetch(`/messages/${id}/trash`, { method: 'POST' })
            }
        },

        async downloadAttachment(messageId: string, attachmentId: string, _folderId?: string): Promise<AttachmentData> {
            const res = await gmailFetch(`/messages/${messageId}/attachments/${attachmentId}`)
            const data = (await res.json()) as { data?: string }
            if (!data.data) throw new Error(`Gmail attachment ${attachmentId} returned no data`)
            const content = Buffer.from(data.data.replace(/-/g, '+').replace(/_/g, '/'), 'base64')
            const MAX_ATTACHMENT_SIZE = 25 * 1024 * 1024
            if (content.length > MAX_ATTACHMENT_SIZE) {
                throw new Error('Attachment exceeds maximum size (25MB)')
            }

            let filename = 'attachment'
            let mimeType = 'application/octet-stream'
            try {
                const msgRes = await gmailFetch(`/messages/${messageId}?format=full`)
                const msgData = (await msgRes.json()) as Record<string, unknown>
                const att = getAttachments(msgData.payload as Record<string, unknown>).find((a) => a.id === attachmentId)
                if (att) {
                    filename = att.filename ?? filename
                    mimeType = att.mimeType ?? mimeType
                }
            } catch {}

            return { content, filename, mimeType }
        },

        async sendMessage(data: ComposeEmailData): Promise<{ messageId: string }> {
            const formatAddr = (a: EmailAddress) => formatMailAddress(a)
            const headers: string[] = []
            headers.push(`To: ${data.to.map(formatAddr).join(', ')}`)
            if (data.cc?.length) headers.push(`Cc: ${data.cc.map(formatAddr).join(', ')}`)
            if (data.bcc?.length) headers.push(`Bcc: ${data.bcc.map(formatAddr).join(', ')}`)
            headers.push(`Subject: ${encodeMimeWord(sanitizeHeaderValue(data.subject))}`)
            if (data.inReplyTo) headers.push(`In-Reply-To: ${sanitizeHeaderValue(data.inReplyTo)}`)
            if (data.references) headers.push(`References: ${sanitizeHeaderValue(data.references)}`)
            headers.push('MIME-Version: 1.0')

            const html = data.bodyHtml
            const text = data.bodyText ?? (html ? htmlToPlainText(html) : undefined)

            const buildContentEntity = () => {
                if (html && text !== undefined) {
                    const altBoundary = `----=_Alt_${Date.now()}_${Math.random().toString(36).slice(2)}`
                    return {
                        mimeType: 'multipart/alternative',
                        lines: [
                            `Content-Type: multipart/alternative; boundary="${altBoundary}"`,
                            '',
                            `--${altBoundary}`,
                            'Content-Type: text/plain; charset=utf-8',
                            '',
                            text,
                            `--${altBoundary}`,
                            'Content-Type: text/html; charset=utf-8',
                            '',
                            html,
                            `--${altBoundary}--`,
                        ],
                    }
                }
                if (html) return { mimeType: 'text/html', lines: ['Content-Type: text/html; charset=utf-8', '', html] }
                if (text !== undefined) return { mimeType: 'text/plain', lines: ['Content-Type: text/plain; charset=utf-8', '', text] }
                return { mimeType: 'text/html', lines: ['Content-Type: text/html; charset=utf-8', '', ''] }
            }

            const buildAttachmentPart = (att: ComposeAttachment) => {
                const safeMime = sanitizeHeaderValue(att.mimeType)
                const safeName = sanitizeQuotedFilename(sanitizeHeaderValue(att.filename))
                const contentIdHeaders = att.contentId ? [`Content-ID: <${sanitizeHeaderValue(att.contentId).replace(/[<>]/g, '')}>`] : []
                return [
                    `Content-Type: ${safeMime}; name="${safeName}"`,
                    'Content-Transfer-Encoding: base64',
                    ...contentIdHeaders,
                    `Content-Disposition: ${att.contentId ? 'inline' : 'attachment'}; filename="${safeName}"`,
                    '',
                    att.content.toString('base64'),
                ]
            }

            const wrapMultipart = (subtype: 'mixed' | 'related', firstPart: string[], attachments: ComposeAttachment[], rootMimeType?: string) => {
                const boundary = `----=_${subtype}_${Date.now()}_${Math.random().toString(36).slice(2)}`
                const typeParameter = rootMimeType ? `; type="${rootMimeType}"` : ''
                return [
                    `Content-Type: multipart/${subtype}; boundary="${boundary}"${typeParameter}`,
                    '',
                    `--${boundary}`,
                    ...firstPart,
                    ...attachments.flatMap((att) => [`--${boundary}`, ...buildAttachmentPart(att)]),
                    `--${boundary}--`,
                ]
            }

            const inlineAttachments = (data.attachments ?? []).filter((att) => att.contentId)
            const fileAttachments = (data.attachments ?? []).filter((att) => !att.contentId)
            const contentEntity = buildContentEntity()
            const relatedEntity =
                inlineAttachments.length > 0
                    ? wrapMultipart('related', contentEntity.lines, inlineAttachments, contentEntity.mimeType)
                    : contentEntity.lines
            const entity = fileAttachments.length > 0 ? wrapMultipart('mixed', relatedEntity, fileAttachments) : relatedEntity

            const raw = Buffer.from([...headers, ...entity].join('\r\n')).toString('base64url')

            const res = await gmailFetch('/messages/send', {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify(data.threadId ? { raw, threadId: data.threadId } : { raw }),
            })
            const result = (await res.json()) as { id: string }
            return { messageId: result.id }
        },
    }
}
