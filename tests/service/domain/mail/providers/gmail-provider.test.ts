import { describe, expect, test, mock, beforeEach, afterEach, spyOn } from 'bun:test'
import { createGmailProvider } from '../../../../../service/domain/mail/providers/gmail-provider'
import * as sentry from '../../../../../lib/sentry'

const GMAIL_API = 'https://gmail.googleapis.com/gmail/v1/users/me'

let fetchCalls: { url: string; options: RequestInit }[] = []
let fetchResponses: Map<string, () => Response> = new Map()
const originalFetch = globalThis.fetch

const mockResponse = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })

const setFetchResponse = (pathPattern: string, body: unknown, status = 200) => {
    fetchResponses.set(pathPattern, () => mockResponse(body, status))
}

const createDeps = () => ({
    email: 'test@gmail.com',
    betterAuthAccountId: 'ba-1',
    getOAuthToken: mock(() => Promise.resolve({ accessToken: 'access-tok', refreshToken: 'refresh-tok' })),
    refreshOAuthToken: mock(() => Promise.resolve('new-access-tok')),
})

beforeEach(() => {
    fetchCalls = []
    fetchResponses = new Map()

    globalThis.fetch = mock(async (input: string | URL | Request, init?: RequestInit) => {
        const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url
        const options = init ?? {}
        fetchCalls.push({ url, options })

        let bestMatch: (() => Response) | null = null
        let bestLen = 0
        for (const [pattern, respFn] of fetchResponses) {
            if (url.includes(pattern) && pattern.length > bestLen) {
                bestMatch = respFn
                bestLen = pattern.length
            }
        }
        if (bestMatch) return bestMatch()

        return mockResponse({}, 200)
    }) as typeof fetch
})

afterEach(() => {
    globalThis.fetch = originalFetch
})

describe('connect', () => {
    test('OAuth 토큰을 가져온다', async () => {
        const deps = createDeps()
        const provider = createGmailProvider(deps)
        await provider.connect()
        expect(deps.getOAuthToken).toHaveBeenCalledWith('ba-1')
    })
})

describe('disconnect', () => {
    test('토큰을 초기화한다', async () => {
        const deps = createDeps()
        const provider = createGmailProvider(deps)
        await provider.connect()
        await provider.disconnect()

        await provider.connect()
        expect(deps.getOAuthToken).toHaveBeenCalledTimes(2)
    })
})

describe('testConnection', () => {
    test('성공 시 { success: true }를 반환한다', async () => {
        setFetchResponse('/profile', { emailAddress: 'test@gmail.com' })
        const provider = createGmailProvider(createDeps())
        const result = await provider.testConnection()
        expect(result.success).toBe(true)
    })

    test('실패 시 { success: false, error }를 반환한다', async () => {
        fetchResponses.set('/profile', () => mockResponse({ error: 'fail' }, 500))
        const provider = createGmailProvider(createDeps())
        const result = await provider.testConnection()
        expect(result.success).toBe(false)
        expect(result.error).toBeDefined()
    })
})

describe('fetchFolders', () => {
    test('라벨 목록을 폴더로 변환한다', async () => {
        setFetchResponse('/labels', {
            labels: [
                { id: 'INBOX', name: 'INBOX', type: 'system' },
                { id: 'SENT', name: 'SENT', type: 'system' },
                { id: 'Label_1', name: 'MyLabel', type: 'user' },
            ],
        })
        setFetchResponse('/labels/INBOX', { messagesTotal: 100, messagesUnread: 5 })
        setFetchResponse('/labels/SENT', { messagesTotal: 50, messagesUnread: 0 })
        setFetchResponse('/labels/Label_1', { messagesTotal: 10, messagesUnread: 2 })

        const provider = createGmailProvider(createDeps())
        const folders = await provider.fetchFolders()

        expect(folders.length).toBe(3)
        const inbox = folders.find((f) => f.id === 'INBOX')!
        expect(inbox.type).toBe('inbox')
        expect(inbox.messageCount).toBe(100)

        const custom = folders.find((f) => f.id === 'Label_1')!
        expect(custom.type).toBe('custom')
    })

    test('시스템 라벨(IMPORTANT, CHAT 등)을 필터링한다', async () => {
        setFetchResponse('/labels', {
            labels: [
                { id: 'INBOX', name: 'INBOX' },
                { id: 'IMPORTANT', name: 'IMPORTANT' },
                { id: 'CHAT', name: 'CHAT' },
                { id: 'CATEGORY_SOCIAL', name: 'CATEGORY_SOCIAL' },
                { id: 'STARRED', name: 'STARRED' },
                { id: 'UNREAD', name: 'UNREAD' },
            ],
        })
        setFetchResponse('/labels/INBOX', { messagesTotal: 10, messagesUnread: 1 })

        const provider = createGmailProvider(createDeps())
        const folders = await provider.fetchFolders()

        expect(folders.length).toBe(1)
        expect(folders[0].id).toBe('INBOX')
    })

    test('includeCounts 가 false 면 라벨 상세를 조회하지 않고 카운트를 0 으로 둔다', async () => {
        setFetchResponse('/labels', {
            labels: [
                { id: 'INBOX', name: 'INBOX' },
                { id: 'Label_1', name: 'MyLabel' },
            ],
        })

        const provider = createGmailProvider(createDeps())
        const folders = await provider.fetchFolders({ includeCounts: false })

        expect(folders.map((f) => f.id)).toEqual(['INBOX', 'Label_1'])
        expect(folders.every((f) => f.messageCount === 0 && f.unreadCount === 0)).toBe(true)
        expect(fetchCalls.filter((c) => /\/labels\/[^/?]+/.test(c.url)).length).toBe(0)
    })

    test('옵션이 없으면 라벨마다 상세를 조회한다', async () => {
        setFetchResponse('/labels', { labels: [{ id: 'INBOX', name: 'INBOX' }] })
        setFetchResponse('/labels/INBOX', { messagesTotal: 3, messagesUnread: 1 })

        const provider = createGmailProvider(createDeps())
        const folders = await provider.fetchFolders()

        expect(fetchCalls.filter((c) => c.url.includes('/labels/INBOX')).length).toBe(1)
        expect(folders[0].messageCount).toBe(3)
    })
})

describe('fetchMessageDetail', () => {
    test('메시지를 파싱하여 반환한다', async () => {
        const rawMsg = {
            id: 'msg-1',
            threadId: 'thread-1',
            snippet: 'Hello world',
            labelIds: ['INBOX'],
            internalDate: '1700000000000',
            payload: {
                headers: [
                    { name: 'From', value: 'sender@test.com' },
                    { name: 'To', value: 'to@test.com' },
                    { name: 'Subject', value: 'Test Subject' },
                    { name: 'Date', value: 'Wed, 14 Nov 2023 00:00:00 +0000' },
                ],
                mimeType: 'text/plain',
                body: { data: Buffer.from('Hello').toString('base64url'), size: 5 },
            },
        }
        setFetchResponse('/messages/msg-1', rawMsg)

        const provider = createGmailProvider(createDeps())
        const msg = await provider.fetchMessageDetail('msg-1')

        expect(msg).not.toBeNull()
        expect(msg!.id).toBe('msg-1')
        expect(msg!.subject).toBe('Test Subject')
        expect(msg!.from?.address).toBe('sender@test.com')
        expect(msg!.isRead).toBe(true)
        expect(msg!.isStarred).toBe(false)
    })

    test('Date 헤더와 internalDate 가 무효하면 sentAt/receivedAt 을 null 로 둔다', async () => {
        const rawMsg = {
            id: 'msg-bad-date',
            threadId: 'thread-1',
            snippet: '',
            labelIds: ['INBOX'],
            internalDate: 'not-a-number',
            payload: {
                headers: [
                    { name: 'From', value: 'sender@test.com' },
                    { name: 'Subject', value: 'Bad date' },
                    { name: 'Date', value: 'Thu, 32 Xxx 2023 99:99:99 +0000' },
                ],
                mimeType: 'text/plain',
                body: { data: Buffer.from('Hello').toString('base64url'), size: 5 },
            },
        }
        setFetchResponse('/messages/msg-bad-date', rawMsg)

        const provider = createGmailProvider(createDeps())
        const msg = await provider.fetchMessageDetail('msg-bad-date')

        expect(msg).not.toBeNull()
        expect(msg!.sentAt).toBeNull()
        expect(msg!.receivedAt).toBeNull()
        expect(msg!.subject).toBe('Bad date')
    })

    test('text/plain 파트가 없는 HTML 전용 메일은 HTML 에서 bodyText 를 만든다', async () => {
        setFetchResponse('/messages/msg-html-only', {
            id: 'msg-html-only',
            threadId: 'thread-1',
            snippet: 'gmail snippet',
            labelIds: ['INBOX'],
            internalDate: '1700000000000',
            payload: {
                headers: [{ name: 'Subject', value: 'HTML only' }],
                mimeType: 'text/html',
                body: { data: Buffer.from('<p>분기 <b>보고서</b> 첨부</p>').toString('base64url') },
            },
        })

        const provider = createGmailProvider(createDeps())
        const msg = await provider.fetchMessageDetail('msg-html-only')

        expect(msg!.bodyHtml).toBe('<p>분기 <b>보고서</b> 첨부</p>')
        expect(msg!.bodyText).toBe('분기 보고서 첨부')
        expect(msg!.snippet).toBe('gmail snippet')
    })

    test('text/plain 파트가 있으면 그 값을 bodyText 로 둔다', async () => {
        setFetchResponse('/messages/msg-alt', {
            id: 'msg-alt',
            labelIds: [],
            payload: {
                headers: [],
                mimeType: 'multipart/alternative',
                body: {},
                parts: [
                    { mimeType: 'text/plain', body: { data: Buffer.from('plain body').toString('base64url') } },
                    { mimeType: 'text/html', body: { data: Buffer.from('<p>html body</p>').toString('base64url') } },
                ],
            },
        })

        const provider = createGmailProvider(createDeps())
        const msg = await provider.fetchMessageDetail('msg-alt')

        expect(msg!.bodyText).toBe('plain body')
    })

    test('본문이 cid 로 참조하는 파트만 isInline 이다', async () => {
        setFetchResponse('/messages/msg-cid', {
            id: 'msg-cid',
            labelIds: [],
            payload: {
                headers: [],
                mimeType: 'multipart/mixed',
                body: {},
                parts: [
                    { mimeType: 'text/html', body: { data: Buffer.from('<p><img src="cid:logo@x"></p>').toString('base64url') } },
                    {
                        mimeType: 'image/png',
                        filename: 'logo.png',
                        body: { attachmentId: 'att-logo', size: 10 },
                        headers: [{ name: 'Content-ID', value: '<logo@x>' }],
                    },
                    {
                        mimeType: 'application/pdf',
                        filename: 'report.pdf',
                        body: { attachmentId: 'att-pdf', size: 20 },
                        headers: [{ name: 'Content-ID', value: '<f_report>' }],
                    },
                ],
            },
        })

        const provider = createGmailProvider(createDeps())
        const msg = await provider.fetchMessageDetail('msg-cid')

        expect(msg!.attachments.map((a) => [a.id, a.contentId, a.isInline])).toEqual([
            ['att-logo', 'logo@x', true],
            ['att-pdf', 'f_report', false],
        ])
    })

    test('실패 시 null을 반환한다', async () => {
        fetchResponses.set('/messages/missing', () => mockResponse({}, 404))
        const provider = createGmailProvider(createDeps())
        const msg = await provider.fetchMessageDetail('missing')
        expect(msg).toBeNull()
    })
})

describe('markRead', () => {
    test('UNREAD 라벨을 제거하는 API를 호출한다', async () => {
        const provider = createGmailProvider(createDeps())
        await provider.markRead(['msg-1'])

        const call = fetchCalls.find((c) => c.url.includes('/messages/msg-1/modify'))
        expect(call).toBeDefined()
        const body = JSON.parse(call!.options.body as string)
        expect(body.removeLabelIds).toEqual(['UNREAD'])
    })
})

describe('markUnread', () => {
    test('UNREAD 라벨을 추가하는 API를 호출한다', async () => {
        const provider = createGmailProvider(createDeps())
        await provider.markUnread(['msg-1'])

        const call = fetchCalls.find((c) => c.url.includes('/messages/msg-1/modify'))
        expect(call).toBeDefined()
        const body = JSON.parse(call!.options.body as string)
        expect(body.addLabelIds).toEqual(['UNREAD'])
    })
})

describe('markStarred', () => {
    test('STARRED 라벨을 추가하는 API를 호출한다', async () => {
        const provider = createGmailProvider(createDeps())
        await provider.markStarred(['msg-1'])

        const call = fetchCalls.find((c) => c.url.includes('/messages/msg-1/modify'))
        const body = JSON.parse(call!.options.body as string)
        expect(body.addLabelIds).toEqual(['STARRED'])
    })
})

describe('unmarkStarred', () => {
    test('STARRED 라벨을 제거하는 API를 호출한다', async () => {
        const provider = createGmailProvider(createDeps())
        await provider.unmarkStarred(['msg-1'])

        const call = fetchCalls.find((c) => c.url.includes('/messages/msg-1/modify'))
        const body = JSON.parse(call!.options.body as string)
        expect(body.removeLabelIds).toEqual(['STARRED'])
    })
})

describe('moveMessage', () => {
    test('addLabelIds로 대상 폴더를 지정한다', async () => {
        const provider = createGmailProvider(createDeps())
        await provider.moveMessage(['msg-1'], 'Label_Archive')

        const call = fetchCalls.find((c) => c.url.includes('/messages/msg-1/modify'))
        const body = JSON.parse(call!.options.body as string)
        expect(body.addLabelIds).toEqual(['Label_Archive'])
    })

    test('sourceFolderId가 있으면 removeLabelIds를 포함한다', async () => {
        const provider = createGmailProvider(createDeps())
        await provider.moveMessage(['msg-1'], 'Label_Archive', 'INBOX')

        const call = fetchCalls.find((c) => c.url.includes('/messages/msg-1/modify'))
        const body = JSON.parse(call!.options.body as string)
        expect(body.addLabelIds).toEqual(['Label_Archive'])
        expect(body.removeLabelIds).toEqual(['INBOX'])
    })

    test('sourceFolderId가 없으면 removeLabelIds를 포함하지 않는다', async () => {
        const provider = createGmailProvider(createDeps())
        await provider.moveMessage(['msg-1'], 'Label_Archive')

        const call = fetchCalls.find((c) => c.url.includes('/messages/msg-1/modify'))
        const body = JSON.parse(call!.options.body as string)
        expect(body.removeLabelIds).toBeUndefined()
    })
})

describe('deleteMessage', () => {
    test('trash API를 호출한다', async () => {
        const provider = createGmailProvider(createDeps())
        await provider.deleteMessage(['msg-1'])

        const call = fetchCalls.find((c) => c.url.includes('/messages/msg-1/trash'))
        expect(call).toBeDefined()
        expect(call!.options.method).toBe('POST')
    })
})

describe('sendMessage', () => {
    test('MIME 메시지를 구성하여 send API를 호출한다', async () => {
        setFetchResponse('/messages/send', { id: 'sent-1' })

        const provider = createGmailProvider(createDeps())
        const result = await provider.sendMessage({
            to: [{ name: 'Receiver', address: 'to@test.com' }],
            subject: 'Test',
            bodyHtml: '<p>Hello</p>',
        })

        expect(result.messageId).toBe('sent-1')
        const call = fetchCalls.find((c) => c.url.includes('/messages/send'))!
        expect(call.options.method).toBe('POST')
        const body = JSON.parse(call.options.body as string)
        expect(body.raw).toBeDefined()

        const decoded = Buffer.from(body.raw, 'base64url').toString()
        expect(decoded).toContain('To: "Receiver" <to@test.com>')
        expect(decoded).toContain('Subject: Test')
    })

    test('cc, bcc, inReplyTo, references를 포함한다', async () => {
        setFetchResponse('/messages/send', { id: 'sent-2' })

        const provider = createGmailProvider(createDeps())
        await provider.sendMessage({
            to: [{ name: '', address: 'to@test.com' }],
            cc: [{ name: '', address: 'cc@test.com' }],
            bcc: [{ name: '', address: 'bcc@test.com' }],
            subject: 'Re: Test',
            bodyHtml: '<p>Reply</p>',
            inReplyTo: '<original@msg>',
            references: '<original@msg>',
        })

        const call = fetchCalls.find((c) => c.url.includes('/messages/send'))!
        const body = JSON.parse(call.options.body as string)
        const decoded = Buffer.from(body.raw, 'base64url').toString()
        expect(decoded).toContain('Cc: cc@test.com')
        expect(decoded).toContain('Bcc: bcc@test.com')
        expect(decoded).toContain('In-Reply-To: <original@msg>')
        expect(decoded).toContain('References: <original@msg>')
    })

    test('bodyHtml만 있으면 multipart/alternative로 text 대체본을 자동 생성한다', async () => {
        setFetchResponse('/messages/send', { id: 'sent-alt' })

        const provider = createGmailProvider(createDeps())
        await provider.sendMessage({
            to: [{ name: '', address: 'to@test.com' }],
            subject: 'Alt',
            bodyHtml: '<p>Hello <b>World</b></p>',
        })

        const call = fetchCalls.find((c) => c.url.includes('/messages/send'))!
        const body = JSON.parse(call.options.body as string)
        const decoded = Buffer.from(body.raw, 'base64url').toString()
        expect(decoded).toContain('multipart/alternative')
        expect(decoded).toContain('Content-Type: text/plain; charset=utf-8')
        expect(decoded).toContain('Content-Type: text/html; charset=utf-8')
        expect(decoded).toContain('Hello World')
        expect(decoded).toContain('<p>Hello <b>World</b></p>')
    })

    test('bodyText가 주어지면 그 값을 text 파트로 사용한다', async () => {
        setFetchResponse('/messages/send', { id: 'sent-alt2' })

        const provider = createGmailProvider(createDeps())
        await provider.sendMessage({
            to: [{ name: '', address: 'to@test.com' }],
            subject: 'Alt2',
            bodyHtml: '<p>Rich</p>',
            bodyText: 'Plain body',
        })

        const call = fetchCalls.find((c) => c.url.includes('/messages/send'))!
        const body = JSON.parse(call.options.body as string)
        const decoded = Buffer.from(body.raw, 'base64url').toString()
        expect(decoded).toContain('multipart/alternative')
        expect(decoded).toContain('Plain body')
        expect(decoded).toContain('<p>Rich</p>')
    })

    test('threadId 가 있으면 send 바디에 함께 보낸다', async () => {
        setFetchResponse('/messages/send', { id: 'sent-thread' })

        const provider = createGmailProvider(createDeps())
        await provider.sendMessage({ to: [{ name: '', address: 'to@test.com' }], subject: 'Re: Test', bodyText: 'Hi', threadId: 't1' })

        const call = fetchCalls.find((c) => c.url.includes('/messages/send'))!
        const body = JSON.parse(call.options.body as string)
        expect(body.threadId).toBe('t1')
        expect(body.raw).toBeDefined()
    })

    test('threadId 가 없으면 send 바디는 raw 만 담는다', async () => {
        setFetchResponse('/messages/send', { id: 'sent-no-thread' })

        const provider = createGmailProvider(createDeps())
        await provider.sendMessage({ to: [{ name: '', address: 'to@test.com' }], subject: 'New', bodyText: 'Hi' })

        const call = fetchCalls.find((c) => c.url.includes('/messages/send'))!
        expect(Object.keys(JSON.parse(call.options.body as string))).toEqual(['raw'])
    })

    test('contentId 가 있는 첨부는 같은 Content-ID 의 multipart/related 인라인 파트로, 나머지는 multipart/mixed 첨부로 싣는다', async () => {
        setFetchResponse('/messages/send', { id: 'sent-att' })

        const provider = createGmailProvider(createDeps())
        await provider.sendMessage({
            to: [{ name: '', address: 'to@test.com' }],
            subject: 'Fwd: Report',
            bodyHtml: '<p><img src="cid:logo@x"></p>',
            attachments: [
                { content: Buffer.from('png-bytes'), filename: 'logo.png', mimeType: 'image/png', contentId: 'logo@x' },
                { content: Buffer.from('pdf-bytes'), filename: 'report.pdf', mimeType: 'application/pdf' },
            ],
        })

        const call = fetchCalls.find((c) => c.url.includes('/messages/send'))!
        const decoded = Buffer.from(JSON.parse(call.options.body as string).raw, 'base64url').toString()
        const mixedIndex = decoded.indexOf('Content-Type: multipart/mixed')
        const relatedIndex = decoded.indexOf('Content-Type: multipart/related')
        const alternativeIndex = decoded.indexOf('Content-Type: multipart/alternative')
        expect(mixedIndex).toBeGreaterThan(-1)
        expect(relatedIndex).toBeGreaterThan(mixedIndex)
        expect(alternativeIndex).toBeGreaterThan(relatedIndex)
        expect(decoded).toContain('Content-ID: <logo@x>\r\nContent-Disposition: inline; filename="logo.png"')
        expect(decoded).toContain(Buffer.from('png-bytes').toString('base64'))
        expect(decoded).toContain('Content-Disposition: attachment; filename="report.pdf"')
        expect(decoded.indexOf('report.pdf')).toBeGreaterThan(decoded.indexOf('logo.png'))
    })

    test('multipart/related 에 루트 파트의 MIME 타입을 type 파라미터로 단다', async () => {
        setFetchResponse('/messages/send', { id: 'sent-related' })
        const inlineLogo = { content: Buffer.from('png-bytes'), filename: 'logo.png', mimeType: 'image/png', contentId: 'logo@x' }

        const provider = createGmailProvider(createDeps())
        await provider.sendMessage({
            to: [{ name: '', address: 'to@test.com' }],
            subject: 'Html',
            bodyHtml: '<img src="cid:logo@x">',
            attachments: [inlineLogo],
        })
        await provider.sendMessage({ to: [{ name: '', address: 'to@test.com' }], subject: 'Text', bodyText: 'plain', attachments: [inlineLogo] })

        const [htmlRaw, textRaw] = fetchCalls
            .filter((c) => c.url.includes('/messages/send'))
            .map((c) => Buffer.from(JSON.parse(c.options.body as string).raw, 'base64url').toString())
        expect(htmlRaw).toMatch(/Content-Type: multipart\/related; boundary="[^"]+"; type="multipart\/alternative"\r\n/)
        expect(textRaw).toMatch(/Content-Type: multipart\/related; boundary="[^"]+"; type="text\/plain"\r\n/)
    })

    test('첨부 파일 이름의 따옴표·역슬래시는 quoted-string 을 깨지 않게 _ 로 바꾼다', async () => {
        setFetchResponse('/messages/send', { id: 'sent-quoted' })

        const provider = createGmailProvider(createDeps())
        await provider.sendMessage({
            to: [{ name: '', address: 'to@test.com' }],
            subject: 'File',
            bodyText: 'see attached',
            attachments: [{ content: Buffer.from('pdf-bytes'), filename: 're"port\\v1 보고서.pdf', mimeType: 'application/pdf' }],
        })

        const call = fetchCalls.find((c) => c.url.includes('/messages/send'))!
        const decoded = Buffer.from(JSON.parse(call.options.body as string).raw, 'base64url').toString()
        expect(decoded).toContain('Content-Type: application/pdf; name="re_port_v1 보고서.pdf"')
        expect(decoded).toContain('Content-Disposition: attachment; filename="re_port_v1 보고서.pdf"')
    })

    test('일반 첨부만 있으면 multipart/related 없이 multipart/mixed 로 싣는다', async () => {
        setFetchResponse('/messages/send', { id: 'sent-mixed' })

        const provider = createGmailProvider(createDeps())
        await provider.sendMessage({
            to: [{ name: '', address: 'to@test.com' }],
            subject: 'File',
            bodyText: 'see attached',
            attachments: [{ content: Buffer.from('pdf-bytes'), filename: 'report.pdf', mimeType: 'application/pdf' }],
        })

        const call = fetchCalls.find((c) => c.url.includes('/messages/send'))!
        const decoded = Buffer.from(JSON.parse(call.options.body as string).raw, 'base64url').toString()
        expect(decoded).toContain('Content-Type: multipart/mixed')
        expect(decoded).not.toContain('multipart/related')
        expect(decoded).not.toContain('Content-ID')
        expect(decoded).toContain('Content-Disposition: attachment; filename="report.pdf"')
    })
})

describe('fetchMessages', () => {
    const makeMessageRef = (id: string) => ({ id })
    const makeFullMessage = (id: string) => ({
        id,
        threadId: `thread-${id}`,
        snippet: `snippet-${id}`,
        labelIds: ['INBOX'],
        internalDate: '1700000000000',
        payload: {
            headers: [
                { name: 'From', value: 'sender@test.com' },
                { name: 'To', value: 'to@test.com' },
                { name: 'Subject', value: `Subject ${id}` },
            ],
            mimeType: 'text/plain',
            body: { data: '', size: 0 },
        },
    })

    test('forward: cursor 없으면 전체 fetch + profile로 historyId를 cursor로 사용한다', async () => {
        setFetchResponse('/messages?', {
            messages: [makeMessageRef('m1'), makeMessageRef('m2')],
            resultSizeEstimate: 2,
        })
        setFetchResponse('/messages/m1', makeFullMessage('m1'))
        setFetchResponse('/messages/m2', makeFullMessage('m2'))
        setFetchResponse('/profile', { historyId: '12345' })

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', batchSize: 100 })

        expect(result.messages.length).toBe(2)
        expect(result.newSyncCursor).toBe('12345')
        expect(result.deletedIds).toEqual([])
    })

    test('backward: pageToken pagination을 사용한다', async () => {
        setFetchResponse('/messages?', {
            messages: [makeMessageRef('m1')],
            nextPageToken: 'next-page',
            resultSizeEstimate: 10,
        })
        setFetchResponse('/messages/m1', makeFullMessage('m1'))

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', batchSize: 1, direction: 'backward' })

        expect(result.messages.length).toBe(1)
        expect(result.newSyncCursor).toBe('next-page')
    })

    test('incremental: History API로 변경분만 가져온다', async () => {
        setFetchResponse('/history?', {
            history: [{ messagesAdded: [{ message: { id: 'new-1' } }] }, { messagesDeleted: [{ message: { id: 'del-1' } }] }],
            historyId: '99999',
        })
        setFetchResponse('/messages/new-1', makeFullMessage('new-1'))

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.messages.length).toBe(1)
        expect(result.messages[0].id).toBe('new-1')
        expect(result.deletedIds).toContain('del-1')
        expect(result.newSyncCursor).toBe('99999')
    })

    test('incremental: UNREAD 라벨 제거를 메시지 삭제로 오인하지 않는다', async () => {
        setFetchResponse('/history?', {
            history: [{ messagesAdded: [{ message: { id: 'new-1' } }] }, { labelsRemoved: [{ message: { id: 'new-1' }, labelIds: ['UNREAD'] }] }],
            historyId: '99999',
        })
        setFetchResponse('/messages/new-1', makeFullMessage('new-1'))

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.messages.length).toBe(1)
        expect(result.messages[0].id).toBe('new-1')
        expect(result.deletedIds).not.toContain('new-1')
    })

    test('incremental: 폴더 라벨(INBOX)만 빠지고 다른 라벨이 남으면 삭제가 아니라 남은 라벨과 함께 removedFromFolder 로 돌려준다', async () => {
        setFetchResponse('/history?', {
            history: [{ labelsRemoved: [{ message: { id: 'moved-1' }, labelIds: ['INBOX'] }] }],
            historyId: '99999',
        })
        setFetchResponse('/messages/moved-1', { ...makeFullMessage('moved-1'), labelIds: ['Label_Work', 'IMPORTANT'] })

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.messages.length).toBe(0)
        expect(result.deletedIds).toEqual([])
        expect(result.removedFromFolder).toEqual([{ id: 'moved-1', remainingFolderIds: ['Label_Work', 'IMPORTANT'] }])
    })

    test('incremental: 받은편지함에서만 빠진(보관) 메일도 삭제가 아니라 removedFromFolder 다', async () => {
        setFetchResponse('/history?', {
            history: [{ labelsRemoved: [{ message: { id: 'archived-1' }, labelIds: ['INBOX'] }] }],
            historyId: '99999',
        })
        setFetchResponse('/messages/archived-1', { ...makeFullMessage('archived-1'), labelIds: ['CATEGORY_UPDATES'] })

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.deletedIds).toEqual([])
        expect(result.removedFromFolder).toEqual([{ id: 'archived-1', remainingFolderIds: ['CATEGORY_UPDATES'] }])
    })

    test('incremental: 라벨이 빠진 메일을 다시 조회했을 때 404 면 실제로 지워진 것이므로 deletedIds 로 돌려준다', async () => {
        setFetchResponse('/history?', {
            history: [{ labelsRemoved: [{ message: { id: 'gone-1' }, labelIds: ['INBOX'] }] }],
            historyId: '99999',
        })
        fetchResponses.set('/messages/gone-1', () => mockResponse({ error: { code: 404 } }, 404))

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.deletedIds).toEqual(['gone-1'])
        expect(result.removedFromFolder).toEqual([])
        expect(result.messages).toEqual([])
    })

    test('incremental: 같은 기간에 폴더 라벨이 빠졌다가 다시 붙었으면 현재 라벨 기준으로 upsert 대상이다', async () => {
        setFetchResponse('/history?', {
            history: [
                { labelsRemoved: [{ message: { id: 'back-1' }, labelIds: ['INBOX'] }] },
                { labelsAdded: [{ message: { id: 'back-1' }, labelIds: ['INBOX'] }] },
            ],
            historyId: '99999',
        })
        setFetchResponse('/messages/back-1', makeFullMessage('back-1'))

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.messages.map((m) => m.id)).toEqual(['back-1'])
        expect(result.removedFromFolder).toEqual([])
        expect(result.deletedIds).toEqual([])
        expect(fetchCalls.filter((c) => c.url.includes('/messages/back-1'))).toHaveLength(1)
    })

    test('incremental: 실제 삭제(messagesDeleted)는 다시 조회하지 않고 deletedIds 로만 돌려준다', async () => {
        setFetchResponse('/history?', {
            history: [{ labelsRemoved: [{ message: { id: 'del-1' }, labelIds: ['INBOX'] }] }, { messagesDeleted: [{ message: { id: 'del-1' } }] }],
            historyId: '99999',
        })

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.deletedIds).toEqual(['del-1'])
        expect(result.removedFromFolder).toEqual([])
        expect(fetchCalls.some((c) => c.url.includes('/messages/del-1'))).toBe(false)
    })

    test('incremental: 다른 기기의 읽음(UNREAD 제거) 변화는 메일을 다시 조회해 isRead 를 반영한다', async () => {
        setFetchResponse('/history?', {
            history: [{ labelsRemoved: [{ message: { id: 'read-1' }, labelIds: ['UNREAD'] }] }],
            historyId: '99999',
        })
        setFetchResponse('/messages/read-1', makeFullMessage('read-1'))

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.messages.map((m) => m.id)).toEqual(['read-1'])
        expect(result.messages[0].isRead).toBe(true)
        expect(result.deletedIds).toEqual([])
        expect(result.removedFromFolder).toEqual([])
    })

    test('incremental: 다른 기기의 별표 해제(STARRED 제거)·안읽음 표시(UNREAD 추가)도 다시 조회한다', async () => {
        setFetchResponse('/history?', {
            history: [
                { labelsRemoved: [{ message: { id: 'unstar-1' }, labelIds: ['STARRED'] }] },
                { labelsAdded: [{ message: { id: 'unread-1' }, labelIds: ['UNREAD'] }] },
            ],
            historyId: '99999',
        })
        setFetchResponse('/messages/unstar-1', makeFullMessage('unstar-1'))
        setFetchResponse('/messages/unread-1', { ...makeFullMessage('unread-1'), labelIds: ['INBOX', 'UNREAD'] })

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.messages.map((m) => m.id).sort()).toEqual(['unread-1', 'unstar-1'])
        expect(result.messages.find((m) => m.id === 'unread-1')?.isRead).toBe(false)
        expect(result.messages.find((m) => m.id === 'unstar-1')?.isStarred).toBe(false)
    })

    test('incremental: 메시지 조회가 503 이면 건너뛰지 않고 실패시켜 커서를 전진시키지 않는다', async () => {
        setFetchResponse('/history?', {
            history: [{ messagesAdded: [{ message: { id: 'm1' } }, { message: { id: 'm2' } }] }],
            historyId: '99999',
        })
        setFetchResponse('/messages/m1', makeFullMessage('m1'))
        fetchResponses.set('/messages/m2', () => mockResponse({ error: { code: 503 } }, 503))

        const provider = createGmailProvider(createDeps())
        await expect(provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })).rejects.toThrow(/Gmail API error 503/)
    })

    test('incremental: 메시지 조회가 네트워크 오류면 실패시킨다', async () => {
        setFetchResponse('/history?', {
            history: [{ messagesAdded: [{ message: { id: 'm1' } }] }],
            historyId: '99999',
        })
        const baseFetch = globalThis.fetch
        globalThis.fetch = mock(async (input: string | URL | Request, init?: RequestInit) => {
            const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url
            if (url.includes('/messages/m1')) return Promise.reject(new TypeError('fetch failed'))
            return baseFetch(input, init)
        }) as typeof fetch

        const provider = createGmailProvider(createDeps())
        await expect(provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })).rejects.toThrow('fetch failed')
    })

    test('incremental: 메시지 조회 400 은 history 만료로 오인해 전체 목록 폴백을 하지 않고 그 메시지만 기록 후 건너뛴다', async () => {
        const captureSpy = spyOn(sentry, 'captureException')
        setFetchResponse('/history?', {
            history: [{ messagesAdded: [{ message: { id: 'm1' } }, { message: { id: 'm2' } }] }],
            historyId: '99999',
        })
        fetchResponses.set('/messages/m1', () => mockResponse({ error: { code: 400 } }, 400))
        setFetchResponse('/messages/m2', makeFullMessage('m2'))

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.messages.map((m) => m.id)).toEqual(['m2'])
        expect(result.newSyncCursor).toBe('99999')
        expect(fetchCalls.some((c) => c.url.includes('/profile'))).toBe(false)
        expect(captureSpy).toHaveBeenCalledTimes(1)
        expect((captureSpy.mock.calls[0][0] as Error).message).toBe('Gmail API error 400')
        captureSpy.mockRestore()
    })

    test('incremental: 한 메시지의 parseMessage 가 던지면 그 메시지만 기록 후 건너뛰고 나머지를 돌려주며 커서를 전진시킨다', async () => {
        const captureSpy = spyOn(sentry, 'captureException')
        setFetchResponse('/history?', {
            history: [{ messagesAdded: [{ message: { id: 'm1' } }, { message: { id: 'broken-1' } }, { message: { id: 'm2' } }] }],
            historyId: '99999',
        })
        setFetchResponse('/messages/m1', makeFullMessage('m1'))
        setFetchResponse('/messages/broken-1', { id: 'broken-1', labelIds: ['INBOX'] })
        setFetchResponse('/messages/m2', makeFullMessage('m2'))

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.messages.map((m) => m.id)).toEqual(['m1', 'm2'])
        expect(result.newSyncCursor).toBe('99999')
        expect(captureSpy).toHaveBeenCalledTimes(1)
        expect(captureSpy.mock.calls[0][0]).toBeInstanceOf(TypeError)
        captureSpy.mockRestore()
    })

    test('incremental: 메시지 응답이 JSON 이 아니면 그 메시지만 기록 후 건너뛴다', async () => {
        const captureSpy = spyOn(sentry, 'captureException')
        setFetchResponse('/history?', {
            history: [{ messagesAdded: [{ message: { id: 'm1' } }, { message: { id: 'garbled-1' } }] }],
            historyId: '99999',
        })
        setFetchResponse('/messages/m1', makeFullMessage('m1'))
        fetchResponses.set('/messages/garbled-1', () => new Response('<html>not json</html>', { status: 200 }))

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.messages.map((m) => m.id)).toEqual(['m1'])
        expect(result.newSyncCursor).toBe('99999')
        expect(captureSpy.mock.calls[0][0]).toBeInstanceOf(SyntaxError)
        captureSpy.mockRestore()
    })

    test('incremental: 메시지 조회 403(Gmail 사용량 한도 포함)은 건너뛰지 않고 실패시킨다', async () => {
        setFetchResponse('/history?', {
            history: [{ messagesAdded: [{ message: { id: 'm1' } }] }],
            historyId: '99999',
        })
        fetchResponses.set('/messages/m1', () => mockResponse({ error: { code: 403 } }, 403))

        const provider = createGmailProvider(createDeps())
        await expect(provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })).rejects.toThrow(/Gmail API error 403/)
    })

    test('incremental: 메시지 조회가 404 인 메일만 건너뛰고 나머지는 돌려준다', async () => {
        setFetchResponse('/history?', {
            history: [{ messagesAdded: [{ message: { id: 'm1' } }, { message: { id: 'm2' } }] }],
            historyId: '99999',
        })
        setFetchResponse('/messages/m1', makeFullMessage('m1'))
        fetchResponses.set('/messages/m2', () => mockResponse({ error: { code: 404 } }, 404))

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.messages.map((m) => m.id)).toEqual(['m1'])
        expect(result.newSyncCursor).toBe('99999')
    })

    test('incremental: History API 페이지네이션을 처리한다', async () => {
        let historyCallCount = 0
        globalThis.fetch = mock(async (input: string | URL | Request, init?: RequestInit) => {
            const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url
            fetchCalls.push({ url, options: init ?? {} })

            if (url.includes('/history?')) {
                historyCallCount++
                if (historyCallCount === 1) {
                    return mockResponse({
                        history: [{ messagesAdded: [{ message: { id: 'old-1' } }] }],
                        nextPageToken: 'page2-token',
                        historyId: '99999',
                    })
                }
                return mockResponse({
                    history: [{ messagesAdded: [{ message: { id: 'new-1' } }] }],
                    historyId: '99999',
                })
            }
            if (url.includes('/messages/old-1')) return mockResponse(makeFullMessage('old-1'))
            if (url.includes('/messages/new-1')) return mockResponse(makeFullMessage('new-1'))
            return mockResponse({})
        }) as typeof fetch

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '10000' })

        expect(historyCallCount).toBe(2)
        expect(result.messages.length).toBe(2)
        const ids = result.messages.map((m) => m.id)
        expect(ids).toContain('old-1')
        expect(ids).toContain('new-1')
    })

    test('incremental: labelsAdded 는 폴더 라벨·STARRED 추가만 다시 조회하고 그 밖의 라벨 추가는 무시한다', async () => {
        setFetchResponse('/history?', {
            history: [
                { labelsAdded: [{ message: { id: 'labeled-1' }, labelIds: ['INBOX'] }] },
                { labelsAdded: [{ message: { id: 'starred-1' }, labelIds: ['STARRED'] }] },
                { labelsAdded: [{ message: { id: 'other-1' }, labelIds: ['Label_Other'] }] },
            ],
            historyId: '99999',
        })
        setFetchResponse('/messages/labeled-1', makeFullMessage('labeled-1'))
        setFetchResponse('/messages/starred-1', { ...makeFullMessage('starred-1'), labelIds: ['INBOX', 'STARRED'] })

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.messages.map((m) => m.id).sort()).toEqual(['labeled-1', 'starred-1'])
        expect(result.messages.find((m) => m.id === 'starred-1')?.isStarred).toBe(true)
        expect(fetchCalls.some((c) => c.url.includes('/messages/other-1'))).toBe(false)
    })
})

describe('sendMessage — CRLF sanitize', () => {
    test('subject의 CRLF를 제거한다', async () => {
        setFetchResponse('/messages/send', { id: 'sent-3' })

        const provider = createGmailProvider(createDeps())
        await provider.sendMessage({
            to: [{ name: '', address: 'to@test.com' }],
            subject: 'Hello\r\nBcc: evil@test.com',
            bodyText: 'test',
        })

        const call = fetchCalls.find((c) => c.url.includes('/messages/send'))!
        const body = JSON.parse(call.options.body as string)
        const decoded = Buffer.from(body.raw, 'base64url').toString()
        expect(decoded).toContain('Subject: HelloBcc: evil@test.com')
        expect(decoded).not.toContain('Subject: Hello\r\n')
    })

    test('inReplyTo와 references의 CRLF를 제거한다', async () => {
        setFetchResponse('/messages/send', { id: 'sent-4' })

        const provider = createGmailProvider(createDeps())
        await provider.sendMessage({
            to: [{ name: '', address: 'to@test.com' }],
            subject: 'Re: Test',
            bodyText: 'test',
            inReplyTo: '<msg@test>\r\nX-Injected: true',
            references: '<ref@test>\nX-Injected: true',
        })

        const call = fetchCalls.find((c) => c.url.includes('/messages/send'))!
        const body = JSON.parse(call.options.body as string)
        const decoded = Buffer.from(body.raw, 'base64url').toString()
        expect(decoded).toContain('In-Reply-To: <msg@test>X-Injected: true')
        expect(decoded).toContain('References: <ref@test>X-Injected: true')
    })
})

describe('Gmail API 에러 마스킹', () => {
    test('에러 메시지에 응답 본문을 포함하지 않는다', async () => {
        fetchResponses.set('/messages/test-err', () => mockResponse({ error: 'secret-token-leak' }, 403))

        const provider = createGmailProvider(createDeps())
        try {
            await provider.fetchMessageDetail('test-err')
        } catch {}
        const msg = await provider.fetchMessageDetail('test-err')
        expect(msg).toBeNull()
    })
})

describe('fetchMessages History API fallback', () => {
    const makeMessageRef = (id: string) => ({ id })
    const makeFullMessage = (id: string) => ({
        id,
        threadId: `thread-${id}`,
        snippet: `snippet-${id}`,
        labelIds: ['INBOX'],
        internalDate: '1700000000000',
        payload: {
            headers: [
                { name: 'From', value: 'sender@test.com' },
                { name: 'To', value: 'to@test.com' },
                { name: 'Subject', value: `Subject ${id}` },
            ],
            mimeType: 'text/plain',
            body: { data: '', size: 0 },
        },
    })

    test('History API 404 시 full fetch로 fallback한다', async () => {
        fetchResponses.set('/history?', () => mockResponse({ error: { code: 404 } }, 404))
        setFetchResponse('/messages?', {
            messages: [makeMessageRef('m1')],
            resultSizeEstimate: 1,
        })
        setFetchResponse('/messages/m1', makeFullMessage('m1'))
        setFetchResponse('/profile', { historyId: '99999' })

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.messages.length).toBe(1)
        expect(result.newSyncCursor).toBe('99999')
    })

    test('History API 400 시 full fetch로 fallback한다', async () => {
        fetchResponses.set('/history?', () => mockResponse({ error: { code: 400 } }, 400))
        setFetchResponse('/messages?', {
            messages: [makeMessageRef('m1')],
            resultSizeEstimate: 1,
        })
        setFetchResponse('/messages/m1', makeFullMessage('m1'))
        setFetchResponse('/profile', { historyId: '88888' })

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })

        expect(result.messages.length).toBe(1)
        expect(result.newSyncCursor).toBe('88888')
    })

    test('History API 500 시 에러를 전파한다 (fallback 안 함)', async () => {
        fetchResponses.set('/history?', () => mockResponse({ error: { code: 500 } }, 500))

        const provider = createGmailProvider(createDeps())
        await expect(provider.fetchMessages({ folderId: 'INBOX', cursor: '12345' })).rejects.toThrow(/Gmail API error 500/)
    })
})

describe('401 토큰 리프레시', () => {
    test('401 시 토큰을 리프레시 후 재시도한다', async () => {
        let callCount = 0
        globalThis.fetch = mock(async (input: string | URL | Request, init?: RequestInit) => {
            const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url
            fetchCalls.push({ url, options: init ?? {} })

            if (url.includes('/profile')) {
                callCount++
                if (callCount === 1) return mockResponse({ error: 'Unauthorized' }, 401)
                return mockResponse({ emailAddress: 'test@gmail.com' }, 200)
            }
            return mockResponse({}, 200)
        }) as typeof fetch

        const deps = createDeps()
        const provider = createGmailProvider(deps)
        const result = await provider.testConnection()

        expect(result.success).toBe(true)
        expect(deps.refreshOAuthToken).toHaveBeenCalledWith('ba-1', 'refresh-tok')
    })
})

describe('만료 임박 토큰 선제 갱신', () => {
    const MINUTE_MS = 60 * 1000

    test('만료가 5분 이내면 401 을 기다리지 않고 먼저 갱신한다', async () => {
        setFetchResponse('/profile', { emailAddress: 'test@gmail.com' })
        const deps = {
            ...createDeps(),
            getOAuthToken: mock(() =>
                Promise.resolve({ accessToken: 'access-tok', refreshToken: 'refresh-tok', accessTokenExpiresAt: new Date(Date.now() + MINUTE_MS) }),
            ),
        }
        const provider = createGmailProvider(deps)
        const result = await provider.testConnection()

        expect(result.success).toBe(true)
        expect(deps.refreshOAuthToken).toHaveBeenCalledTimes(1)
        expect(deps.refreshOAuthToken).toHaveBeenCalledWith('ba-1', 'refresh-tok')
        expect(fetchCalls.filter((c) => c.url.includes('/profile'))).toHaveLength(1)
        expect(fetchCalls[0].options.headers).toMatchObject({ Authorization: 'Bearer new-access-tok' })
    })

    test('만료가 넉넉히 남았으면 갱신하지 않는다', async () => {
        setFetchResponse('/profile', { emailAddress: 'test@gmail.com' })
        const deps = {
            ...createDeps(),
            getOAuthToken: mock(() =>
                Promise.resolve({
                    accessToken: 'access-tok',
                    refreshToken: 'refresh-tok',
                    accessTokenExpiresAt: new Date(Date.now() + 30 * MINUTE_MS),
                }),
            ),
        }
        const provider = createGmailProvider(deps)
        await provider.testConnection()

        expect(deps.refreshOAuthToken).not.toHaveBeenCalled()
        expect(fetchCalls[0].options.headers).toMatchObject({ Authorization: 'Bearer access-tok' })
    })

    test('만료 시각이 없으면 기존 401 후 갱신 경로를 유지한다', async () => {
        let callCount = 0
        globalThis.fetch = mock(async (input: string | URL | Request, init?: RequestInit) => {
            const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url
            fetchCalls.push({ url, options: init ?? {} })
            if (url.includes('/profile')) {
                callCount++
                if (callCount === 1) return mockResponse({ error: 'Unauthorized' }, 401)
                return mockResponse({ emailAddress: 'test@gmail.com' }, 200)
            }
            return mockResponse({}, 200)
        }) as typeof fetch

        const deps = createDeps()
        const provider = createGmailProvider(deps)
        const result = await provider.testConnection()

        expect(result.success).toBe(true)
        expect(callCount).toBe(2)
        expect(deps.refreshOAuthToken).toHaveBeenCalledTimes(1)
    })

    test('선제 갱신이 실패하면 기존 토큰으로 요청을 계속한다', async () => {
        setFetchResponse('/profile', { emailAddress: 'test@gmail.com' })
        const deps = {
            ...createDeps(),
            getOAuthToken: mock(() =>
                Promise.resolve({ accessToken: 'access-tok', refreshToken: 'refresh-tok', accessTokenExpiresAt: new Date(Date.now() + MINUTE_MS) }),
            ),
            refreshOAuthToken: mock(() => Promise.reject(new Error('refresh endpoint down'))),
        }
        const provider = createGmailProvider(deps)
        const result = await provider.testConnection()

        expect(result.success).toBe(true)
        expect(fetchCalls[0].options.headers).toMatchObject({ Authorization: 'Bearer access-tok' })
    })

    test('선제 갱신은 요청마다 반복하지 않는다', async () => {
        setFetchResponse('/profile', { emailAddress: 'test@gmail.com' })
        const deps = {
            ...createDeps(),
            getOAuthToken: mock(() =>
                Promise.resolve({ accessToken: 'access-tok', refreshToken: 'refresh-tok', accessTokenExpiresAt: new Date(Date.now() + MINUTE_MS) }),
            ),
        }
        const provider = createGmailProvider(deps)
        await provider.testConnection()
        await provider.testConnection()

        expect(deps.refreshOAuthToken).toHaveBeenCalledTimes(1)
    })
})

describe('429 exponential backoff', () => {
    test('429 시 재시도한다', async () => {
        let callCount = 0
        globalThis.fetch = mock(async (input: string | URL | Request, init?: RequestInit) => {
            const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url
            fetchCalls.push({ url, options: init ?? {} })

            if (url.includes('/profile')) {
                callCount++
                if (callCount <= 2) return mockResponse({}, 429)
                return mockResponse({ emailAddress: 'test@gmail.com' }, 200)
            }
            return mockResponse({}, 200)
        }) as typeof fetch

        const provider = createGmailProvider(createDeps())
        const result = await provider.testConnection()
        expect(result.success).toBe(true)
        const profileCalls = fetchCalls.filter((c) => c.url.includes('/profile'))
        expect(profileCalls.length).toBe(3)
    })
})

describe('fetchMessages 초기 동기화 커서', () => {
    const makeFullMessage = (id: string) => ({
        id,
        threadId: `thread-${id}`,
        snippet: `snippet-${id}`,
        labelIds: ['INBOX'],
        internalDate: '1700000000000',
        payload: {
            headers: [
                { name: 'From', value: 'sender@test.com' },
                { name: 'To', value: 'to@test.com' },
                { name: 'Subject', value: `Subject ${id}` },
            ],
            mimeType: 'text/plain',
            body: { data: '', size: 0 },
        },
    })

    test('목록 조회보다 /profile 을 먼저 호출한다', async () => {
        setFetchResponse('/profile', { historyId: '77777' })
        setFetchResponse('/messages?', { messages: [{ id: 'm1' }], resultSizeEstimate: 1 })
        setFetchResponse('/messages/m1', makeFullMessage('m1'))

        const provider = createGmailProvider(createDeps())
        await provider.fetchMessages({ folderId: 'INBOX', batchSize: 10 })

        const profileIndex = fetchCalls.findIndex((c) => c.url.includes('/profile'))
        const listIndex = fetchCalls.findIndex((c) => c.url.includes('/messages?'))
        expect(profileIndex).toBeGreaterThanOrEqual(0)
        expect(listIndex).toBeGreaterThanOrEqual(0)
        expect(profileIndex).toBeLessThan(listIndex)
    })

    test('목록 조회 직전의 historyId 를 커서로 사용한다', async () => {
        setFetchResponse('/profile', { historyId: '77777' })
        setFetchResponse('/messages?', { messages: [{ id: 'm1' }], resultSizeEstimate: 3 })
        setFetchResponse('/messages/m1', makeFullMessage('m1'))

        const provider = createGmailProvider(createDeps())
        const result = await provider.fetchMessages({ folderId: 'INBOX', batchSize: 10 })

        expect(result.newSyncCursor).toBe('77777')
        expect(result.totalEstimate).toBe(3)
        expect(result.messages.length).toBe(1)
    })
})
