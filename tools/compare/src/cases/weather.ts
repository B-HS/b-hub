import type { CompareCase, CompareSuite, UpstreamFixture } from '../types'

const KEY = { 'x-weather-key': 'weather-key-active', 'user-agent': 'esp32', 'x-forwarded-for': '203.0.113.8, 10.0.0.1' }
const VALIDATION_LOG = [{ pattern: /"error_code":(null|"VALIDATION_ERROR")/g, label: 'error-code' }]
/** The original leaves the cell of a request empty. */
const GRID_LOG = [{ pattern: /"n[xy]":(null|\d+)/g, label: 'grid' }]
const NOT_MINE = { status: 404, reason: '본인 것이 아니거나 없는 키의 폐기는 404' }
const RANDOM_KEY = [{ pattern: /[0-9a-f]{64}/g, label: 'key' }]

const createItems = (items: Record<string, string | number>[], resultCode = '00', resultMsg = 'NORMAL_SERVICE') =>
    JSON.stringify({ response: { header: { resultCode, resultMsg }, body: { dataType: 'JSON', items: { item: items } } } })

const observe = (category: string, obsrValue: string) => ({ baseDate: '20260101', baseTime: '0000', category, nx: 60, ny: 127, obsrValue })
const forecast = (category: string, fcstTime: string, fcstValue: string) => ({ category, fcstDate: '20260101', fcstTime, fcstValue, nx: 60, ny: 127 })

export const WEATHER_UPSTREAM: UpstreamFixture[] = [
    { match: /nx=98/, body: JSON.stringify({ response: { header: { resultCode: '03', resultMsg: 'NO_DATA' } } }) },
    { match: /nx=97/, status: 403, body: 'Forbidden' },
    { match: /nx=96/, status: 500, body: 'oops' },
    { match: /nx=95/, body: JSON.stringify({ response: { header: { resultCode: '22', resultMsg: 'LIMITED' } } }) },
    {
        match: /getUltraSrtNcst/,
        body: createItems([
            observe('PTY', '1'),
            observe('REH', '45'),
            observe('RN1', '1.5'),
            observe('T1H', '-3.2'),
            observe('UUU', '0.5'),
            observe('VEC', '271'),
            observe('VVV', '-1'),
            observe('WSD', '2'),
        ]),
    },
    {
        match: /getUltraSrtFcst/,
        body: createItems([
            forecast('LGT', '0900', '0'),
            forecast('LGT', '1000', '0.2'),
            forecast('PTY', '0900', '5'),
            forecast('RN1', '0900', '강수없음'),
            forecast('RN1', '1000', '1.0mm'),
            forecast('SKY', '0900', '4'),
            forecast('T1H', '0900', '5'),
            forecast('VEC', '1000', '348'),
        ]),
    },
    {
        match: /getVilageFcst/,
        body: createItems([
            forecast('TMP', '0600', '1'),
            forecast('PTY', '0600', '4'),
            forecast('POP', '0600', '30'),
            forecast('PCP', '0600', '1.0mm'),
            forecast('SNO', '0600', '적설없음'),
            forecast('TMP', '0700', '2'),
            forecast('TMN', '0700', '-5.0'),
            forecast('SKY', '0700', '3'),
        ]),
    },
    { match: /getFcstVersion/, body: createItems([{ filetype: 'SHRT', version: '20260101020000' }]) },
]

const get = (path: string, extra: Partial<CompareCase> = {}): CompareCase => ({
    name: path,
    request: { path: `/api/weather${path}`, headers: KEY },
    ...extra,
    normalize: [...GRID_LOG, ...(extra.normalize ?? [])],
})

const DOUBLE_COUNTED = ['weather_api_log']
const getLocations = (path: string, extra: Partial<CompareCase> = {}) => get(path, { ignoredTables: DOUBLE_COUNTED, ...extra })
const NO_DATA_REASON = [
    { pattern: / \(NO_DATA\)/g, label: '' },
    { pattern: /(?<=기상 데이터를 찾을 수 없습니다)(?=")/g, label: '' },
]

export const weatherSuite: CompareSuite = {
    name: 'weather',
    upstream: WEATHER_UPSTREAM,
    cases: [
        get('/current?nx=60&ny=127'),
        get('/current?nx=60&ny=127', { name: '캐시된 현재 날씨' }),
        get('/current?location=%EC%A2%85%EB%A1%9C%EA%B5%AC', { name: '이름으로 찾은 현재 날씨' }),
        get('/current?location=nowhere', { name: '없는 이름' }),
        get('/current?location=', { name: '빈 이름' }),
        get('/current', { name: '위치 없음' }),
        get('/current?nx=60', { name: '좌표 하나만 있음' }),
        get('/current?nx=0&ny=1', { name: '범위 밖 좌표', normalize: VALIDATION_LOG }),
        get('/current?nx=a&ny=1', { name: '숫자가 아닌 좌표', normalize: VALIDATION_LOG }),
        get('/current?nx=98&ny=1', { name: '자료 없음', normalize: NO_DATA_REASON }),
        get('/current?nx=98&ny=1', { name: '자료 없음도 잠시 캐시', normalize: NO_DATA_REASON }),
        get('/current?nx=97&ny=1', { name: '기상청 거부' }),
        get('/current?nx=96&ny=1', { name: '기상청 장애는 다시 시도' }),
        get('/current?nx=95&ny=1', { name: '기상청 오류 코드' }),
        get('/ultra-short?nx=60&ny=127'),
        get('/short-term?nx=60&ny=127'),
        get('/version?ftype=SHRT'),
        get('/version?ftype=NONE', { name: '없는 파일 종류', normalize: VALIDATION_LOG }),
        getLocations('/locations', { save: ({ headers }) => ({ etag: headers.find(([name]) => name === 'etag')?.[1] ?? '' }) }),
        getLocations('/locations', {
            name: '바뀌지 않은 위치 목록',
            request: ({ etag }) => ({ path: '/api/weather/locations', headers: { ...KEY, 'if-none-match': etag ?? '' } }),
        }),
        getLocations('/locations/convert?lat=37.5636&lon=126.98'),
        getLocations('/locations/convert?lat=0&lon=0', { name: '먼바다 좌표' }),
        getLocations('/locations/convert?gridX=60&gridY=127'),
        getLocations('/locations/convert?gridX=1&gridY=1', { name: '지점이 없는 격자' }),
        getLocations('/locations/convert', { name: '변환 조건 없음' }),
        getLocations('/locations/%EA%B0%95%EB%82%A8', { name: '이름 검색' }),
        getLocations('/locations/zzz', { name: '검색 결과 없음' }),
        getLocations(`/locations/${'a'.repeat(101)}`, { name: '긴 검색어' }),
        { name: '키 없음', request: { path: '/api/weather/current?nx=60&ny=127' } },
        { name: '잘못된 키', request: { path: '/api/weather/current?nx=60&ny=127', headers: { 'x-weather-key': 'nope' } } },
        { name: '만료된 키', request: { path: '/api/weather/current?nx=60&ny=127', headers: { 'x-weather-key': 'weather-key-expired' } } },
        { name: '한도를 넘긴 키', request: { path: '/api/weather/current?nx=60&ny=127', headers: { 'x-weather-key': 'weather-key-exhausted' } } },
        { name: '키 목록 비로그인', request: { path: '/api/weather/keys' } },
        { name: '키 목록', request: { path: '/api/weather/keys', actor: 'user' } },
        {
            name: '키 발급',
            request: { method: 'POST', path: '/api/weather/keys', json: { name: '새 키' }, actor: 'user' },
            normalize: RANDOM_KEY,
            additions: ['id', 'name', 'dailyLimit', 'expiresAt', 'createdAt'].map((field) => `body.data.${field}`),
            extraStatements: { count: 3, reason: '한 사람의 요청을 차례로 처리해 개수를 세고, 정해진 하루 한도를 읽음' },
        },
        { name: '긴 키 이름', request: { method: 'POST', path: '/api/weather/keys', json: { name: 'x'.repeat(101) }, actor: 'user' } },
        { name: '한도 수정', request: { method: 'PATCH', path: '/api/weather/keys/2/limit', json: { dailyLimit: 500 }, actor: 'admin' } },
        { name: '한도 수정 일반 사용자', request: { method: 'PATCH', path: '/api/weather/keys/2/limit', json: { dailyLimit: 500 }, actor: 'user' } },
        { name: '한도 범위 밖', request: { method: 'PATCH', path: '/api/weather/keys/2/limit', json: { dailyLimit: 0 }, actor: 'admin' } },
        { name: '남의 키 삭제', request: { method: 'DELETE', path: '/api/weather/keys/1', actor: 'user' }, intended: NOT_MINE },
        { name: '키 삭제', request: { method: 'DELETE', path: '/api/weather/keys/2', actor: 'user' } },
        {
            name: '운영에 없는 모의 날씨',
            request: { path: '/api/weather/mock/current', headers: KEY },
            intended: { status: 404, reason: '원본 의도대로 운영에서 비공개' },
        },
    ],
}
