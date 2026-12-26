import { defineGolden } from '../../golden/types'

const SCHEDULE_FILE = 'src/shared/luck/lib/episode-schedule.ts'
const EPISODE = 1210
/** Where a value that was refused is, in the text that the original throws. */
const REFUSED_PLACE = /→ at (\S+)$/gm
const JSON_FAILURE = 'SyntaxError'

const DRAW = {
    ltEpsd: EPISODE,
    ltRflYmd: '20260207',
    ...{ tm1WnNo: 1, tm2WnNo: 7, tm3WnNo: 9, tm4WnNo: 17, tm5WnNo: 27, tm6WnNo: 38, bnsWnNo: 31 },
    ...{ rnk1WnNope: 24, rnk1WnAmt: 1_102_298_407, rnk1SumWnAmt: 26_455_161_768 },
    ...{ rnk2WnNope: 153, rnk2WnAmt: 28_818_259, rnk2SumWnAmt: 4_409_193_627 },
    ...{ rnk3WnNope: 4649, rnk3WnAmt: 948_418, rnk3SumWnAmt: 4_409_195_282 },
    ...{ rnk4WnNope: 211_663, rnk4WnAmt: 50_000, rnk4SumWnAmt: 10_583_150_000 },
    ...{ rnk5WnNope: 3_139_766, rnk5WnAmt: 5000, rnk5SumWnAmt: 15_698_830_000 },
    ...{ wholEpsdSumNtslAmt: 123_111_058_000, rlvtEpsdSumNtslAmt: 123_111_058_000 },
    ...{ winType0: 0, winType1: 20, winType2: 2, winType3: 2, sumWnNope: 3_356_255, gmSqNo: 1 },
}

const listed = (...items: unknown[]) => JSON.stringify({ data: { list: items } })
/** Writes a value the way it is given, because `1.0` and `1` are the same once they were read. */
const written = (name: keyof typeof DRAW, text: string) => listed({ ...DRAW, [name]: '@' }).replace('"@"', () => text)
const without = (...names: string[]) => listed(Object.fromEntries(Object.entries(DRAW).filter(([name]) => !names.includes(name))))

const NUMBER_TEXTS = [
    ...['0', '-0', '1.0', '1e1', '1.5', '-1', 'null', 'true', '[7]', '{}'],
    ...['""', '" "', '"7"', '"007"', '"+7"', '"-7"', '"7.0"', '" 7"', '"7\\n"', '"٧"'],
]
const LARGE_TEXTS = ['9007199254740991', '9007199254740992', '1e21', '"9007199254740991"', '"9007199254740992"', '"9007199254740993"']

const ANSWERS = [
    ...['{}', '{"data":null}', '{"data":{}}', '{"data":{"list":null}}', '{"data":{"list":[]}}', '{"data":{"list":[],"total":1},"more":1}'],
    ...['null', '[]', '1', '"text"', '{"data":[]}', '{"data":1}', '{"data":{"list":{}}}', '{"data":{"list":"text"}}'],
    ...['', '<html></html>', '{"data":', ' {"data":null}\n', '{"data":null} more'],
    listed(DRAW),
    listed({ ...DRAW, ltEpsd: EPISODE - 1 }),
    listed({ ...DRAW, ltEpsd: EPISODE - 1 }, DRAW),
    listed(null, 1, 'text', [], {}, { ltEpsd: null }, { ltEpsd: 'text' }, DRAW),
    listed(DRAW, { ...DRAW, tm1WnNo: 2 }),
    listed({ ...DRAW, tm1WnNo: 46 }, DRAW),
    listed({ ltEpsd: EPISODE }),
    ...['"1210"', '"01210"', '1210.0', '12.1e2', '1210.5', '" 1210"', '"1210.0"'].map((text) => written('ltEpsd', text)),
    ...['20260207', '20260207.0', '"2026-02-07"', '"260207"', '260207', '"20260207\\n"', '"２０２６０２０７"', '"99999999"', 'null', '""'].map(
        (text) => written('ltRflYmd', text),
    ),
    ...['0', '1', '45', '46', '"45"', '"0"', '45.0'].map((text) => written('tm1WnNo', text)),
    ...NUMBER_TEXTS.flatMap((text) => [written('rnk1WnNope', text), written('winType0', text)]),
    ...[...NUMBER_TEXTS, ...LARGE_TEXTS].map((text) => written('rnk1SumWnAmt', text)),
    without('winType0', 'winType1', 'winType2', 'winType3', 'sumWnNope', 'gmSqNo'),
    without('rnk1WnAmt', 'bnsWnNo', 'rlvtEpsdSumNtslAmt'),
]

const BROKEN_BYTE = 0xff
const BYTE_ORDER_MARK = '\u{feff}'
const encode = (text: string) => [...new TextEncoder().encode(text)]
/** Answers that are no proper text, or that have a mark which is dropped at the start. */
const BYTE_ANSWERS = [
    ...['', BYTE_ORDER_MARK, BYTE_ORDER_MARK.repeat(2)].map((start) => encode(`${start}{"data":null}`)),
    encode(`{"data":${BYTE_ORDER_MARK}null}`),
    [...encode('{"data":null,"name":"'), BROKEN_BYTE, ...encode('"}')],
    [...encode('{"data":null,"name":"'), ...encode('가').slice(0, 2), ...encode('"}')],
    [...encode('{"data":null}'), BROKEN_BYTE],
]

type Client = { fetchResult: (episode: number) => Promise<unknown> }

const readAnswer = async (createClient: ((fetch: () => Promise<Response>) => unknown) | undefined, body: string | Uint8Array<ArrayBuffer>) => {
    const client = createClient?.(async () => new Response(body)) as Client
    try {
        return { result: await client.fetchResult(EPISODE) }
    } catch (error) {
        if (!(error instanceof Error)) throw error
        if (error.name === JSON_FAILURE) return { isJson: false }
        return { refused: [...error.message.matchAll(REFUSED_PLACE)].map(([, place]) => place) }
    }
}

export const LUCK_GOLDEN = [
    defineGolden({
        name: 'latest-episode',
        file: SCHEDULE_FILE,
        // A result counts from 22:00 in Seoul on a Saturday.
        inputs: () => [
            '1970-01-01T00:00:00.000Z',
            '2002-11-30T12:59:59.999Z',
            '2002-11-30T13:00:00.000Z',
            '2002-12-07T12:59:59.999Z',
            '2002-12-07T13:00:00.000Z',
            '2026-12-26T12:59:59.999Z',
            '2026-12-26T13:00:00.000Z',
            '2027-01-01T00:00:00.000Z',
        ],
        call: ({ getLatestEpisode }, now) => getLatestEpisode?.(new Date(now)),
    }),
    defineGolden({
        name: 'draw-date',
        file: SCHEDULE_FILE,
        inputs: () => [1, 2, 4, 5, 1000, 1256, 9999],
        call: ({ getDrawDate }, episode) => getDrawDate?.(episode),
    }),
    defineGolden({
        name: 'draw-started',
        file: SCHEDULE_FILE,
        inputs: () => [
            { episode: 1, now: '2002-12-07T10:59:59.999Z' },
            { episode: 1, now: '2002-12-07T11:00:00.000Z' },
            { episode: 1255, now: '2026-12-19T10:59:59.999Z' },
            { episode: 1255, now: '2026-12-19T11:00:00.000Z' },
            { episode: 1256, now: '2026-12-19T13:00:00.000Z' },
            { episode: 9999, now: '2026-12-19T13:00:00.000Z' },
        ],
        call: ({ hasDrawStarted }, { episode, now }) => hasDrawStarted?.(episode, new Date(now)),
    }),
    defineGolden({
        name: 'lottery-answer',
        file: 'src/entities/luck/dhlottery-client.ts',
        inputs: () => ANSWERS,
        call: ({ createDhlotteryClient }, body) => readAnswer(createDhlotteryClient, body),
    }),
    defineGolden({
        name: 'lottery-bytes',
        file: 'src/entities/luck/dhlottery-client.ts',
        inputs: () => BYTE_ANSWERS,
        call: ({ createDhlotteryClient }, bytes) => readAnswer(createDhlotteryClient, new Uint8Array(bytes)),
    }),
]
