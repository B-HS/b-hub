import type { CapturedResponse, CompareCase, CompareSuite, Normalizer, RequestSpec, Saved } from '../../../types'

const TRIP_ACTIONS = 'src/entities/trip/trip/trip.action.ts'
const UNKNOWN_ID = '3f1a2b6c-4d5e-4f70-8a9b-0c1d2e3f4a5b'
const TOKENS_PATH = '/api/developer-tokens'
const TRIPS_PATH = '/api/v1/trips'
const MAX_BODY_BYTES = 1024 * 1024
const MAX_WRITES = 20

/** Tokens are made up. What is stored about them comes from the token itself. */
const TOKEN_VALUES: Normalizer[] = [
    { pattern: /trip_pat_[A-Za-z0-9_-]{43}/g, label: 'token' },
    { pattern: /trip_pat_[A-Za-z0-9_-]{8}(?![A-Za-z0-9_-])/g, label: 'prefix' },
    { pattern: /(?<="token_hash":")[0-9a-f]{64}/g, label: 'hash' },
    { pattern: /(?<="token_last4":")[^"]+/g, label: 'last4' },
]
/** The end of a token on its own. One header of the hub has as many letters. */
const LAST_CHARACTERS: Normalizer = { pattern: /^(?!DENY$)[A-Za-z0-9_-]{4}$/, label: 'last4' }
/** The path is a part of this hash, and each server gives a trip an identifier of its own. */
const REQUEST_HASH: Normalizer = { pattern: /(?<="request_hash":")[0-9a-f]{64}/g, label: 'request' }
/** The original answers with a sentence of its library where it has none itself. Programs were only promised the code. */
const LIBRARY_MESSAGE: Normalizer = { pattern: /^(?:(?:Invalid|Too) .*|error\.invalidInput)$/, label: 'message' }

/** The new hub reads each table of a trip with a query of its own, all of them in one snapshot. */
const DETAIL_STATEMENTS = { count: 14, reason: '표마다 따로 읽는다' }
const LIST_STATEMENTS = { count: 2, reason: '목적지와 항공편을 따로 읽는다' }
const ROW_STATEMENTS = { count: 1, reason: '행마다 따로 넣는다' }

type Case = CompareCase<string>
type Call = Omit<RequestSpec<string>, 'path'> & {
    /** Whose token the request has. An empty one sends none. */
    token?: string
    key?: string
    path?: string
}

const readData = ({ body }: CapturedResponse) => JSON.parse(body).data ?? {}
const readHeader = ({ headers }: CapturedResponse, name: string) => headers.find(([header]) => header === name)?.[1] ?? ''
const saveTrip = (name: string) => (response: CapturedResponse) => ({ [name]: String(readData(response).id ?? '') })
const saveTag = (name: string) => (response: CapturedResponse) => ({ [name]: readHeader(response, 'etag') })

const call = (name: string, toCall: Call | ((saved: Saved) => Call), more: Partial<Case> = {}): Case => ({
    name,
    ...more,
    normalize: [...TOKEN_VALUES, ...(more.normalize ?? [])],
    request: (saved) => {
        const { token = 'main', key, path = TRIPS_PATH, headers, ...rest } = typeof toCall === 'function' ? toCall(saved) : toCall
        return {
            ...rest,
            path,
            headers: {
                ...(token && { authorization: `Bearer ${saved[token] ?? token}` }),
                ...(key !== undefined && { 'idempotency-key': key }),
                ...headers,
            },
        }
    },
})

const issue = (name: string, json: unknown, save?: string, actor = 'owner'): Case =>
    call(
        `토큰 ${name}`,
        { token: '', path: TOKENS_PATH, method: 'POST', json, actor },
        {
            normalize: [LIBRARY_MESSAGE, LAST_CHARACTERS],
            ...(save && { save: (response) => ({ [save]: readData(response).token ?? '', [`${save}.id`]: readData(response).id ?? '' }) }),
        },
    )
const listTokens = (name: string, actor?: string): Case => call(name, { token: '', path: TOKENS_PATH, actor }, { normalize: [LAST_CHARACTERS] })
const revoke = (name: string, token: string, actor?: string): Case =>
    call(name, (saved) => ({ token: '', path: `${TOKENS_PATH}/${saved[`${token}.id`]}`, method: 'DELETE', actor }))

const BASICS = {
    title: ' 도쿄 여행 ',
    destination: 'Tokyo, Japan',
    startDate: '2026-04-01',
    endDate: '2026-04-03',
    destinations: [{ countryCode: 'JP', city: '도쿄' }, { countryCode: 'KR' }],
}
const DAY = { date: '2026-04-01', shortLabel: '1일차', title: '도착' }
const KIND = { key: 'planned', label: '계획', legendLabel: '계획 일정' }
const TEMPLATE = {
    ...BASICS,
    departureAirportCode: 'ICN',
    customNights: 2,
    customDays: 3,
    verifiedOn: '2026-03-01',
    sidebarNote: '안내',
    flights: [{ direction: 'outbound', label: 'A', departCode: 'ICN', departTime: '09:00', arriveCode: 'NRT', arriveTime: '11:00' }],
    lodgings: [{ name: '숙소', url: 'https://example.test/stay' }],
    sidebarLinks: [{ label: '예매', url: 'mailto:a@example.test' }],
    scheduleKinds: [KIND, { ...KIND, key: 'target', colorToken: 'warning' }],
    days: [
        {
            ...DAY,
            facts: [{ label: 'a', value: 'b' }],
            routes: [{ origin: 'a', destination: 'b', minutes: 5 }],
            scheduleItems: [
                { timeLabel: '9', title: 'c', kind: 'target' },
                { timeLabel: '10', title: 'd' },
            ],
            notes: [{ leading: 'd', linkUrl: 'https://example.test' }],
        },
        { ...DAY, date: '2026-04-02', shortLabel: '2일차' },
    ],
    bookings: [
        {
            title: '예매',
            priority: 'onsite',
            attachments: [{ url: 'https://example.test/a' }, { kind: 'image', url: 'https://example.test/b', label: '표' }],
        },
    ],
    infoSections: [{ title: '교통', isDefaultOpen: true, blocks: [{ text: 'a' }, { kind: 'bullet', text: 'b' }] }],
}

const create = (name: string, key: string, json: unknown, token = 'main', save?: Case['save']) =>
    call(`만들기 ${name}`, { method: 'POST', key, json, token }, { save, normalize: [LIBRARY_MESSAGE], extraStatements: ROW_STATEMENTS })
const createFrom = (name: string, body: string | undefined, key = 'raw', headers: Record<string, string> = {}) =>
    call(`만들기 ${name}`, { method: 'POST', key, body, token: 'second', headers }, { normalize: [LIBRARY_MESSAGE] })

type Change = {
    trip?: string
    token?: string
    key?: string
    confirmation?: string
    /** Names a tag that was saved, or is the tag itself. */
    tag?: string
    json?: unknown
    save?: Case['save']
}

/** Replaces a trip, or removes it without a body. */
const change = (name: string, { trip = 'trip', token = 'main', key = 'refused', confirmation, tag, json, save }: Change) =>
    call(
        name,
        (saved) => ({
            method: json === undefined ? 'DELETE' : 'PUT',
            path: `${TRIPS_PATH}/${saved[trip] ?? trip}`,
            token,
            key,
            json,
            headers: {
                ...(confirmation !== undefined && { 'x-trip-confirm': confirmation }),
                ...(tag !== undefined && { 'if-match': saved[tag] ?? tag }),
            },
        }),
        { save, normalize: [REQUEST_HASH, LIBRARY_MESSAGE] },
    )
const show = (name: string, trip: string, token = 'main', save?: Case['save']) =>
    call(name, (saved) => ({ path: `${TRIPS_PATH}/${saved[trip] ?? trip}`, token }), { save, extraStatements: DETAIL_STATEMENTS })
const list = (name: string, query = '', token = 'main') =>
    call(`목록 ${name}`, { path: `${TRIPS_PATH}${query}`, token }, { extraStatements: LIST_STATEMENTS })

/** Sends back what a program was shown. */
const sendBack = call(
    '받은 그대로 교체',
    (saved) => ({
        method: 'PUT',
        path: `${TRIPS_PATH}/${saved.trip}`,
        key: 'back',
        token: 'second',
        body: saved.detail,
        headers: { 'x-trip-confirm': 'replace', 'if-match': saved.tag ?? '' },
    }),
    { save: saveTag('tag'), normalize: [REQUEST_HASH] },
)

const inviteOther = (role: string): Case => ({
    name: `${role} 로 초대`,
    request: ({ trip = '' }) => ({
        action: { file: TRIP_ACTIONS, name: 'inviteMemberAction', args: [trip, { email: 'other@example.test', role }] },
        path: `/api/trips/${trip}/members`,
        actor: 'owner',
        rust: { method: 'POST', json: { email: 'other@example.test', role } },
    }),
})

const ALL_SCOPES = ['trips:read', 'trips:write', 'token:inspect']

const tokenCases: Case[] = [
    listTokens('비로그인의 토큰 목록'),
    listTokens('빈 토큰 목록', 'owner'),
    issue('비로그인', { label: 'CI', scopes: ALL_SCOPES }, undefined, ''),
    issue('만들기', { label: ' CI ', scopes: [...ALL_SCOPES, 'trips:read'] }, 'main'),
    listTokens('토큰 목록', 'owner'),
    issue('기한', { label: '둘째', scopes: ALL_SCOPES, expiresAt: '2036-01-01T23:59:59.1239Z' }, 'second'),
    issue('셋째', { label: '셋째', scopes: ALL_SCOPES, expiresAt: null }, 'third'),
    issue('읽기', { label: 'read', scopes: ['trips:read'] }, 'reader'),
    issue('쓰기', { label: 'write', scopes: ['trips:write'] }, 'writer'),
    issue('확인', { label: 'inspect', scopes: ['token:inspect'] }, 'inspector'),
    issue('남의 것', { label: 'other', scopes: ALL_SCOPES }, 'other', 'other'),
    issue('폐기할 것', { label: 'gone', scopes: ALL_SCOPES }, 'gone'),
    ...[
        { label: ' ', scopes: ALL_SCOPES },
        { label: 'a'.repeat(81), scopes: ALL_SCOPES },
        { scopes: ALL_SCOPES },
        { label: 'a' },
        { label: 'a', scopes: [] },
        { label: 'a', scopes: [1] },
        { label: 'a', scopes: ['admin'] },
        { label: 'a', scopes: ['admin'], expiresAt: 'soon' },
        { label: 'a', scopes: ALL_SCOPES, expiresAt: '2020-01-01T00:00:00Z' },
        { label: 'a', scopes: ALL_SCOPES, expiresAt: '2036-01-01T00:00:00+09:00' },
        { label: 'a', scopes: ALL_SCOPES, expiresAt: '2036-02-30T00:00:00Z' },
        { label: 'a', scopes: ALL_SCOPES, expiresAt: '2036-01-01' },
        { label: 'a', scopes: ALL_SCOPES, expiresAt: '2036-01-01T00:00Z' },
        [],
        null,
    ].map((input) => issue(`틀린 ${JSON.stringify(input).slice(0, 90)}`, input)),
    call('토큰 틀린 JSON', {
        token: '',
        path: TOKENS_PATH,
        method: 'POST',
        body: '{',
        actor: 'owner',
        headers: { 'content-type': 'application/json' },
    }),
    revoke('남의 토큰 폐기', 'gone', 'other'),
    revoke('비로그인으로 폐기', 'gone', ''),
    revoke('토큰 폐기', 'gone', 'owner'),
    revoke('다시 폐기', 'gone', 'owner'),
    ...['main', 'inspector', 'gone', 'trip_pat_unknown', ''].map((token) =>
        call(`토큰 확인 '${token}'`, { path: '/api/v1/token', token }, { normalize: [LAST_CHARACTERS] }),
    ),
    call('확인할 권한이 없는 토큰', { path: '/api/v1/token', token: 'reader' }),
    ...['bearer :token', 'BEARER :token', 'Basic :token', 'Bearer  :token', 'Bearer :token x', ':token', 'Bearer other_token'].map((form) =>
        call(`머리글 '${form}'`, (saved) => ({ token: '', headers: { authorization: form.replace(':token', saved.second ?? '') } })),
    ),
    call('쿠키만 있는 요청', { token: '', actor: 'owner' }),
]

const createCases: Case[] = [
    list('빈 것'),
    list('빈 것의 뒤쪽', '?page=9&page_size=10'),
    create('권한 없이', '', 1, 'reader'),
    call('만들기 키 없이', { method: 'POST', json: BASICS }),
    create('빈 키', ' ', BASICS),
    create('긴 키', 'k'.repeat(256), BASICS),
    create('기본 정보', 'basics', BASICS, 'main', saveTrip('basics')),
    create('같은 키', ' basics ', BASICS),
    create('같은 키의 다른 대소문자', 'BASICS', BASICS),
    create('같은 키의 다른 내용', 'basics', { ...BASICS, title: '다른 여행' }),
    create(
        '다른 토큰의 같은 키',
        'basics',
        { ...BASICS, title: '남의 여행', startDate: '2026-05-01', endDate: '2026-05-02' },
        'other',
        saveTrip('theirs'),
    ),
    show('기본 정보의 상세', 'basics'),
    create('템플릿', 'template', { ...TEMPLATE, startDate: '2026-06-01', endDate: '2026-05-01', unknown: 1 }, 'main', saveTrip('trip')),
    create('빈 날짜의 템플릿', 'days', { ...BASICS, startDate: '2026-07-01', endDate: '2026-07-02', days: [] }),
    ...[
        null,
        1,
        'text',
        [],
        {},
        { ...BASICS, title: '' },
        { ...BASICS, endDate: '2026-03-01' },
        { ...BASICS, startDate: '' },
        { ...BASICS, destinations: [] },
        { ...BASICS, customNights: 1 },
        { ...TEMPLATE, destinations: undefined },
        { ...TEMPLATE, destinations: [] },
        { ...TEMPLATE, scheduleKinds: [KIND] },
        { ...TEMPLATE, scheduleKinds: [KIND, KIND] },
        { ...TEMPLATE, sidebarLinks: [{ label: 'a', url: 'javascript:alert(1)' }] },
    ].map((input, index) => create(`틀린 ${index} ${JSON.stringify(input).slice(0, 40)}`, 'wrong', input, 'writer')),
    ...[undefined, '', '{', '{"a":1} x'].map((body) => createFrom(`JSON 이 아닌 '${body}'`, body)),
    createFrom('너무 큰 것', 'x'.repeat(MAX_BODY_BYTES + 1)),
    createFrom(
        '숫자의 모양',
        `{"title":"a","destination":"b","startDate":"2026-01-01","endDate":"2026-01-02","customNights":2.0,"customDays":3e0,"x":{"b":1,"2":1E3,"1":0.1},"destinations":[{"countryCode":"JP"}]}`,
    ),
    createFrom(
        '같은 숫자의 다른 모양',
        ` {"title":"a", "destination":"b","startDate":"2026-01-01","endDate":"2026-01-02","customNights":2,"customDays":3,"x":{"1":1e-1,"2":1000,"b":1.0},"destinations":[{"countryCode":"JP"}]}`,
    ),
    createFrom(
        '순서만 다른 내용',
        `{"destination":"b","title":"a","startDate":"2026-01-01","endDate":"2026-01-02","customNights":2,"customDays":3,"x":{"1":0.1,"2":1000,"b":1},"destinations":[{"countryCode":"JP"}]}`,
    ),
    createFrom('형식을 적지 않은 것', JSON.stringify(BASICS), 'plain', { 'content-type': 'text/plain' }),
]

const listCases: Case[] = [
    list(''),
    ...['?page=1&page_size=2', '?page=2&page_size=2', '?page=99&page_size=2', '?page=1&page=a', '?page=%31', '?other=1'].map((query) =>
        list(query, query),
    ),
    ...['?page=0', '?page=01', '?page=1.0', '?page=', '?page=1000001', '?page=1000000', '?page_size=0', '?page_size=101', '?page_size=100'].map(
        (query) => list(query, query),
    ),
    list('권한 없이', '', 'writer'),
    list('남의 것', '', 'other'),
    call('목록 HEAD', { method: 'HEAD' }, { extraStatements: LIST_STATEMENTS }),
]

const changeCases: Case[] = [
    show('템플릿의 상세', 'trip', 'main', (response) => ({ tag: readHeader(response, 'etag'), detail: JSON.stringify(readData(response)) })),
    show('남의 상세', 'trip', 'other'),
    show('없는 상세', UNKNOWN_ID),
    show('id 가 아닌 상세', 'a'),
    show('권한 없는 상세', 'trip', 'writer'),
    inviteOther('editor'),
    show('편집자의 상세', 'trip', 'other'),
    show('초대한 뒤의 상세', 'trip', 'main', saveTag('tag')),
    ...[TEMPLATE, undefined].flatMap((json) => {
        const [kind, confirmation] = json ? ['교체', 'replace'] : ['삭제', 'delete']
        const token = 'third'
        return [
            change(`권한 없는 ${kind}`, { json, token: 'reader' }),
            change(`키 없는 ${kind}`, { json, token, key: '' }),
            change(`확인 없는 ${kind}`, { json, token, trip: UNKNOWN_ID }),
            change(`틀린 확인의 ${kind}`, { json, token, confirmation: 'yes', tag: 'tag' }),
            change(`없는 여행의 ${kind}`, { json, token, trip: UNKNOWN_ID, confirmation }),
            change(`편집자의 ${kind}`, { json, token: 'other', confirmation, tag: 'tag' }),
            change(`남의 여행의 ${kind}`, { json, token, trip: 'theirs', confirmation, tag: 'tag' }),
            change(`If-Match 없는 ${kind}`, { json, token, confirmation }),
            change(`지난 ETag 의 ${kind}`, { json, token, confirmation, tag: '"old"' }),
        ]
    }),
    change('틀린 내용의 교체', { json: {}, confirmation: 'replace', tag: 'tag' }),
    change('목적지 없는 교체', { json: { ...TEMPLATE, destinations: [] }, confirmation: 'replace', tag: 'tag' }),
    change('틀린 날짜의 교체', { json: { ...TEMPLATE, startDate: 'x' }, confirmation: 'replace', tag: 'tag' }),
    change('교체', {
        json: { ...TEMPLATE, title: '바꾼 여행', bookings: [] },
        key: 'replace',
        confirmation: ' Replace ',
        tag: 'tag',
        save: saveTag('next'),
    }),
    change('다시 보낸 교체', { json: { ...TEMPLATE, title: '바꾼 여행', bookings: [] }, key: 'replace' }),
    change('같은 키의 다른 교체', { json: TEMPLATE, key: 'replace', confirmation: 'replace', tag: 'next' }),
    change('앞의 ETag 로 교체', { json: TEMPLATE, key: 'late', confirmation: 'replace', tag: 'tag' }),
    show('교체한 상세', 'trip', 'main', (response) => ({ tag: readHeader(response, 'etag'), detail: JSON.stringify(readData(response)) })),
    sendBack,
    show('되돌려 보낸 상세', 'trip'),
    change('삭제', { key: 'remove', token: 'second', confirmation: 'DELETE', tag: 'tag' }),
    change('다시 보낸 삭제', { key: 'remove', token: 'second' }),
    show('지운 상세', 'trip'),
    list('지운 뒤'),
]

/** Requests count even though they are refused. The last one is one too many. */
const limitCases: Case[] = [
    issue('한도', { label: 'limit', scopes: ALL_SCOPES }, 'limited'),
    ...Array.from({ length: MAX_WRITES + 1 }, (_, index) =>
        call(`한도 ${index}`, { method: 'POST', token: 'limited' }, { normalize: [{ pattern: /(?<="request_count":)\d+/g, label: 'count' }] }),
    ),
    list('한도와 따로 세는 것', '', 'limited'),
]

const otherCases: Case[] = [
    call('명세', { token: '', path: '/api/v1/openapi.json' }),
    { ...call('없는 메서드', { method: 'PATCH' }), intended: { status: 405, reason: '원본은 본문이 없다' } },
]

export const developerApiSuite: CompareSuite<string> = {
    name: 'developer-api',
    cases: [...tokenCases, ...createCases, ...listCases, ...changeCases, ...limitCases, ...otherCases],
}
