import type { Actor } from '../session'
import type { CapturedResponse, CompareCase, CompareSuite, Normalizer, RequestSpec } from '../types'

const EVENTS = '/api/calendar/events'
const GROUPS = '/api/calendar/groups'
const SUBSCRIPTION = '/api/calendar/subscription'
const CALDAV = '/caldav/caldav-token-user'
const RADIX = 36
const CURRENT_TAG_PREFIX_LENGTH = 2
const GUARD_FIRST = { status: 401, reason: '가드가 본문 검증보다 먼저' }
const DAV_NAMESPACES =
    'xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/" xmlns:A="http://apple.com/ns/ical/"'

const now = new Date()
const today = now.toISOString().slice(0, 10).replaceAll('-', '')
const RANDOM: Normalizer[] = [
    { pattern: /[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}/g, label: 'uuid' },
    { pattern: /[0-9a-f]{64}/g, label: 'token' },
    { pattern: new RegExp(`(?<=(?:DTSTAMP|CREATED|LAST-MODIFIED):)${today}T\\d{6}Z`, 'g'), label: 'now' },
    {
        pattern: new RegExp(`(?<![0-9a-z])${now.getTime().toString(RADIX).slice(0, CURRENT_TAG_PREFIX_LENGTH)}[0-9a-z]{6}(?=-|"|<|$)`, 'g'),
        label: 'tag',
    },
    { pattern: /(?<=-)[0-9a-f]{8}(?=")/g, label: 'uid' },
]
/** The original writes the end of a rule as the clock reading of the user but calls it UTC, and drops the timezone of exceptions. */
const REPEATING: Normalizer[] = [
    { pattern: /(?<=UNTIL=)\d{8}T\d{6}(?=Z)/g, label: 'until' },
    { pattern: /EXDATE(?:;TZID=[\w/]+)?:\d{8}T\d{6}(?!Z)/g, label: 'exception' },
    { pattern: /(?<=")\d{8}T\d{6}(?=\\?")/g, label: 'exception' },
    { pattern: /(?<=W\/\\*")[0-9a-f]{32}/g, label: 'version' },
]
const COMPLETE_EVENT = ['created', 'lastModified', 'createdAt', 'updatedAt', 'sequence', 'groupId']
const COMPLETE_SUBSCRIPTION = ['token', 'icsToken', 'name', 'caldavUrl', 'icsUrl', 'isActive', 'lastAccessedAt', 'createdAt']
const NEW_FIELDS = [...COMPLETE_EVENT, ...COMPLETE_SUBSCRIPTION, 'eventCount'].map((field) => `body.data.${field}`)
const LONGEST_LIST = 40
/** Fields that only the new hub has in every item of a list. */
const createAdditions = (...fields: string[]) =>
    Array.from({ length: LONGEST_LIST }, (_, index) => fields.map((field) => `body.data[${index}].${field}`)).flat()
const READS_TIMEZONE = { count: 1, reason: '제외한 회차를 찾으려고 사용자의 시간대를 읽는다' }
const LOCKS_CALENDAR = { count: 3, reason: '한 사용자의 변경을 차례로 처리하려고 사용자의 행을 잠그고, 그 안에서 일정과 그룹을 다시 읽는다' }
const WITHOUT_EXCEPTIONS = { status: 200, reason: '제외한 회차를 주지 않는다' }

const send = (
    name: string,
    method: string,
    path: string,
    json?: unknown,
    actor: Actor | undefined = 'user',
    extra: Partial<RequestSpec> = {},
): CompareCase => ({
    name,
    request: { method, path, ...(json === undefined ? {} : { json }), ...(actor ? { actor } : {}), ...extra },
    normalize: RANDOM,
    additions: NEW_FIELDS,
    ...(method === 'GET' ? {} : { extraStatements: LOCKS_CALENDAR }),
})
const get = (name: string, path: string, actor: Actor | undefined = 'user') => send(name, 'GET', path, undefined, actor)
/** The repeating event of the sample data has an exception on 7 May, which the original still lists. */
const list = (name: string, path: string, hasException = false): CompareCase => ({
    ...get(name, path),
    additions: createAdditions('occurrenceId', 'occurrenceDate', 'createdAt', 'updatedAt'),
    extraStatements: READS_TIMEZONE,
    ...(hasException ? { intended: WITHOUT_EXCEPTIONS } : {}),
})
const anonymous = (method: string, path: string, json?: unknown): CompareCase => ({
    name: `${method} ${path} 비로그인`,
    request: { method, path, ...(json === undefined ? {} : { json }) },
})
const dav = (name: string, method: string, path: string, body?: string, headers: Record<string, string> = {}): CompareCase => ({
    name,
    request: { method, path, ...(body === undefined ? {} : { body }), headers },
    normalize: [...RANDOM, ...REPEATING],
    ...(['PUT', 'DELETE'].includes(method) ? { extraStatements: LOCKS_CALENDAR } : {}),
})

const NEW_EVENT = { summary: '새 일정', dtstart: '2026-07-01T10:00:00Z', dtend: '2026-07-01T11:00:00Z' }
const NEW_FORM = { title: '폼 일정', startDate: '2026-07-02', endDate: '2026-07-02', startTime: '09:30', endTime: '10:30' }
const saveUid =
    (key: string) =>
    ({ body }: CapturedResponse) => ({ [key]: (JSON.parse(body) as { data?: { uid?: string } }).data?.uid ?? '' })

const createIcs = (properties: string[]) =>
    ['BEGIN:VCALENDAR', 'VERSION:2.0', 'BEGIN:VEVENT', ...properties, 'END:VEVENT', 'END:VCALENDAR', ''].join('\r\n')
const ICS_EVENT = createIcs([
    'UID:phone-1@icloud.com',
    'SUMMARY:폰에서\\, 만든 일정',
    'DTSTART;TZID=America/New_York:20260801T090000',
    'DTEND;TZID=America/New_York:20260801T100000',
    'DESCRIPTION:긴 설명이 여러 줄로 ',
    ' 접혀 있습니다\\n끝',
    'RRULE:FREQ=MONTHLY;INTERVAL=2;BYDAY=1MO;UNTIL=20271231T000000Z',
    'EXDATE;TZID=America/New_York:20261001T090000',
    'STATUS:CONFIRMED',
    'TRANSP:OPAQUE',
    'PRIORITY:3',
    'CATEGORIES:가족,여행',
    'SEQUENCE:7',
    'BEGIN:VALARM',
    'DESCRIPTION:알림',
    'TRIGGER:-PT15M',
    'END:VALARM',
])

const propfind = (properties: string) =>
    `<?xml version="1.0" encoding="UTF-8"?><D:propfind ${DAV_NAMESPACES}><D:prop>${properties}</D:prop></D:propfind>`
const EVERY_PROPERTY = [
    'D:resourcetype',
    'D:current-user-principal',
    'D:principal-URL',
    'D:displayname',
    'C:calendar-home-set',
    'C:calendar-user-address-set',
    'CS:getctag',
    'C:supported-calendar-component-set',
    'C:supported-calendar-data',
    'D:current-user-privilege-set',
    'D:sync-token',
    'C:calendar-description',
    'A:calendar-color',
    'D:getcontenttype',
    'D:supported-report-set',
    'D:owner',
    'D:principal-collection-set',
    'C:calendar-timezone',
    'D:quota-used-bytes',
]
    .map((name) => `<${name}/>`)
    .join('')
const report = (name: string, content: string) => `<?xml version="1.0" encoding="UTF-8"?><${name} ${DAV_NAMESPACES}>${content}</${name}>`
const multiget = (...addresses: string[]) =>
    report(
        'C:calendar-multiget',
        `<D:prop><D:getetag/><C:calendar-data/></D:prop>${addresses.map((address) => `<D:href>${address}</D:href>`).join('')}`,
    )
const SYNC_TOKEN_KEY = 'syncToken'
const saveSyncToken = ({ body }: CapturedResponse) => ({ [SYNC_TOKEN_KEY]: /sync-token>([^<]+)</.exec(body)?.[1] ?? '' })
const sync = (name: string): CompareCase => ({
    name,
    request: (saved) => ({
        method: 'REPORT',
        path: `${CALDAV}/default/`,
        body: report('D:sync-collection', `<D:sync-token>${saved[SYNC_TOKEN_KEY] ?? ''}</D:sync-token><D:prop><D:getetag/></D:prop>`),
    }),
    normalize: RANDOM,
    save: saveSyncToken,
})
const PRECISE_LOG = { ignoredTables: ['log_events'] }
const EXCEPTIONS_KEPT = { ignoredTables: ['calendar_event'] }
const basic = (password: string) => ({ authorization: `Basic ${btoa(`user:${password}`)}` })

const HAS_EXCEPTION = new Set(['startDate=2026-05-01&endDate=2026-05-31', 'startDate=2026-01-01&endDate=2027-01-01'])

const readCases = [
    ...(
        [
            ['GET', `${EVENTS}?year=2026&month=4`],
            ['GET', `${EVENTS}/range?startDate=2026-05-01&endDate=2026-05-31`],
            ['GET', `${EVENTS}/detail/holiday-2`],
            ['POST', EVENTS, NEW_EVENT],
            ['POST', `${EVENTS}/create`, NEW_FORM],
            ['PUT', `${EVENTS}/holiday-2`, {}],
            ['PATCH', `${EVENTS}/holiday-2`, {}],
            ['DELETE', `${EVENTS}/holiday-2`],
            ['GET', GROUPS],
            ['POST', GROUPS, { name: 'a', color: 'b' }],
            ['PATCH', `${GROUPS}/compare-group-work`, { name: 'a' }],
            ['DELETE', `${GROUPS}/compare-group-work`],
            ['GET', SUBSCRIPTION],
            ['POST', SUBSCRIPTION],
            ['POST', `${SUBSCRIPTION}/regenerate`],
            ['POST', `${SUBSCRIPTION}/regenerate-ics`],
        ] as const
    ).map(([method, path, json]) => anonymous(method, path, json)),
    { ...anonymous('POST', EVENTS, { summary: 1 }), name: '일정 만들기 비로그인 잘못된 본문', intended: GUARD_FIRST },
    ...['year=2026&month=4', 'year=2026&month=5', 'year=2026&month=0', 'year=2026&month=12', 'year=26&month=1', 'month=1'].map((query) =>
        list(`달 ${query}`, `${EVENTS}?${query}`, query.endsWith('month=4')),
    ),
    ...[
        'startDate=2026-05-01&endDate=2026-05-31',
        'startDate=2026-05-04&endDate=2026-05-04',
        'startDate=2026-05-01&endDate=2026-05-31&groupId=compare-group-work',
        'startDate=2026-05-01&endDate=2026-05-31&groupId=compare-group-admin',
        'startDate=2026-01-01&endDate=2027-01-01',
        'startDate=2026-01-01&endDate=2027-01-02',
        'startDate=2026-05-02&endDate=2026-05-01',
        'startDate=2026-5-2&endDate=2026-05-01x',
        'startDate=2026-05-01',
    ].map((query) => list(`기간 ${query}`, `${EVENTS}/range?${query}`, HAS_EXCEPTION.has(query))),
    get('일정 상세', `${EVENTS}/detail/meeting-1@b-calendar`),
    get('일정 상세 짧은 식별자', `${EVENTS}/detail/weekly-3`),
    get('일정 상세 종일', `${EVENTS}/detail/holiday-2`),
    get('일정 상세 남의 것', `${EVENTS}/detail/admin-5`),
    { ...get('그룹 목록', GROUPS), additions: createAdditions('eventCount') },
    get('그룹 없음', GROUPS, 'other'),
    get('구독', SUBSCRIPTION),
    get('구독 없음', SUBSCRIPTION, 'other'),
]

const feedCases = [
    dav('ICS', 'GET', '/api/calendar/ics-token-user'),
    dav('ICS 확장자', 'GET', '/api/calendar/ics-token-user.ics'),
    dav('ICS 이름 없음', 'GET', '/api/calendar/ics-token-admin'),
    dav('ICS 모르는 토큰', 'GET', '/api/calendar/unknown'),
    dav('ICS 꺼진 구독', 'GET', '/api/calendar/ics-token-off'),
    dav('ICS 별표', 'GET', '/api/calendar/ics-token-user', undefined, { 'if-none-match': '*' }),
    dav('ICS 다른 판', 'GET', '/api/calendar/ics-token-user', undefined, { 'if-none-match': '"other"' }),
]

const davReadCases = [
    dav('CalDAV OPTIONS', 'OPTIONS', `${CALDAV}/`),
    dav('CalDAV OPTIONS 기본', 'OPTIONS', `${CALDAV}/default/`),
    ...[CALDAV, `${CALDAV}/`, `${CALDAV}/default`, `${CALDAV}/default/`].map((path) => dav(`PROPFIND ${path}`, 'PROPFIND', path)),
    dav('PROPFIND 모든 속성', 'PROPFIND', `${CALDAV}/`, propfind(EVERY_PROPERTY), { depth: '0' }),
    dav('PROPFIND 기본 모든 속성', 'PROPFIND', `${CALDAV}/default/`, propfind(EVERY_PROPERTY)),
    dav('PROPFIND DST 시간대', 'PROPFIND', '/caldav/caldav-token-admin/', propfind('<D:displayname/><C:calendar-timezone/>')),
    dav('PROPFIND 일정 포함', 'PROPFIND', `${CALDAV}/`, propfind('<D:getetag/>'), { depth: '1' }),
    dav('PROPFIND 기본 일정 포함', 'PROPFIND', `${CALDAV}/default/`, '', { depth: '1' }),
    { ...dav('PROPFIND 모르는 토큰', 'PROPFIND', '/caldav/unknown/'), ...PRECISE_LOG },
    { ...dav('PROPFIND 꺼진 구독', 'PROPFIND', '/caldav/caldav-token-off/'), ...PRECISE_LOG },
    dav(
        'REPORT 고르기',
        'REPORT',
        `${CALDAV}/default/`,
        multiget(`${CALDAV}/default/meeting-1.ics`, `${CALDAV}/default/none.ics`, `${CALDAV}/holiday-2.ics`),
    ),
    dav('REPORT 고르기 이스케이프', 'REPORT', `${CALDAV}/`, multiget(`${CALDAV}/weekly-3%40b-calendar.ics`)),
    dav('REPORT 전체', 'REPORT', `${CALDAV}/default`, report('C:calendar-query', '<D:prop/><C:filter><C:comp-filter name="VCALENDAR"/></C:filter>')),
    dav('REPORT 한가한 시간', 'REPORT', `${CALDAV}/`, report('C:free-busy-query', '<C:time-range start="20260501T000000Z" end="20260531T000000Z"/>')),
    dav('REPORT 한가한 시간 범위 없음', 'REPORT', `${CALDAV}/`, report('C:free-busy-query', '<D:prop/>')),
    dav('REPORT 모름', 'REPORT', `${CALDAV}/`, report('C:other', '<D:prop/>')),
    dav('REPORT 깨진 XML', 'REPORT', `${CALDAV}/`, 'not xml'),
    sync('동기화 처음'),
    sync('동기화 변화 없음'),
    dav('CalDAV 내려받기', 'GET', `${CALDAV}/`),
    dav('CalDAV 내려받기 기본', 'GET', `${CALDAV}/default/`),
    dav('CalDAV 일정', 'GET', `${CALDAV}/default/meeting-1.ics`),
    dav('CalDAV 일정 짧은 주소', 'GET', `${CALDAV}/holiday-2.ics`),
    { ...dav('CalDAV 없는 일정', 'GET', `${CALDAV}/none.ics`), ...PRECISE_LOG },
    dav('PROPPATCH', 'PROPPATCH', `${CALDAV}/default/`, '<D:propertyupdate xmlns:D="DAV:"/>'),
    dav('MKCALENDAR', 'MKCALENDAR', `${CALDAV}/new/`),
]

const discoveryCases = [
    dav('찾기', 'GET', '/.well-known/caldav'),
    dav('찾기 토큰', 'GET', '/.well-known/caldav?token=caldav-token-user'),
    dav('찾기 비밀번호', 'PROPFIND', '/.well-known/caldav', undefined, basic('caldav-token-user')),
    dav('찾기 끝 빗금', 'GET', '/.well-known/caldav/', undefined, basic('caldav-token-user')),
    dav('찾기 깨진 인증', 'GET', '/.well-known/caldav', undefined, { authorization: 'Basic !!!' }),
    ...['/', '/principals/', '/principals/user/', '/calendar/dav/user/'].flatMap((path) => [
        dav(`찾기 ${path}`, 'PROPFIND', path, undefined, basic('caldav-token-user')),
        dav(`찾기 ${path} 인증 없음`, 'PROPFIND', path),
    ]),
]

const writeCases = [
    send('일정 만들기', 'POST', EVENTS, NEW_EVENT),
    send('일정 만들기 전부', 'POST', EVENTS, {
        ...NEW_EVENT,
        isAllDay: true,
        description: '설명',
        location: '장소',
        rrule: { freq: 'DAILY', interval: 2, count: 3, until: '2026-12-31T00:00:00Z', byDay: ['MO', '-1FR'], byMonth: [1, 12], byMonthDay: [1, 31] },
        status: 'CANCELLED',
        transp: 'TRANSPARENT',
        priority: 9,
        categories: ['가', '나'],
        color: 'red',
        groupId: 'compare-group-work',
    }),
    send('일정 만들기 뒤집힌 시각', 'POST', EVENTS, { ...NEW_EVENT, dtend: '2026-07-01T09:00:00Z' }),
    send('일정 만들기 남의 그룹', 'POST', EVENTS, { ...NEW_EVENT, groupId: 'compare-group-admin' }),
    send('일정 만들기 잘못된 반복', 'POST', EVENTS, { ...NEW_EVENT, rrule: { freq: 'HOURLY' } }),
    send('일정 만들기 잘못된 요일', 'POST', EVENTS, { ...NEW_EVENT, rrule: { freq: 'WEEKLY', byDay: ['XX'] } }),
    send('일정 만들기 잘못된 우선순위', 'POST', EVENTS, { ...NEW_EVENT, priority: 10 }),
    send('일정 만들기 제목 없음', 'POST', EVENTS, { ...NEW_EVENT, summary: '' }),
    { ...send('폼 일정 만들기', 'POST', `${EVENTS}/create`, NEW_FORM), save: saveUid('formUid') },
    send('폼 일정 종일', 'POST', `${EVENTS}/create`, { ...NEW_FORM, isAllDay: true, endDate: '2026-07-03', groupId: null, status: 'CONFIRMED' }),
    send('폼 일정 뒤집힌 날짜', 'POST', `${EVENTS}/create`, { ...NEW_FORM, endDate: '2026-07-01' }),
    send('폼 일정 잘못된 날짜', 'POST', `${EVENTS}/create`, { ...NEW_FORM, startDate: '07-02' }),
    send('폼 일정 잘못된 시각', 'POST', `${EVENTS}/create`, { ...NEW_FORM, startTime: '9:30' }),
    send('일정 바꾸기 비우기', 'PUT', `${EVENTS}/meeting-1`, { description: null, location: null, categories: null, priority: null, groupId: null }),
    send('일정 바꾸기 채우기', 'PUT', `${EVENTS}/meeting-1`, {
        summary: '바꾼 회의',
        dtstart: '2026-05-04T12:00:00Z',
        dtend: '2026-05-04T13:00:00Z',
        rrule: { freq: 'WEEKLY' },
        exdate: ['20260511T120000'],
        groupId: 'compare-group-home',
    }),
    send('일정 바꾸기 예외 비우기', 'PUT', `${EVENTS}/meeting-1`, { exdate: null }),
    send('일정 바꾸기 뒤집힌 시각', 'PUT', `${EVENTS}/meeting-1`, { dtstart: '2026-05-04T12:00:00Z', dtend: '2026-05-04T11:00:00Z' }),
    send('일정 바꾸기 남의 그룹', 'PUT', `${EVENTS}/meeting-1`, { groupId: 'compare-group-admin' }),
    send('일정 바꾸기 없음', 'PUT', `${EVENTS}/none`, { summary: 'a' }),
    send('일정 고치기 제목', 'PATCH', `${EVENTS}/meeting-1`, { title: '제목만' }),
    send('일정 고치기 시작 시각', 'PATCH', `${EVENTS}/meeting-1`, { startTime: '08:15' }),
    send('일정 고치기 날짜', 'PATCH', `${EVENTS}/meeting-1`, { startDate: '2026-05-06', endDate: '2026-05-06' }),
    send('일정 고치기 뒤집힌 날짜', 'PATCH', `${EVENTS}/meeting-1`, { startDate: '2026-05-06', endDate: '2026-05-05' }),
    send('일정 고치기 그룹 빼기', 'PATCH', `${EVENTS}/meeting-1`, { groupId: null }),
    send('종일 일정 고치기', 'PATCH', `${EVENTS}/birthday-4`, { title: '새 생일', isAllDay: true }),
    { ...send('제외한 날짜가 있는 일정 고치기', 'PATCH', `${EVENTS}/holiday-2`, { title: '긴 휴가', isAllDay: true }), ...EXCEPTIONS_KEPT },
    {
        ...send('종일 일정 제목만 고치기', 'PATCH', `${EVENTS}/holiday-2`, { title: '제목만' }),
        intended: { status: 200, reason: '보내지 않은 종일 여부를 유지' },
    },
    send('일정 고치기 없음', 'PATCH', `${EVENTS}/none`, { title: 'a' }),
    sync('동기화 바뀐 일정'),
    send('일정 지우기', 'DELETE', `${EVENTS}/weekly-3`),
    send('없는 일정 지우기', 'DELETE', `${EVENTS}/weekly-3`),
    { ...sync('동기화 지운 일정'), intended: { status: 207, reason: '같은 밀리초에 바뀐 일정을 원본만 다시 보냄' } },
    dav('PUT 새 일정', 'PUT', `${CALDAV}/default/phone-1.ics`, ICS_EVENT, { 'content-type': 'text/calendar' }),
    dav('PUT 일정 내려받기', 'GET', `${CALDAV}/default/phone-1.ics`),
    dav('PUT 고친 일정', 'PUT', `${CALDAV}/phone-1.ics`, ICS_EVENT.replace('SUMMARY:폰에서', 'SUMMARY:고친')),
    dav('PUT 종일', 'PUT', `${CALDAV}/default/day.ics`, createIcs(['UID:day', 'SUMMARY:종일', 'DTSTART;VALUE=DATE:20260901'])),
    { ...dav('PUT 제목 없음', 'PUT', `${CALDAV}/default/a.ics`, createIcs(['UID:a', 'DTSTART:20260901T000000Z'])), ...PRECISE_LOG },
    { ...dav('PUT 빈 본문', 'PUT', `${CALDAV}/default/a.ics`, ''), ...PRECISE_LOG },
    { ...dav('PUT 너무 큼', 'PUT', `${CALDAV}/default/a.ics`, 'a'.repeat(1024 * 1024 + 1)), ...PRECISE_LOG },
    { ...dav('PUT 모르는 토큰', 'PUT', '/caldav/unknown/default/a.ics', ICS_EVENT), ...PRECISE_LOG },
    dav('CalDAV 지우기', 'DELETE', `${CALDAV}/default/day.ics`),
    dav('CalDAV 없는 일정 지우기', 'DELETE', `${CALDAV}/none.ics`),
    {
        ...dav(
            'PUT 색이 있는 일정',
            'PUT',
            `${CALDAV}/default/meeting-1.ics`,
            createIcs(['UID:meeting-1@b-calendar', 'SUMMARY:고친 회의', 'DTSTART:20260504T010000Z', 'DTEND:20260504T023000Z']),
        ),
        intended: { status: 204, reason: '그룹처럼 색도 저장된 값을 유지한다' },
    },
    { ...send('그룹 만들기', 'POST', GROUPS, { name: '새 그룹', color: 'bg-red-500' }), intended: { status: 201, reason: '맨 뒤에 만든다' } },
    {
        ...send('그룹 만들기 모르는 색', 'POST', GROUPS, { name: '새 그룹', color: 'red' }),
        intended: { status: 400, reason: '정해진 색과 여섯 자리 색만 받는다' },
    },
    send('그룹 만들기 빈 이름', 'POST', GROUPS, { name: '', color: 'bg-red-500' }),
    send('그룹 바꾸기', 'PATCH', `${GROUPS}/compare-group-work`, { name: '일', color: '#123456', sortOrder: 5, isVisible: false }),
    {
        ...send('그룹 바꾸기 모르는 색', 'PATCH', `${GROUPS}/compare-group-work`, { color: 'black' }),
        intended: { status: 400, reason: '정해진 색과 여섯 자리 색만 받는다' },
    },
    send('그룹 바꾸기 없음', 'PATCH', `${GROUPS}/compare-group-admin`, { name: 'a' }),
    send('일정 있는 그룹 지우기', 'DELETE', `${GROUPS}/compare-group-work`),
    send('빈 그룹 지우기', 'DELETE', `${GROUPS}/compare-group-home`),
    send('없는 그룹 지우기', 'DELETE', `${GROUPS}/compare-group-admin`),
    send('구독 이미 있음', 'POST', SUBSCRIPTION, { name: '무시' }),
    send('구독 만들기', 'POST', SUBSCRIPTION, { name: '내 달력' }, 'other'),
    // The original extends the session here, but does not tell the browser. The new hub only does both together.
    { ...send('구독 본문 없이 만들기', 'POST', SUBSCRIPTION, undefined, 'stale'), ignoredTables: ['session'] },
    send('CalDAV 토큰 바꾸기', 'POST', `${SUBSCRIPTION}/regenerate`),
    send('ICS 토큰 바꾸기', 'POST', `${SUBSCRIPTION}/regenerate-ics`),
    dav('바꾸기 전 토큰', 'GET', '/api/calendar/ics-token-user'),
]

export const calendarSuite: CompareSuite = {
    name: 'calendar',
    cases: [...readCases, ...feedCases, ...davReadCases, ...discoveryCases, ...writeCases],
}
