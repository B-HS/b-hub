import type { CapturedResponse, CompareCase, CompareSuite, RequestSpec, Saved } from '../../../types'

const FILES = {
    trip: 'src/entities/trip/trip/trip.action.ts',
    favorite: 'src/entities/trip/trip/trip-favorite.action.ts',
    state: 'src/entities/trip/user-state/user-state.action.ts',
}
const UNKNOWN_ID = '3f1a2b6c-4d5e-4f70-8a9b-0c1d2e3f4a5b'
const OTHER_USER_ID = '0a000000-0000-4000-8000-000000000002'
const OWNER_USER_ID = '0a000000-0000-4000-8000-000000000001'

/** A function names only the code. The addresses of the original also add the key of the sentence, and the new hub is always one. */
const FORBIDDEN = { status: 403, reason: '함수의 실패에는 문구의 키가 없다' }

type Case = CompareCase<string>
type Call = {
    file?: keyof typeof FILES
    action: string
    /** What the function gets after the trip. */
    args?: unknown[]
    method?: string
    /** The address below that of the trip. */
    path?: string
    json?: unknown
    actor?: string
    /** Leaves out the trip, for what does not belong to one. */
    isWithoutTrip?: boolean
}

const call = (name: string, toCall: (saved: Saved) => Call, save?: Case['save']): Case => ({
    name,
    save,
    request: (saved): RequestSpec<string> => {
        const { file = 'trip', action, args = [], method = 'PUT', path = '', json = args[0], actor = 'owner', isWithoutTrip = false } = toCall(saved)
        const trip = saved.trip ?? UNKNOWN_ID
        return {
            action: { file: FILES[file], name: action, args: isWithoutTrip ? args : [trip, ...args] },
            path: isWithoutTrip ? `/api/trips${path}` : `/api/trips/${trip}${path}`,
            actor: actor === '' ? undefined : actor,
            rust: { method, json },
        }
    },
})

const get = (name: string, path: string, actor = 'owner'): Case => ({
    name,
    request: ({ trip = UNKNOWN_ID }) => ({ path: `/api/trips${path.replace(':trip', trip)}`, actor: actor === '' ? undefined : actor }),
})

const detail = (name: string) => get(`${name} 뒤의 상세`, '/:trip')

const readData = ({ body }: CapturedResponse) => JSON.parse(body).data ?? {}
const saveIds = (name: string) => (response: CapturedResponse) =>
    Object.fromEntries(
        Object.entries(readData(response)).flatMap(([field, value]) =>
            Array.isArray(value)
                ? value.flat().map((id, index) => [`${name}.${field}.${index}`, typeof id === 'string' ? id : id.id])
                : [[`${name}.${field}`, String(value)]],
        ),
    )
const saveKinds = (response: CapturedResponse) =>
    Object.fromEntries((readData(response).scheduleKinds ?? []).map(({ id }: { id: string }, index: number) => [`kind.${index}`, id]))

const NEW_TRIP = {
    title: ' 도쿄 여행 ',
    destination: 'Tokyo, Japan',
    startDate: '2026-04-01',
    endDate: '2026-04-03',
    destinations: [{ countryCode: 'JP', city: '도쿄' }, { countryCode: 'KR' }],
}
const FLIGHT = { direction: 'outbound', label: 'A', departCode: 'ICN', departTime: '09:00', arriveCode: 'NRT', arriveTime: '11:00' }
const DAY = { date: '2026-04-01', shortLabel: '1일차', title: '도착' }
const KIND = { key: 'planned', label: '계획', legendLabel: '계획 일정' }
const TEMPLATE = {
    ...NEW_TRIP,
    sidebarNote: '안내',
    flights: [FLIGHT],
    lodgings: [{ name: '숙소', url: 'https://example.test/stay' }],
    sidebarLinks: [{ label: '예매', url: 'mailto:a@example.test' }],
    scheduleKinds: [KIND, { ...KIND, key: 'target', colorToken: 'warning' }],
    days: [
        {
            ...DAY,
            facts: [{ label: 'a', value: 'b' }],
            routes: [{ origin: 'a', destination: 'b', minutes: 5 }],
            scheduleItems: [{ timeLabel: '9', title: 'c', kind: 'target' }],
            notes: [{ leading: 'd' }],
        },
        { ...DAY, date: '2026-04-02', shortLabel: '2일차' },
    ],
    bookings: [{ title: '예매', attachments: [{ url: 'https://example.test/a' }, { kind: 'image', url: 'https://example.test/b', label: '표' }] }],
    infoSections: [{ title: '교통', isDefaultOpen: true, blocks: [{ text: 'a' }, { kind: 'bullet', text: 'b' }] }],
}

const save = (name: string, path: string, action: string, toInput: (saved: Saved) => unknown, key = '') =>
    call(name, (saved) => ({ action, args: [toInput(saved)], path }), saveIds(key))

const contentCases: Case[] = [
    save('항공편', '/flights', 'saveFlightsAction', () => [FLIGHT, { ...FLIGHT, label: 'B' }], 'flights'),
    save('항공편의 순서', '/flights', 'saveFlightsAction', (saved) => [
        { ...FLIGHT, label: 'B2', id: saved['flights.ids.1'] },
        { ...FLIGHT, label: 'C', id: UNKNOWN_ID },
        { ...FLIGHT, id: saved['flights.ids.0'] },
    ]),
    detail('항공편'),
    save('숙소', '/lodgings', 'saveLodgingsAction', () => [{ name: '숙소', url: ' https://example.test/stay ' }]),
    save('없는 숙소의 주소', '/lodgings', 'saveLodgingsAction', () => [{ name: '숙소', url: 'javascript:alert(1)' }]),
    save('옆 칸', '/sidebar', 'saveSidebarAction', () => ({ sidebarNote: ' 안내 ', links: [{ label: 'a', url: 'https://example.test' }] })),
    save('예매', '/bookings', 'saveBookingsAction', () => [{ title: 'A' }, TEMPLATE.bookings[0]], 'bookings'),
    save('예매와 첨부의 순서', '/bookings', 'saveBookingsAction', (saved) => [
        {
            title: 'B',
            id: saved['bookings.ids.1'],
            attachments: [{ url: 'https://example.test/b', id: saved['bookings.attachmentIds.1'] }, { url: 'https://example.test/c' }],
        },
    ]),
    save('안내', '/info-sections', 'saveInfoSectionsAction', () => TEMPLATE.infoSections, 'sections'),
    save('안내의 순서', '/info-sections', 'saveInfoSectionsAction', (saved) => [
        { title: '새 안내' },
        { title: '교통', id: saved['sections.ids.0'], blocks: [{ text: 'b', id: saved['sections.blockIds.1'] }] },
    ]),
    save('기본 정보', '/basics', 'saveTripBasicsAction', () => ({
        ...NEW_TRIP,
        customNights: 2,
        customDays: 3,
        departureAirportCode: 'ICN',
        destinations: [{ countryCode: 'TW' }],
    })),
    save('틀린 기간', '/basics', 'saveTripBasicsAction', () => ({ ...NEW_TRIP, endDate: '2026-03-01' })),
    detail('내용'),
]

const kindOf = (saved: Saved, index: number) => saved[`kind.${index}`] ?? UNKNOWN_ID

const dayCases: Case[] = [
    { ...get('종류', '/:trip'), save: saveKinds },
    save(
        '날짜',
        '/days',
        'saveDayAction',
        (saved) => ({
            ...DAY,
            facts: [{ label: 'a', value: 'b' }],
            routes: [{ origin: 'a', destination: 'b', minutes: 5 }],
            scheduleItems: [0, 1].map((index) => ({ timeLabel: '9', title: String(index), kindId: kindOf(saved, index) })),
            notes: [{ leading: 'a' }],
        }),
        'day',
    ),
    save('둘째 날짜', '/days', 'saveDayAction', () => ({ ...DAY, title: '둘째' }), 'second'),
    save('모르는 날짜', '/days', 'saveDayAction', () => ({ ...DAY, title: '셋째', id: UNKNOWN_ID }), 'third'),
    save('날짜 고치기', '/days', 'saveDayAction', (saved) => ({
        ...DAY,
        id: saved['day.id'],
        scheduleItems: [{ timeLabel: '8', title: '1', kindId: kindOf(saved, 1), id: saved['day.scheduleItems.1'] }],
    })),
    save('다른 여행의 종류', '/days', 'saveDayAction', () => ({ ...DAY, scheduleItems: [{ timeLabel: '8', title: '1', kindId: UNKNOWN_ID }] })),
    call('날짜 순서', (saved) => {
        const dayIds = [saved['third.id'], saved['day.id'], saved['second.id']]
        return { action: 'reorderDaysAction', args: [dayIds], path: '/day-order', json: { dayIds } }
    }),
    call('빠진 날짜 순서', (saved) => ({
        action: 'reorderDaysAction',
        args: [[saved['day.id']]],
        path: '/day-order',
        json: { dayIds: [saved['day.id']] },
    })),
    call('날짜 지우기', (saved) => ({
        action: 'deleteDayAction',
        args: [saved['third.id']],
        method: 'DELETE',
        path: `/days/${saved['third.id']}`,
        json: undefined,
    })),
    detail('날짜'),
    save('쓰는 종류 지우기', '/schedule-kinds', 'saveScheduleKindsAction', () => ({ kinds: [{ ...KIND, key: 'other' }] })),
    save('종류 바꾸기', '/schedule-kinds', 'saveScheduleKindsAction', (saved) => ({
        kinds: [
            { ...KIND, id: kindOf(saved, 0) },
            { ...KIND, key: 'new' },
        ],
        replacements: { [kindOf(saved, 1)]: kindOf(saved, 2), [kindOf(saved, 2)]: kindOf(saved, 0) },
    })),
    detail('종류'),
]

const stateCases: Case[] = [
    ...['schedule', 'booking'].flatMap((kind) =>
        [true, false, true].map((checked) =>
            call(`${kind} 체크 ${checked}`, (saved) => {
                const isSchedule = kind === 'schedule'
                const id = isSchedule ? saved['day.scheduleItems.1'] : saved['bookings.ids.1']
                return {
                    file: 'state',
                    action: isSchedule ? 'toggleScheduleCheckAction' : 'toggleBookingCheckAction',
                    args: [id, checked],
                    path: `/${isSchedule ? 'schedule-items' : 'bookings'}/${id}/check`,
                    json: { checked },
                }
            }),
        ),
    ),
    ...['첫 메모', ''].map((content) =>
        call(`메모 '${content}'`, (saved) => ({
            file: 'state',
            action: 'saveDayMemoAction',
            args: [saved['day.id'], content],
            path: `/days/${saved['day.id']}/memo`,
            json: { content },
        })),
    ),
    call('없는 항목', () => ({
        file: 'state',
        action: 'toggleBookingCheckAction',
        args: [UNKNOWN_ID, true],
        path: `/bookings/${UNKNOWN_ID}/check`,
        json: { checked: true },
    })),
    get('체크와 메모', '/:trip/user-state'),
    call('체크 비우기', (saved) => ({
        file: 'state',
        action: 'resetDayChecksAction',
        args: [saved['day.id']],
        method: 'DELETE',
        path: `/days/${saved['day.id']}/checks`,
        json: undefined,
    })),
]

const invite = (name: string, email: string, role: string) =>
    call(name, () => ({ action: 'inviteMemberAction', args: [{ email, role }], method: 'POST', path: '/members' }), saveIds('invite'))
const changeRole = (name: string, userId: string, role: string) =>
    call(name, () => ({ action: 'updateMemberRoleAction', args: [userId, role], method: 'PATCH', path: `/members/${userId}`, json: { role } }))
const removeMember = (name: string, userId: string) =>
    call(name, () => ({ action: 'removeMemberAction', args: [userId], method: 'DELETE', path: `/members/${userId}`, json: undefined }))
const like = (name: string, liked: boolean, actor: string) =>
    call(name, () => ({ action: 'toggleTripLikeAction', args: [liked], path: '/like', json: { liked }, actor }))
const favorite = (isFavorite: boolean) =>
    call(`별표 ${isFavorite}`, () => ({
        file: 'favorite',
        action: 'toggleFavoriteAction',
        args: [isFavorite],
        path: '/favorite',
        json: { isFavorite },
    }))
const share = (name: string, input: object) => call(name, () => ({ action: 'updateShareSettingsAction', args: [input], path: '/share' }))

const peopleCases: Case[] = [
    get('비공개 여행의 좋아요', '/:trip/like', 'other'),
    like('남의 비공개 여행', true, 'other'),
    get('남의 여행의 구성원', '/:trip/members', 'other'),
    invite('초대', 'new@example.test', 'viewer'),
    invite('다시 초대', 'New@Example.test', 'editor'),
    invite('있는 사람 초대', 'other@example.test', 'viewer'),
    invite('소유자 초대', 'owner@example.test', 'viewer'),
    invite('틀린 이메일', 'new', 'viewer'),
    get('구성원', '/:trip/members'),
    get('구성원이 보는 구성원', '/:trip/members', 'other'),
    get('구성원의 상세', '/:trip', 'other'),
    get('구성원의 목록', '', 'other'),
    {
        ...call('보기만 하는 사람의 저장', () => ({ action: 'saveFlightsAction', args: [[]], path: '/flights', actor: 'other' })),
        intended: FORBIDDEN,
    },
    changeRole('역할', OTHER_USER_ID, 'editor'),
    changeRole('소유자의 역할', OWNER_USER_ID, 'editor'),
    call('편집자의 저장', () => ({ action: 'saveLodgingsAction', args: [[]], path: '/lodgings', actor: 'other' })),
    {
        ...call('편집자의 공유', () => ({ action: 'updateShareSettingsAction', args: [{ isPublic: true }], path: '/share', actor: 'other' })),
        intended: FORBIDDEN,
    },
    removeMember('소유자 내보내기', OWNER_USER_ID),
    removeMember('내보내기', OTHER_USER_ID),
    call('초대 거두기', () => ({
        action: 'removeInviteAction',
        args: [UNKNOWN_ID],
        method: 'DELETE',
        path: `/invites/${UNKNOWN_ID}`,
        json: undefined,
    })),
    share('공개', { isPublic: true, slug: 'tokyo-2026' }),
    share('틀린 주소', { isPublic: true, slug: 'A' }),
    share('주소를 두고 비공개', { isPublic: false }),
    share('다시 공개', { isPublic: true }),
    like('공개한 여행', true, 'other'),
    like('한 번 더', true, 'other'),
    get('비로그인의 좋아요', '/:trip/like', ''),
    get('누른 사람의 좋아요', '/:trip/like', 'other'),
    like('좋아요 취소', false, 'other'),
    favorite(true),
    favorite(true),
    get('별표한 목록', '/favorites'),
    favorite(false),
    get('목록', ''),
    detail('사람'),
]

const templateCases: Case[] = [
    call('템플릿으로 바꾸기', () => ({ action: 'importTripAction', args: [TEMPLATE], path: '/content' })),
    detail('템플릿'),
    call('내보내기', () => ({ action: 'exportTripAction', method: 'GET', path: '/template' })),
    call('남의 여행 내보내기', () => ({ action: 'exportTripAction', method: 'GET', path: '/template', actor: 'other' })),
    call('모르는 종류의 템플릿', () => ({ action: 'importTripAction', args: [{ ...TEMPLATE, scheduleKinds: [KIND] }], path: '/content' })),
    call('템플릿으로 만들기', () => ({
        action: 'createTripFromTemplateAction',
        args: [TEMPLATE],
        method: 'POST',
        path: '/from-template',
        isWithoutTrip: true,
    })),
    get('둘의 목록', ''),
    call('비로그인으로 지우기', () => ({ action: 'deleteTripAction', method: 'DELETE', actor: '' })),
    call('남의 여행 지우기', () => ({ action: 'deleteTripAction', method: 'DELETE', actor: 'other' })),
    call('지우기', () => ({ action: 'deleteTripAction', method: 'DELETE' })),
    get('지운 여행', '/:trip'),
    get('남은 목록', ''),
]

export const tripContentSuite: CompareSuite<string> = {
    name: 'trip-content',
    cases: [
        call(
            '만들기',
            () => ({ action: 'createTripAction', args: [NEW_TRIP], method: 'POST', isWithoutTrip: true }),
            (response) => ({ trip: readData(response).id ?? '' }),
        ),
        call('목적지 없이 만들기', () => ({
            action: 'createTripAction',
            args: [{ ...NEW_TRIP, destinations: [] }],
            method: 'POST',
            isWithoutTrip: true,
        })),
        detail('만들기'),
        ...contentCases,
        ...dayCases,
        ...stateCases,
        ...peopleCases,
        ...templateCases,
    ],
}
