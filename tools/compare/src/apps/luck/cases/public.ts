import type { CapturedResponse, CompareCase, CompareSuite } from '../../../types'

const DRAW = {
    ltEpsd: 3,
    ltRflYmd: '20021221',
    ...{ tm1WnNo: 11, tm2WnNo: 16, tm3WnNo: 19, tm4WnNo: 21, tm5WnNo: 27, tm6WnNo: 31, bnsWnNo: 30 },
    ...{ rnk1WnNope: 1, rnk1WnAmt: '2000000000', rnk1SumWnAmt: 2_000_000_000 },
    ...{ rnk2WnNope: 0, rnk2WnAmt: 0, rnk2SumWnAmt: 0 },
    ...{ rnk3WnNope: 139, rnk3WnAmt: 1_174_100, rnk3SumWnAmt: 163_199_900 },
    ...{ rnk4WnNope: 5940, rnk4WnAmt: 54_900, rnk4SumWnAmt: 326_106_000 },
    ...{ rnk5WnNope: 93_208, rnk5WnAmt: 10_000, rnk5SumWnAmt: 932_080_000 },
    ...{ wholEpsdSumNtslAmt: 4_729_342_000, rlvtEpsdSumNtslAmt: 0 },
    ...{ winType0: '', winType1: 1, winType2: 0, winType3: 0, sumWnNope: 99_288, gmSqNo: 3 },
}

/**
 * The site keeps the addresses that everybody knows and asks the new hub for what they show. It decides about caches and other sites, so those
 * headers are not compared.
 */
const readData =
    (read: (data: Record<string, unknown>) => unknown) =>
    ({ body, headers, ...response }: CapturedResponse): CapturedResponse => ({
        ...response,
        headers: headers.filter(([name]) => name !== 'cache-control'),
        body: response.status === OK_STATUS ? JSON.stringify(read(JSON.parse(body).data)) : body,
    })
const OK_STATUS = 200
const OF_SITE: Partial<CompareCase<string>> = {
    omissions: ['header access-control-allow-origin', 'header cache-control'],
    additions: ['header x-ratelimit-limit', 'header x-ratelimit-remaining'],
}
const NUMBERS_REASON = '숫자를 읽는 일은 단일 앱이 하고, hub 는 틀린 값을 거절한다'

const list = (query: string, more: Partial<CompareCase<string>> = {}): CompareCase<string> => ({
    name: `/api/episodes${query}`,
    request: { path: `/api/episodes${query}`, rust: { path: `/api/luck/episodes${query}` } },
    readHubAnswer: readData((data) => data),
    ...OF_SITE,
    ...more,
})
const show = (episode: string, more: Partial<CompareCase<string>> = {}): CompareCase<string> => ({
    name: `/api/lotto/${episode}`,
    request: { path: `/api/lotto/${episode}`, rust: { path: `/api/luck/results/${episode}` } },
    readHubAnswer: readData(({ result }) => result),
    ...OF_SITE,
    ...more,
})

export const publicSuite: CompareSuite<string> = {
    name: 'public',
    upstream: [{ match: /srchLtEpsd=3$/, body: JSON.stringify({ data: { list: [DRAW] } }) }],
    cases: [
        list(''),
        list('?limit=1&offset=1'),
        list('?limit=0&offset=abc', { intended: { status: 400, reason: NUMBERS_REASON } }),
        show('1'),
        show('2'),
        // The first request gets the result from the lottery and stores it, the second one finds it.
        show('3'),
        show('3', { name: '저장한 회차' }),
        show('4', { intended: { status: 200, reason: '결과가 없는 회차는 실패가 아니라 null 이다' } }),
        show('0'),
        show('%31'),
        show('99999'),
    ],
}
