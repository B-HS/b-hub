import { resolve } from 'node:path'
import { defineGolden } from '../../golden/types'

type Schema = { safeParse: (value: unknown) => { success: boolean; data?: unknown; error?: { issues: Array<{ message: string }> } } }
type Case = { schema: string; value: unknown }
/** A field with a value that is fine, and the most characters that it takes when it holds a text. */
type Field = [value: unknown, maxLength?: number]
type Shape = Record<string, Field>

const ID = '3f1a2b6c-4d5e-4f70-8a9b-0c1d2e3f4a5b'
const OTHER_ID = '8c7d6e5f-4a3b-4c2d-9e8f-1a2b3c4d5e6f'
const LINK = 'https://example.test/a?b=1#c'
const DAY = '2026-10-01'
const MESSAGE_KEY = /^(validation|error)[.]/
const OTHER_MESSAGE = 'error.invalidInput'
const MODEL_FILE = 'src/shared/trip/constants/model-example.ts'

/** Characters that only one of the two languages takes for white space. */
const [NEXT_LINE = '', WIDE_SPACE = '', BYTE_ORDER_MARK = '', NEW_LINE = '', TAB = ''] = [0x85, 0x3000, 0xfeff, 10, 9].map((code) =>
    String.fromCodePoint(code),
)

const LINKS = [
    'http://example.com/path?q=1',
    'HTTPS://EXAMPLE.com',
    'mailto:stay@example.com',
    'tel:+81-6-0000-0000',
    'javascript:alert(1)',
    ' javascript:alert(1)',
    `java${NEW_LINE}script:alert(1)`,
    'data:text/html,test',
    'file:///etc/hosts',
    'ftp://example.com',
    '//example.com',
    '/trips',
    'example.com',
    'http:example.com',
    `https://exa${NEW_LINE}mple.com/${TAB}a`,
    `${WIDE_SPACE}https://example.com `,
    'https://example.com/한글',
    'https://',
    `https://example.com/${'a'.repeat(480)}`,
    `https://example.com/${'a'.repeat(481)}`,
]
const DATES = ['2026/10/01', '2026-02-30', '2028-02-29', '2026-1-01', '2026-10-01 ', '20261-1-01', '-026-10-01', '0001-01-01', '2026-10-01T00:00:00Z']
const IDS = [
    'not-a-uuid',
    ID.toUpperCase(),
    ID.replaceAll('-', ''),
    `{${ID}}`,
    '00000000-0000-0000-0000-000000000000',
    '3f1a2b6c-4d5e-9f70-8a9b-0c1d2e3f4a5b',
    '3f1a2b6c-4d5e-4f70-7a9b-0c1d2e3f4a5b',
]
const NUMBERS = [-1, 0, 3.5, 365, 366, 10000, 10001, 1e21, '3']
const EMAILS = [
    'guest',
    'guest@example.com',
    'Guest+a@Example.co.kr',
    '.a@example.com',
    'a..b@example.com',
    'a.@example.com',
    'a@b',
    "o'neil@example.com",
    ' a@example.com',
    'á@example.com',
    `${'a'.repeat(243)}@example.com`,
    `${'a'.repeat(244)}@example.com`,
    null,
]
/** Longer texts are only tried with characters that take little room in the file. */
const MAX_WIDE_LENGTH = 120
const EMPTY = [undefined, null, '', 0, false, [], {}]

const BASICS: Shape = {
    title: ['오사카 여행 노트', 120],
    eyebrow: ['2026', 120],
    destination: ['오사카', 120],
    departureAirportCode: ['ICN'],
    startDate: [DAY],
    endDate: ['2026-10-07'],
    customNights: [6],
    customDays: [7],
    periodNote: ['6박', 200],
    disclaimer: ['확인 전', 300],
    verifiedOn: ['2026-09-01'],
    bufferPolicy: ['여유', 2000],
    bookingNote: ['예매', 2000],
    footerNote: ['끝', 2000],
}
const FLIGHT: Shape = {
    direction: ['outbound'],
    label: ['10.01 목 · 출국', 120],
    departCode: ['ICN', 8],
    departTime: ['16:10', 8],
    departTerminal: ['T1', 32],
    arriveCode: ['KIX', 8],
    arriveTime: ['17:55', 8],
    arriveTerminal: ['T2', 32],
    flightNumber: ['KE 1', 32],
    note: ['창가', 200],
}
const LODGING: Shape = {
    name: ['숙소', 160],
    nameLocal: ['ホテル', 160],
    address: ['주소', 255],
    accessNote: ['역 앞', 255],
    checkIn: ['15:00', 8],
    checkOut: ['11:00', 8],
    url: [LINK],
    note: ['조식', 255],
}
const SIDEBAR_LINK: Shape = { label: ['예매', 80], url: [LINK], description: ['공식', 200] }
const KIND: Shape = { key: ['planned', 40], label: ['계획', 40], legendLabel: ['계획 일정', 80], colorToken: ['chart-1'], bufferLabel: ['10분', 80] }
const FACT: Shape = { label: ['날씨', 80], value: ['맑음', 255] }
const ROUTE: Shape = { origin: ['난바', 120], destination: ['우메다', 120], minutes: [10], pathText: ['미도스지선', 255], formula: ['5+5', 255] }
const ITEM: Shape = { timeLabel: ['16:10', 40], title: ['출발', 200], note: ['메모', 300], bufferNote: ['여유', 80], mapQuery: ['난바역', 200] }
const NOTE: Shape = { leading: ['앞', 2000], linkLabel: ['링크', 120], linkUrl: [LINK], trailing: ['뒤', 2000] }
const DAY_FIELDS: Shape = {
    date: [DAY],
    shortLabel: ['1일차', 40],
    title: ['도착', 120],
    subtitle: ['부제', 200],
    overview: ['개요', 2000],
    planHeadline: ['계획', 255],
    planNote: ['계획 메모', 2000],
    closingHeadline: ['마무리', 255],
    closingNote: ['마무리 메모', 2000],
    morningSummary: ['아침', 120],
    afternoonSummary: ['낮', 120],
    eveningSummary: ['밤', 120],
}
const ATTACHMENT: Shape = { kind: ['image'], url: [LINK], label: ['표', 80] }
const BOOKING: Shape = {
    title: ['공장 견학', 120],
    whenLabel: ['한 달 전', 120],
    priority: ['p1'],
    linkLabel: ['예매', 120],
    linkUrl: [LINK],
    actionNote: ['바로', 200],
    planStatus: ['대기', 80],
}
const BLOCK: Shape = { kind: ['bullet'], emphasis: ['강조', 255], text: ['본문', 4000], linkLabel: ['링크', 120], linkUrl: [LINK] }
const SECTION: Shape = { title: ['교통', 120], isDefaultOpen: [true] }

const valuesOf = (shape: Shape) => Object.fromEntries(Object.entries(shape).map(([name, [value]]) => [name, value]))

/** Values that are fine, almost fine and wrong for a field. */
const variantsOf = (name: string, [value, maxLength]: Field): unknown[] => {
    if (/url$/i.test(name)) return LINKS
    if (/date$|verifiedOn/i.test(name)) return DATES
    if (/id$/i.test(name)) return IDS
    if (typeof value === 'number') return NUMBERS
    if (typeof value === 'boolean') return ['true', 1]
    if (maxLength === undefined) return ['icn', 'ZZZ', 'day_table', 'onsite', 'link', 'chart-9', ' muted']
    const [long, wide] = ['a'.repeat(maxLength), '😀'.repeat(maxLength)]
    return [
        '   ',
        `${WIDE_SPACE} 가 ${BYTE_ORDER_MARK}`,
        `${NEXT_LINE}가`,
        'ab',
        'Planned',
        'a b',
        `${long}a`,
        ` ${long} `,
        ...(maxLength > MAX_WIDE_LENGTH ? [] : [wide, `${wide}a`]),
    ]
}

const omit = (value: object, name: string) => Object.fromEntries(Object.entries(value).filter(([key]) => key !== name))

/** What every row needs, and the two numbers that only go together. */
const NEEDED =
    /^(title|destination|startDate|endDate|customNights|customDays|direction|label|departCode|departTime|arriveCode|arriveTime|name|url|key|legendLabel|value|origin|minutes|timeLabel|kindId|countryCode|date|shortLabel|isPublic|destinations)$/

/** Changes one field at a time and leaves out what is not needed, which shows the defaults as well. */
const casesOf = (schema: string, shape: Shape, wrap: (value: object) => unknown = (value) => value): Case[] => {
    const full = valuesOf(shape)
    const needed = Object.fromEntries(Object.entries(full).filter(([name]) => NEEDED.test(name)))
    const change = ([name, field]: [string, Field]) =>
        [...EMPTY, ...variantsOf(name, field)].map((value) => ({
            schema,
            value: wrap(value === undefined ? omit(needed, name) : { ...needed, [name]: value }),
        }))
    return [{ schema, value: wrap(full) }, ...Object.entries(shape).flatMap(change)]
}

const repeat = (count: number, value: unknown) => Array.from({ length: count }, () => value)

/** How many rows a list takes, and what it does with something else. */
const listCases = (schema: string, row: object, max: number, wrap: (value: unknown) => unknown = (value) => value): Case[] =>
    [[], [row, row], repeat(max, row), repeat(max + 1, row), null, {}, 'a', [null], [[]]].map((value) => ({
        schema,
        value: wrap(value),
    }))

const day = { date: DAY, shortLabel: '1일차', title: '도착' }
const kind = valuesOf(KIND)
const item = { timeLabel: '16:10', title: '출발', kindId: OTHER_ID }
const minimal = { title: '오사카', destination: '오사카', startDate: DAY, endDate: '2026-10-07' }
const listKinds = (count: number) => Array.from({ length: count }, (_, index) => ({ ...kind, key: `k${index}` }))
const withStored = (shape: Shape) => (value: object) => [{ ...value, id: ID }, omit(valuesOf(shape), 'note')]

const periodCases = ['tripBasicsFormSchema', 'tripCreateSchema'].flatMap((schema) => [
    ...[{ endDate: '2026-09-30' }, { endDate: DAY }, { endDate: '2026-09-30', customNights: 1 }, { customDays: 1 }, {}].map((change) => ({
        schema,
        value: { ...minimal, ...change, destinations: [{ countryCode: 'KR' }] },
    })),
    ...[minimal, null, []].map((value) => ({ schema, value })),
])

const kindCases = [
    { kinds: listKinds(12) },
    { kinds: listKinds(13) },
    { kinds: repeat(13, kind) },
    { kinds: [kind, { ...kind, label: '계획 2' }] },
    { kinds: [] },
    { kinds: null },
    {},
    { kinds: [kind], replacements: { [ID]: OTHER_ID } },
    { kinds: [kind], replacements: { a: OTHER_ID } },
    { kinds: [kind], replacements: { [ID]: 'a' } },
    { kinds: [kind], replacements: null },
    { kinds: [kind], replacements: [] },
].map((value) => ({ schema: 'scheduleKindsSaveSchema', value }))

const formCases = (): Case[] => [
    ...casesOf('tripBasicsFormSchema', { ...BASICS, destinations: [[{ countryCode: 'JP' }]] }),
    ...periodCases,
    ...listCases('tripCreateSchema', { countryCode: 'JP', city: '오사카' }, 20, (destinations) => ({ ...minimal, destinations })),
    ...casesOf('destinationListSchema', { countryCode: ['JP'], city: ['오사카', 80], id: [ID] }, (value) => [value]),
    ...casesOf('flightListSchema', { ...FLIGHT, id: [ID] }, (value) => [value]),
    ...listCases(
        'flightListSchema',
        { direction: 'inbound', label: 'a', departCode: 'KIX', departTime: '1', arriveCode: 'ICN', arriveTime: '2' },
        20,
    ),
    ...casesOf('lodgingListSchema', LODGING, withStored(LODGING)),
    ...listCases('lodgingListSchema', { name: '숙소' }, 20),
    ...casesOf('sidebarSchema', SIDEBAR_LINK, (value) => ({ sidebarNote: ' 예매 ', links: [value] })),
    ...listCases('sidebarSchema', { label: 'a', url: LINK }, 30, (links) => ({ links })),
    ...casesOf('sidebarSchema', { sidebarNote: ['예매 링크', 500] }, (value) => ({ ...value, links: [] })),
    ...casesOf('bookingListSchema', BOOKING, withStored(BOOKING)),
    ...listCases('bookingListSchema', { title: 'a' }, 100),
    ...casesOf('bookingListSchema', { ...ATTACHMENT, id: [ID], uploadId: [OTHER_ID] }, (value) => [{ title: 'a', attachments: [value] }]),
    ...listCases('bookingListSchema', { url: LINK }, 20, (attachments) => [{ title: 'a', attachments }]),
    ...casesOf('infoSectionListSchema', SECTION, withStored(SECTION)),
    ...listCases('infoSectionListSchema', { title: 'a' }, 50),
    ...casesOf('infoSectionListSchema', { ...BLOCK, id: [ID] }, (value) => [{ title: 'a', blocks: [value] }]),
    ...listCases('infoSectionListSchema', {}, 100, (blocks) => [{ title: 'a', blocks }]),
    ...casesOf('scheduleKindsSaveSchema', KIND, (value) => ({ kinds: [value] })),
    ...kindCases,
    ...casesOf('dayInputSchema', { ...DAY_FIELDS, id: [ID] }),
    ...casesOf('dayInputSchema', FACT, (value) => ({ ...day, facts: [value] })),
    ...listCases('dayInputSchema', { label: 'a', value: 'b' }, 50, (facts) => ({ ...day, facts })),
    ...casesOf('dayInputSchema', { ...ROUTE, id: [ID] }, (value) => ({ ...day, routes: [value] })),
    ...listCases('dayInputSchema', { origin: 'a', destination: 'b', minutes: 1 }, 100, (routes) => ({ ...day, routes })),
    ...casesOf('dayInputSchema', { ...ITEM, id: [ID], kindId: [OTHER_ID] }, (value) => ({ ...day, scheduleItems: [value] })),
    ...listCases('dayInputSchema', item, 200, (scheduleItems) => ({ ...day, scheduleItems })),
    ...casesOf('dayInputSchema', NOTE, (value) => ({ ...day, notes: [value] })),
    ...listCases('dayInputSchema', {}, 50, (notes) => ({ ...day, notes })),
    ...casesOf('shareSettingsSchema', { isPublic: [true], slug: ['osaka-2026', 64] }),
    ...EMAILS.map((email) => ({ schema: 'memberInviteSchema', value: { email, role: 'viewer' } })),
    ...['owner', 'editor', '', null].map((role) => ({ schema: 'memberInviteSchema', value: { email: 'guest@example.com', role } })),
    ...IDS.map((value) => ({ schema: 'tripIdSchema', value })),
]

const templateCases = async (): Promise<Case[]> => {
    const { MODEL_EXAMPLE_TRIP_TEMPLATE: model } = await import(resolve(process.cwd(), MODEL_FILE))
    const schema = 'tripTemplateSchema'
    const small = { ...minimal, scheduleKinds: [kind] }
    const withItems = (scheduleItems: unknown) => ({ ...small, days: [{ ...day, scheduleItems }] })
    const changes = [
        {},
        { scheduleKinds: [] },
        { scheduleKinds: null },
        { scheduleKinds: [kind, kind] },
        { scheduleKinds: listKinds(30) },
        { scheduleKinds: listKinds(31) },
        { startDate: '' },
        { endDate: '2026-09-30' },
        { verifiedOn: '' },
        { customDays: 1 },
        { customDays: 1, scheduleKinds: [kind, kind] },
        { sidebarNote: 'a'.repeat(501) },
        { departureAirportCode: 'ZZZ' },
        { ownerId: 'a', extra: 1 },
    ]
    return [
        { schema, value: model },
        ...changes.map((change) => ({ schema, value: { ...small, ...change } })),
        ...[null, [], 42, { title: '제목만 있는 JSON' }, minimal].map((value) => ({ schema, value })),
        ...casesOf(schema, { ...ITEM, kind: ['planned', 40] }, (value) => withItems([value])),
        { schema, value: withItems([{ timeLabel: 'a', title: 'b', kind: 'unknown' }]) },
        ...listCases(schema, { countryCode: 'JP' }, 20, (destinations) => ({ ...small, destinations })),
        ...listCases(schema, { url: LINK }, 20, (attachments) => ({ ...small, bookings: [{ title: 'a', attachments }] })),
        ...listCases(schema, {}, 100, (blocks) => ({ ...small, infoSections: [{ title: 'a', blocks }] })),
        ...listCases(schema, { date: DAY, shortLabel: 'a', title: 'b' }, 100, (days) => ({ ...small, days })),
    ]
}

/** Only sentences of the site are the same in both. All others say the same to the visitor. */
const readWith = (schema: Schema | undefined, value: unknown) => {
    const result = schema?.safeParse(value)
    if (!result) throw new Error('해당하는 규칙이 없습니다')
    if (result.success) return { value: result.data }
    const message = result.error?.issues[0]?.message ?? ''
    return { issue: MESSAGE_KEY.test(message) ? message : OTHER_MESSAGE }
}

export const TRIP_CONTENT_GOLDEN = [
    defineGolden<Case>({
        name: 'forms',
        file: 'src/entities/trip/trip/trip.validate.ts',
        inputs: formCases,
        call: (exports, { schema, value }) => readWith(exports[schema] as Schema | undefined, value),
    }),
    defineGolden<Case>({
        name: 'templates',
        file: 'src/shared/trip/lib/trip-template.ts',
        inputs: templateCases,
        call: (exports, { schema, value }) => readWith(exports[schema] as Schema | undefined, value),
    }),
    defineGolden<string>({
        name: 'default-kinds',
        file: 'src/shared/trip/constants/trip.ts',
        inputs: () => ['ko', 'en', 'ja', 'fr', ''],
        call: ({ getDefaultScheduleKinds }, locale) => getDefaultScheduleKinds?.(locale),
    }),
    defineGolden<string>({
        name: 'date-range',
        file: 'src/entities/trip/trip/explore-date-range.ts',
        inputs: () => ['2026-09-10', '2026-09-07', '2026-09-13', '2026-10-01', '2026-01-15', '2028-02-05', '2026-12-31', '2027-01-01'],
        call: ({ weekRange, monthRange }, today) => [weekRange?.(today), monthRange?.(today)],
    }),
    defineGolden<string>({
        name: 'places',
        file: 'src/shared/trip/constants/countries.ts',
        inputs: () => ['countries', 'airports'],
        call: async ({ COUNTRY_CODES }, name) => {
            if (name === 'countries') return COUNTRY_CODES
            const { AIRPORT_CODES } = await import(resolve(process.cwd(), 'src/shared/trip/constants/airports.ts'))
            return AIRPORT_CODES
        },
    }),
    defineGolden<string[]>({
        name: 'name-order',
        file: 'src/entities/trip/trip/trip.role.ts',
        inputs: () => [
            [
                '나비',
                'bob',
                'Bob',
                'alice',
                'Álvaro',
                'alvaro',
                '가나',
                '김 철수',
                '김철수',
                'ゆき',
                'ユキ',
                '山田',
                'Zoe',
                'zoe',
                '10',
                '9',
                '_a',
                '-b',
                'éclair',
                'eclair',
                'a b',
                'ab',
            ],
        ],
        call: (_, names) => names.toSorted((left, right) => left.localeCompare(right)),
    }),
]
