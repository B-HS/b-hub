import { ACTOR_SESSION_TOKEN, SESSION_COOKIE_NAME, createSignedCookieValue } from '../../session'
import { browser } from '../state'
import { SESSION_ADDITIONS, type Scenario } from './types'

const KIM = { name: '김철수', address: 'kim@example.test' }
const GMAIL = 1
const SERVER = 2

export const mailScenario: Scenario = {
    directory: 'mail',
    origin: 'https://mail.gumyo.net',
    replacesReact: true,
    additions: [
        SESSION_ADDITIONS,
        /^(?:(?:터미널 )?(?:안 )?읽음|별표(?: 해제)?|옮기기|지우기)\.value\.(?:data\.)?(?:updatedIds|remoteFailedIds)$/,
        /^동기화\.value\.data\.isSkipped$/,
        /^동기화 상태\.value\.data\.(?:errorMessage|folderId|lastBatchAt|hasMore)$/,
        /^계정 확인(?: 실패)?\.value\.data\.(?:imap|smtp)$/,
    ],
    run: async ({ signIn, load, step }) => {
        const [accounts, folders, messages, actions, sync, drafts, send, uploads, ai, chat] = await Promise.all([
            load(
                'entities/account/queries.ts',
                'useAccounts',
                'useReorderAccounts',
                'useUpdateAccount',
                'useTestAccount',
                'useCreateAccount',
                'useDeleteAccount',
            ),
            load('entities/folder/queries.ts', 'useFolders', 'useAllAccountsFolders'),
            load(
                'entities/message/queries.ts',
                'useInfiniteMessages',
                'useMessage',
                'messageBodyQueryOptions',
                'messageDetailQueryOptions',
                'useSenderDomainMessages',
                'useSenders',
                'useThreadMessages',
                'useInfiniteSearchMessages',
            ),
            load(
                'entities/message/mutations.ts',
                'useMarkRead',
                'useMarkUnread',
                'useStar',
                'useUnstar',
                'useMarkAllRead',
                'useMoveMessages',
                'useDeleteMessages',
            ),
            load('entities/sync/queries.ts', 'useSyncStatus', 'useSyncIncremental', 'useSyncHistorical'),
            load('entities/draft/mutations.ts', 'useCreateDraft', 'useUpdateDraft', 'useDeleteDraft'),
            load('entities/send/queries.ts', 'useSendMail', 'useReplyMail', 'useForwardMail'),
            load('entities/upload/mutations.ts', 'useUploadFile', 'useDeleteUpload'),
            load(
                'entities/ai/queries.ts',
                'useAiProviders',
                'useAiModels',
                'useRefreshAiModels',
                'useCreateAiSession',
                'aiSessionMessagesQueryOptions',
                'useAiSessions',
                'useUpdateAiSession',
                'useDeleteAiSession',
            ),
            load('entities/ai/use-chat-stream.ts', 'useAiChatStream'),
        ])
        const [draftQueries, session, serverSession, tui] = await Promise.all([
            load('entities/draft/queries.ts', 'useDraftDetail'),
            load('entities/auth/use-session.ts', 'useSession'),
            load('shared/auth/session.ts', 'getServerSession'),
            load(
                'tui/lib/api.ts',
                'getSession',
                'listAccounts',
                'listFolders',
                'listMessages',
                'searchMessages',
                'getMessage',
                'markRead',
                'markUnread',
            ),
        ])
        const read = (name: string, query: () => { queryFn: (page: unknown) => unknown }, page?: number) =>
            step(name, () => query().queryFn({ pageParam: page }))
        const change = (name: string, mutation: () => { mutationFn: (input: unknown) => unknown }, input: unknown) =>
            step(name, () => mutation().mutationFn(input))

        await read('비로그인 계정', () => accounts.useAccounts())
        await step('비로그인 세션', () => session.useSession().queryFn())
        await step('비로그인 서버 세션', () => serverSession.getServerSession())

        signIn('user')
        await step('세션', () => session.useSession().queryFn())
        await step('서버 세션', () => serverSession.getServerSession())
        await read('계정', () => accounts.useAccounts())
        await read('폴더', () => folders.useFolders(GMAIL))
        await step('여러 계정 폴더', async () => {
            const { queries } = folders.useAllAccountsFolders([GMAIL, SERVER])
            return Promise.all(queries.map(({ queryFn }) => queryFn()))
        })
        await read('메일', () => messages.useInfiniteMessages({ accountId: GMAIL, limit: 2 }), 1)
        await read('메일 다음 쪽', () => messages.useInfiniteMessages({ accountId: GMAIL, limit: 2 }), 2)
        await read('안 읽은 메일', () => messages.useInfiniteMessages({ folderId: 1, isRead: false, isStarred: false }), 1)
        await read('메일 읽기', () => messages.useMessage(1))
        await read('읽음 표시 없이 보기', () => messages.messageBodyQueryOptions(2))
        await read('메일 상세 조건', () => messages.messageDetailQueryOptions(2))
        await read('없는 메일', () => messages.useMessage(999))
        await read('도메인별 메일', () => messages.useSenderDomainMessages({ accountId: GMAIL, domain: 'example.test', limit: 5, enabled: true }))
        await read('보낸 사람', () => messages.useSenders())
        await read('대화', () => messages.useThreadMessages(GMAIL, 't1'))
        await read('검색', () => messages.useInfiniteSearchMessages({ q: ' 회의 ' }), 1)
        await read(
            '자세한 검색',
            () =>
                messages.useInfiniteSearchMessages({
                    accountId: GMAIL,
                    fromAddress: 'kim',
                    hasAttachment: true,
                    isRead: true,
                    dateFrom: '2026-08-01T00:00:00.000Z',
                    dateTo: '2026-08-31T00:00:00.000Z',
                    excludeJunk: false,
                    limit: 5,
                }),
            1,
        )
        await change('읽음', () => actions.useMarkRead(), [2])
        await change('안 읽음', () => actions.useMarkUnread(), [1, 2])
        await change('별표', () => actions.useStar(), [1])
        await change('별표 해제', () => actions.useUnstar(), [1])
        await change('모두 읽음', () => actions.useMarkAllRead(), { accountId: GMAIL, folderId: 1 })
        await change('옮기기', () => actions.useMoveMessages(), { messageIds: [2], targetFolderId: 4 })
        await change('지우기', () => actions.useDeleteMessages(), [2])
        await change('남의 메일 지우기', () => actions.useDeleteMessages(), [7])

        const upload = await change('첨부 올리기', () => uploads.useUploadFile(), {
            file: new File(['첨부'], '첨부.pdf', { type: 'application/pdf' }),
            isInline: false,
        })
        await change('보내기', () => send.useSendMail(), {
            accountId: GMAIL,
            to: [KIM],
            cc: [],
            bcc: [],
            subject: '연동 메일',
            bodyHtml: '<p>본문</p>',
            bodyText: '본문',
            attachmentIds: [upload?.data?.id],
        })
        await change('받는 사람 없이 보내기', () => send.useSendMail(), { accountId: GMAIL, to: [], subject: '제목' })
        await change('답장', () => send.useReplyMail(), { messageId: 1, params: { bodyHtml: '<p>답장</p>' } })
        await change('전달', () => send.useForwardMail(), { messageId: 1, params: { to: [KIM], bodyHtml: '<p>전달</p>' } })
        await change('첨부 지우기', () => uploads.useDeleteUpload(), upload?.data?.id)

        const draft = await change('임시 저장', () => drafts.useCreateDraft(), {
            accountId: GMAIL,
            to: [KIM],
            subject: '임시',
            bodyHtml: '<p>쓰는 중</p>',
            replyToMessageId: 1,
        })
        const draftId = draft?.data?.id
        await change('임시 저장 고치기', () => drafts.useUpdateDraft(), { id: draftId, params: { subject: '고친 임시', cc: [KIM] } })
        await read('임시 저장 열기', () => draftQueries.useDraftDetail(draftId, true))
        await change('임시 저장 지우기', () => drafts.useDeleteDraft(), draftId)

        await read('동기화 상태', () => sync.useSyncStatus(GMAIL))
        await change('동기화', () => sync.useSyncIncremental(), { accountId: SERVER })
        await change('지난 메일 동기화', () => sync.useSyncHistorical(), { accountId: SERVER, batchSize: 10 })
        await change('남의 계정 동기화', () => sync.useSyncIncremental(), { accountId: 7 })

        await change('계정 순서', () => accounts.useReorderAccounts(), [2, 1, 3, 4, 5, 6])
        await change('계정 고치기', () => accounts.useUpdateAccount(), { accountId: GMAIL, params: { displayName: '새 이름', signature: '새 서명' } })
        await change('계정 확인', () => accounts.useTestAccount(), SERVER)
        await change('계정 확인 실패', () => accounts.useTestAccount(), 6)
        const account = await change('계정 만들기', () => accounts.useCreateAccount(), {
            provider: 'imap',
            email: 'new@example.test',
            credentials: { username: 'u', password: 'p' },
            imapHost: 'imap.example.test',
            imapPort: 993,
            smtpHost: 'smtp.example.test',
            smtpPort: 465,
        })
        await change('계정 지우기', () => accounts.useDeleteAccount(), account?.data?.id ?? 3)

        await read('AI 연결', () => ai.useAiProviders())
        await read('AI 모델', () => ai.useAiModels('anthropic'))
        await change('AI 모델 갱신', () => ai.useRefreshAiModels(), 'anthropic')
        const chatSession = await change('AI 대화 만들기', () => ai.useCreateAiSession(), {
            provider: 'anthropic',
            modelId: 'claude-1',
            featureKey: 'mail',
            title: '연동',
        })
        const sessionId = chatSession?.data?.id
        await step('AI 대화', async () => {
            browser.hookStates.length = 0
            await chat.useAiChatStream().send({ sessionId, modelId: 'claude-1', content: '요약해줘', context: '메일 내용', featureKey: 'mail' })
            return [...browser.hookStates]
        })
        await step('AI 대화 실패', async () => {
            browser.hookStates.length = 0
            await chat.useAiChatStream().send({ sessionId, modelId: 'claude-1', content: 'fail-later', featureKey: 'mail' })
            return [...browser.hookStates]
        })
        await read('AI 대화 내용', () => ai.aiSessionMessagesQueryOptions(String(sessionId)))
        await read('AI 대화 목록', () => ai.useAiSessions('mail'))
        await change('AI 대화 이름', () => ai.useUpdateAiSession(), { sessionId, title: '새 이름' })
        await change('AI 대화 지우기', () => ai.useDeleteAiSession('mail'), sessionId)

        const cookie = `${SESSION_COOKIE_NAME}=${createSignedCookieValue(ACTOR_SESSION_TOKEN.user)}`
        await step('터미널 세션', () => tui.getSession(browser.apiUrl, cookie))
        await step('터미널 계정', () => tui.listAccounts(browser.apiUrl, cookie))
        await step('터미널 폴더', () => tui.listFolders(browser.apiUrl, cookie, GMAIL))
        await step('터미널 메일', () => tui.listMessages(browser.apiUrl, cookie, { accountId: GMAIL, folderId: 1, page: 1, limit: 5 }))
        await step('터미널 검색', () => tui.searchMessages(browser.apiUrl, cookie, { q: '회의', accountId: GMAIL, page: 1, limit: 5 }))
        await step('터미널 읽기', () => tui.getMessage(browser.apiUrl, cookie, 1, false))
        await step('터미널 읽음', () => tui.markRead(browser.apiUrl, cookie, [1]))
        await step('터미널 안 읽음', () => tui.markUnread(browser.apiUrl, cookie, [1]))
        await step('터미널 비로그인', () => tui.listAccounts(browser.apiUrl, ''))
    },
}
