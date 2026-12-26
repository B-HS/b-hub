import type { CompareCase, CompareSuite } from '../../../types'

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

const get = (path: string): CompareCase<string> => ({ name: path, request: { path } })

export const publicSuite: CompareSuite<string> = {
    name: 'public',
    upstream: [{ match: /srchLtEpsd=3$/, body: JSON.stringify({ data: { list: [DRAW] } }) }],
    cases: [
        get('/api/episodes'),
        get('/api/episodes?limit=1&offset=1'),
        get('/api/episodes?limit=0&offset=abc'),
        get('/api/lotto/1'),
        get('/api/lotto/2'),
        // The first request gets the result from the lottery and stores it, the second one finds it.
        get('/api/lotto/3'),
        { ...get('/api/lotto/3'), name: '저장한 회차' },
        get('/api/lotto/4'),
        get('/api/lotto/0'),
        get('/api/lotto/%31'),
        get('/api/lotto/99999'),
        get('/api/nothing'),
        { name: '허용하지 않는 방식', request: { path: '/api/episodes', method: 'POST' } },
        { name: '사전 요청', request: { path: '/api/episodes', method: 'OPTIONS' } },
    ],
}
