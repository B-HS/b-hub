import { SESSION_ADDITIONS, type Scenario } from './types'

const EVENT = { title: '연동 일정', startDate: '2026-09-01', endDate: '2026-09-01', startTime: '10:00', endTime: '11:30', isAllDay: false }
const QUESTION = { provider: 'anthropic', modelId: 'claude-1', messages: [{ role: 'user', content: '오늘 일정' }], featureKey: 'calendar' }

/** Every answer about a subscription has all of these in the new hub. */
const SUBSCRIPTION_ADDITIONS = /(?:구독|토큰).*\.value\.(?:token|icsToken|name|caldavUrl|icsUrl|isActive|lastAccessedAt|createdAt)$/

export const calendarScenario: Scenario = {
    directory: 'gumyo.net/apps/calendar',
    origin: 'https://calendar.gumyo.net',
    additions: [SESSION_ADDITIONS, SUBSCRIPTION_ADDITIONS],
    run: async ({ signIn, load, step }) => {
        const [calendar, ai, auth] = await Promise.all([
            load(
                'entities/calendar/api.ts',
                'getEventsAction',
                'getGroupsAction',
                'createEventAction',
                'updateEventAction',
                'deleteEventAction',
                'createGroupAction',
                'updateGroupAction',
                'deleteGroupAction',
                'getSubscriptionAction',
                'regenerateTokenAction',
                'regenerateIcsTokenAction',
                'createSubscriptionAction',
            ),
            load('entities/ai/api.ts', 'streamAiChat', 'getAiProviders', 'getAiModels', 'refreshAiModels', 'parseSseFrame', 'createAiChatError'),
            load('shared/lib/auth-client.ts', 'signIn', 'authClient', 'signOut'),
        ])
        const signal = new AbortController().signal
        const readSorted = async (from: string, to: string) => {
            const events: unknown = await calendar.getEventsAction(from, to)
            return Array.isArray(events) ? events.toSorted((left, right) => left.title.localeCompare(right.title)) : events
        }
        const ask = async (question: Record<string, unknown>) => {
            const texts: unknown[] = []
            await ai.streamAiChat(question, { signal, onDelta: (text: unknown) => texts.push(text) })
            return texts.join('')
        }
        await step('비로그인 일정', () => calendar.getEventsAction('2026-05-01', '2026-05-31'))
        await step('비로그인 AI', () => ai.getAiProviders())
        await step('로그인 시작', () =>
            auth.signIn.social({ provider: 'github', callbackURL: 'https://calendar.gumyo.net/calendar', disableRedirect: true }),
        )

        signIn('user')
        // Only the original lists the repetition of 7 May, which is left out of the event.
        await step('일정', () => calendar.getEventsAction('2026-05-08', '2026-05-31'))
        await step('첫 주 일정', () => calendar.getEventsAction('2026-05-01', '2026-05-06'))
        await step('일정 없는 달', () => calendar.getEventsAction('2019-01-01', '2019-01-31'))
        await step('그룹', () => calendar.getGroupsAction())
        const created = await step('일정 만들기', () =>
            calendar.createEventAction({
                ...EVENT,
                groupId: 'compare-group-work',
                description: '설명',
                location: '서울',
                status: 'tentative',
                color: '#ff0000',
            }),
        )
        const allDay = await step('종일 일정 만들기', () =>
            calendar.createEventAction({ title: '휴가', startDate: '2026-09-02', endDate: '2026-09-04', isAllDay: true, groupId: '' }),
        )
        await step('만든 일정', () => readSorted('2026-09-01', '2026-09-30'))
        await step('제목 바꾸기', () => calendar.updateEventAction(created?.id, { title: '바꾼 일정' }))
        await step('시간 바꾸기', () =>
            calendar.updateEventAction(created?.id, {
                startDate: '2026-09-03',
                endDate: '2026-09-03',
                startTime: '09:00',
                endTime: '09:30',
                isAllDay: false,
            }),
        )
        await step('그룹에서 빼기', () => calendar.updateEventAction(created?.id, { groupId: '' }))
        await step('종일 일정 늘리기', () =>
            calendar.updateEventAction(allDay?.id, { startDate: '2026-09-02', endDate: '2026-09-06', isAllDay: true }),
        )
        await step('없는 일정 바꾸기', () => calendar.updateEventAction('nothing', { title: '제목' }))
        await step('일정 지우기', () => calendar.deleteEventAction(created?.id))
        await step('지운 뒤 일정', () => calendar.getEventsAction('2026-09-01', '2026-09-30'))
        const group = await step('그룹 만들기', () => calendar.createGroupAction({ name: '연동', color: '#00ff00' }))
        await step('그룹 바꾸기', () => calendar.updateGroupAction(group?.id, { name: '바꾼 그룹', isVisible: false, sortOrder: 5 }))
        await step('그룹 지우기', () => calendar.deleteGroupAction(group?.id))
        await step('일정 있는 그룹 지우기', () => calendar.deleteGroupAction('compare-group-work'))
        await step('구독', () => calendar.getSubscriptionAction())
        await step('토큰 다시 만들기', () => calendar.regenerateTokenAction())
        await step('ICS 토큰 다시 만들기', () => calendar.regenerateIcsTokenAction())
        await step('AI 연결', () => ai.getAiProviders())
        await step('AI 모델', () => ai.getAiModels('anthropic'))
        await step('AI 모델 갱신', () => ai.refreshAiModels('anthropic'))
        await step('AI 갱신한 모델', () => ai.getAiModels('anthropic'))
        await step('AI 질문', () => ask(QUESTION))
        await step('AI 잘못된 질문', () => ask({ ...QUESTION, messages: [] }))
        await step('AI 처음부터 실패', () => ask({ ...QUESTION, messages: [{ role: 'user', content: 'fail-now' }] }))
        await step('AI 도중에 실패', () => ask({ ...QUESTION, messages: [{ role: 'user', content: 'fail-later' }] }))
        await step('AI 글 읽기', () => [ai.parseSseFrame('event: a\ndata: 1'), ai.createAiChatError('A', 'b')])
        await step('세션', () => auth.authClient.getSession())

        signIn('other')
        await step('구독이 없던 사용자', () => calendar.getSubscriptionAction())
        await step('이름 붙인 구독', () => calendar.createSubscriptionAction('이름'))
        await step('AI 연결 없는 사용자', () => ask(QUESTION))
        await step('로그아웃', () => auth.signOut())
        await step('로그아웃 뒤 일정', () => calendar.getGroupsAction())
    },
}
