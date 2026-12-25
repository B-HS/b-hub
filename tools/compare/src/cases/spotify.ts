import type { Actor } from '../session'
import type { CapturedResponse, CompareCase, CompareSuite, Normalizer, RequestSpec, UpstreamFixture } from '../types'

const SPOTIFY = '/api/spotify'
const ACCOUNTS = `${SPOTIFY}/accounts`
const KEYS = `${SPOTIFY}/keys`
const WIDGET_TOKENS = `${SPOTIFY}/widget-tokens`
const PLAYING = `${SPOTIFY}/playing`
const PUBLIC_LIMIT = 60
const STATE_KEY = 'state'
const ACCOUNT_COUNT = 6
const ACCOUNT_ADDITIONS = ['isLinked', 'keyCount', 'widgetTokenCount']
const inList = Array.from({ length: ACCOUNT_COUNT }, (_, index) => ACCOUNT_ADDITIONS.map((field) => `body.data[${index}].${field}`)).flat()
const CREATED_KEY = ['id', 'name', 'expiresAt', 'createdAt'].map((field) => `body.data.${field}`)
const CREATED_WIDGET = ['id', 'name', 'createdAt', 'urls'].map((field) => `body.data.${field}`)
const COUNTS_FIRST = { count: 2, reason: '한 사람의 요청을 차례로 처리하고 개수를 셈' }
const ONE_BY_ONE = { count: 1, reason: '한 사람의 요청을 차례로 처리함' }
const NOT_MINE = { status: 404, reason: '본인 것이 아니거나 없는 키와 위젯은 404' }
const GUARD_FIRST = { status: 401, reason: '가드가 본문 검증보다 먼저' }

const RANDOM: Normalizer[] = [
    { pattern: /[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}/g, label: 'uuid' },
    { pattern: /(?<=^|"token":")[0-9a-f]{64}(?="|$)/g, label: 'token' },
    { pattern: /^[0-9a-f]{32}$/g, label: 'token' },
    { pattern: /(?<=state=)[A-Za-z0-9_.-]+/g, label: 'state' },
]

const TRACK = {
    name: '긴 제목이 서른 글자를 넘으면 뒤가 잘리고 말줄임표가 붙습니다 <정말>',
    artists: [{ name: '가수 "하나"' }, { name: "가수 '둘' & 셋" }],
    album: { name: '앨범', images: [{ url: 'https://i.scdn.co/image/cover' }, { url: 'https://i.scdn.co/image/small' }] },
    external_urls: { spotify: 'https://open.spotify.com/track/1' },
    duration_ms: 200_000,
}
const PLAYLISTS = {
    items: [
        {
            id: 'p1',
            name: '목록 하나',
            description: '설명',
            images: [{ url: 'https://i.scdn.co/image/p1' }],
            tracks: { total: 12 },
            public: true,
            external_urls: { spotify: 'https://open.spotify.com/playlist/p1' },
        },
        { id: 'p2', name: '목록 둘', description: null, images: null, public: null },
    ],
    total: 2,
    limit: 20,
    offset: 0,
}
const json = (value: unknown) => JSON.stringify(value)
export const SPOTIFY_UPSTREAM: UpstreamFixture[] = [
    { match: /currently-playing#spotify-valid-token$/, body: json({ is_playing: true, progress_ms: 1234, item: TRACK }) },
    { match: /currently-playing#spotify-expired-token-2$/, body: json({ is_playing: false, item: TRACK }) },
    {
        match: /recently-played\?limit=1#spotify-expired-token-2$/,
        body: json({ items: [{ track: { name: '지난 곡' }, played_at: '2026-06-01T00:00:00Z' }] }),
    },
    { match: /currently-playing#spotify-idle-token$/, body: json({}) },
    { match: /recently-played\?limit=1#spotify-idle-token$/, body: json({ items: [] }) },
    { match: /me\/playlists\?.*#spotify-valid-token$/, body: json(PLAYLISTS) },
    { match: /me\/playlists\?.*#spotify-idle-token$/, status: 500, body: 'oops' },
    { match: /#spotify-revoked-token$/, status: 401, body: json({ error: {} }) },
    { match: /api\/token .*refresh_token=spotify-expired-refresh/, body: json({ access_token: 'spotify-expired-token-2', expires_in: 3600 }) },
    { match: /api\/token .*refresh_token=spotify-revoked-refresh/, status: 400, body: json({ error: 'invalid_grant' }) },
    {
        match: /api\/token .*code=good/,
        body: json({ access_token: 'connected-token', refresh_token: 'connected-refresh', expires_in: 3600, scope: 'a b', token_type: 'Bearer' }),
    },
    { match: /api\/token .*code=known/, body: json({ access_token: 'known-token', expires_in: 3600, scope: 'a b', token_type: 'Bearer' }) },
    { match: /api\/token .*code=bad/, status: 400, body: json({ error: 'invalid_grant' }) },
    { match: /v1\/me#connected-token$/, body: json({ id: 'spotify new&user', display_name: '새 사람', email: 'new@example.test' }) },
    { match: /v1\/me#known-token$/, body: json({ id: 'spotify-valid', display_name: '바뀐 이름', email: null }) },
    { match: /i\.scdn\.co\/image\/cover/, body: 'cover', headers: { 'content-type': 'image/png' } },
]

const send = (
    name: string,
    method: string,
    path: string,
    body?: unknown,
    actor: Actor | undefined = 'user',
    extra: Partial<RequestSpec> = {},
): CompareCase => ({
    name,
    request: { method, path, ...(body === undefined ? {} : { json: body }), ...(actor ? { actor } : {}), ...extra },
    normalize: RANDOM,
})
const get = (name: string, path: string, actor: Actor | undefined = 'user') => send(name, 'GET', path, undefined, actor)
const anonymous = (method: string, path: string, body?: unknown, headers: Record<string, string> = {}): CompareCase => ({
    name: `${method} ${path} 비로그인 ${Object.values(headers).join()}`,
    request: { method, path, ...(body === undefined ? {} : { json: body }), headers },
    normalize: RANDOM,
})
const visit = (name: string, path: string, client: string): CompareCase => ({
    name,
    request: { path, headers: { 'x-forwarded-for': client } },
    normalize: RANDOM,
})

const saveState = ({ headers }: CapturedResponse) => {
    const location = headers.find(([name]) => name === 'location')?.[1]
    return { [STATE_KEY]: location ? (new URL(location).searchParams.get('state') ?? '') : '' }
}
const connect = (redirect: string): CompareCase => ({
    ...get(`연결 시작 ${redirect}`, `${ACCOUNTS}/connect${redirect}`),
    save: saveState,
})
const finish = (name: string, query: string, actor: Actor = 'user'): CompareCase => ({
    name,
    request: (saved) => ({ path: `${ACCOUNTS}/connect/callback?${query.replace('{state}', saved[STATE_KEY] ?? '')}`, actor }),
    normalize: RANDOM,
})

export const spotifySuite: CompareSuite = {
    name: 'spotify',
    upstream: SPOTIFY_UPSTREAM,
    cases: [
        ...(
            [
                ['GET', ACCOUNTS],
                ['GET', `${ACCOUNTS}/1`],
                ['PATCH', `${ACCOUNTS}/1`, {}],
                ['DELETE', `${ACCOUNTS}/1`],
                ['GET', `${ACCOUNTS}/connect`],
                ['GET', `${ACCOUNTS}/connect/callback`],
                ['GET', KEYS],
                ['POST', KEYS, { spotifyAccountId: 1 }],
                ['DELETE', `${KEYS}/1`],
                ['GET', WIDGET_TOKENS],
                ['POST', WIDGET_TOKENS, { spotifyAccountId: 1 }],
                ['PATCH', `${WIDGET_TOKENS}/1/active`, { isActive: false }],
                ['DELETE', `${WIDGET_TOKENS}/1`],
                ['GET', `${SPOTIFY}/now-playing?accountId=1`],
                ['GET', `${SPOTIFY}/playlists?accountId=1`],
            ] as const
        ).map(([method, path, body]) => anonymous(method, path, body)),
        { ...anonymous('POST', KEYS, { spotifyAccountId: 'a' }), name: '키 만들기 비로그인 잘못된 본문', intended: GUARD_FIRST },
        { ...get('계정 목록', ACCOUNTS), additions: inList },
        get('계정 없음', ACCOUNTS, 'other'),
        { ...get('계정', `${ACCOUNTS}/1`), additions: ACCOUNT_ADDITIONS.map((field) => `body.data.${field}`) },
        get('남의 계정', `${ACCOUNTS}/5`),
        get('숫자가 아닌 계정', `${ACCOUNTS}/abc`),
        get('키 목록', KEYS),
        get('위젯 토큰 목록', WIDGET_TOKENS),
        get('재생 중', `${SPOTIFY}/now-playing?accountId=1`),
        get('만료된 토큰 갱신', `${SPOTIFY}/now-playing?accountId=2`),
        {
            ...get('갱신 거절', `${SPOTIFY}/now-playing?accountId=6`),
            intended: { status: 502, reason: '갱신을 거절당한 access token 을 지워 끊긴 연결로 보이게 함' },
        },
        get('재생 기록 없음', `${SPOTIFY}/now-playing?accountId=5`, 'admin'),
        get('꺼진 계정', `${SPOTIFY}/now-playing?accountId=3`),
        get('연결 끊긴 계정', `${SPOTIFY}/now-playing?accountId=4`),
        get('재생 중 남의 계정', `${SPOTIFY}/now-playing?accountId=5`),
        get('재생 중 계정 누락', `${SPOTIFY}/now-playing`),
        get('재생 중 잘못된 계정', `${SPOTIFY}/now-playing?accountId=a`),
        anonymous('GET', `${SPOTIFY}/now-playing`, undefined, { 'x-spotify-key': 'spotify-key' }),
        anonymous('GET', `${SPOTIFY}/now-playing`, undefined, { 'x-spotify-key': 'spotify-key-expired' }),
        anonymous('GET', `${SPOTIFY}/now-playing`, undefined, { 'x-spotify-key': 'unknown' }),
        anonymous('GET', `${SPOTIFY}/playlists?limit=5&offset=10`, undefined, { 'x-spotify-key': 'spotify-key' }),
        get('재생목록 실패', `${SPOTIFY}/playlists?accountId=5`, 'admin'),
        get('재생목록 너무 많이', `${SPOTIFY}/playlists?accountId=1&limit=51`),
        visit('위젯', `${PLAYING}/widget-playing`, '198.51.100.1'),
        visit('위젯 색', `${PLAYING}/widget-playing?bg=000&color=ff0000&secondary=zzz&accent=12345678&radius=0`, '198.51.100.1'),
        visit('위젯 반지름 초과', `${PLAYING}/widget-idle?radius=51&bg=fff`, '198.51.100.1'),
        visit('위젯 꺼짐', `${PLAYING}/widget-off`, '198.51.100.1'),
        visit('위젯 꺼진 계정', `${PLAYING}/widget-inactive-account`, '198.51.100.1'),
        visit('위젯 모르는 토큰', `${PLAYING}/unknown`, '198.51.100.1'),
        visit('위젯 화면', `${PLAYING}/widget-playing/widget?accent=abcdef`, '198.51.100.1'),
        visit('위젯 화면 꺼짐', `${PLAYING}/widget-off/widget`, '198.51.100.1'),
        visit('위젯 자료', `${PLAYING}/widget-playing/data`, '198.51.100.1'),
        ...Array.from({ length: PUBLIC_LIMIT + 1 }, (_, index) =>
            visit(`위젯 화면 ${index + 1}번째`, `${PLAYING}/widget-idle/widget`, '198.51.100.2'),
        ),
        visit('위젯 다른 방문자', `${PLAYING}/widget-idle/widget`, '198.51.100.3'),
        send('계정 이름 바꾸기', 'PATCH', `${ACCOUNTS}/1`, { displayName: '새 이름' }),
        send('계정 끄기', 'PATCH', `${ACCOUNTS}/2`, { isActive: false }),
        send('계정 긴 이름', 'PATCH', `${ACCOUNTS}/1`, { displayName: 'a'.repeat(101) }),
        send('남의 계정 바꾸기', 'PATCH', `${ACCOUNTS}/5`, { displayName: 'a' }),
        { ...send('키 만들기', 'POST', KEYS, { spotifyAccountId: 1, name: '새 키' }), additions: CREATED_KEY, extraStatements: COUNTS_FIRST },
        { ...send('키 만들기 이름 없이', 'POST', KEYS, { spotifyAccountId: 1 }), additions: CREATED_KEY, extraStatements: COUNTS_FIRST },
        send('키 만들기 남의 계정', 'POST', KEYS, { spotifyAccountId: 5 }),
        send('키 지우기', 'DELETE', `${KEYS}/1`),
        { ...send('남의 키 지우기', 'DELETE', `${KEYS}/3`), intended: NOT_MINE },
        send('숫자가 아닌 키 지우기', 'DELETE', `${KEYS}/abc`),
        {
            ...send('위젯 토큰 만들기', 'POST', WIDGET_TOKENS, { spotifyAccountId: 1, name: '새 위젯' }),
            additions: CREATED_WIDGET,
            extraStatements: COUNTS_FIRST,
        },
        send('위젯 토큰 만들기 남의 계정', 'POST', WIDGET_TOKENS, { spotifyAccountId: 5 }),
        send('위젯 토큰 끄기', 'PATCH', `${WIDGET_TOKENS}/1/active`, { isActive: false }),
        { ...send('남의 위젯 토큰 끄기', 'PATCH', `${WIDGET_TOKENS}/2/active`, { isActive: false }), intended: NOT_MINE },
        send('위젯 토큰 끄기 잘못된 본문', 'PATCH', `${WIDGET_TOKENS}/1/active`, { isActive: 'no' }),
        send('위젯 토큰 지우기', 'DELETE', `${WIDGET_TOKENS}/1`),
        connect(''),
        { ...finish('연결 끝', 'code=good&state={state}'), extraStatements: ONE_BY_ONE },
        finish('연결 끝 다른 사용자', 'code=good&state={state}', 'admin'),
        finish('연결 끝 위조된 상태', 'code=good&state=x{state}'),
        finish('연결 끝 거절', 'code=bad&state={state}'),
        finish('연결 끝 사용자 취소', 'error=access_denied&state={state}'),
        finish('연결 끝 상태 없음', 'code=good'),
        connect('?redirect=https%3A%2F%2Fhub.gumyo.net%2Fmanage'),
        {
            ...finish('이미 있는 계정 다시 연결', 'code=known&state={state}'),
            intended: { status: 302, reason: '다시 연결해도 사용자가 정한 이름을 유지' },
        },
        {
            ...send('다시 연결한 계정의 이름 맞추기', 'PATCH', `${ACCOUNTS}/1`, { displayName: '바뀐 이름' }),
            intended: { status: 200, reason: '위에서 달라진 이름을 같게 만듦' },
        },
        finish('돌아갈 곳에서 취소', 'error=access_denied&state={state}'),
        connect('?redirect=https%3A%2F%2Fevil.test'),
        finish('허용되지 않은 곳', 'error=access_denied&state={state}'),
        connect('?redirect=%2Fmanage%2Fspotify'),
        finish('같은 사이트', 'error=access_denied&state={state}'),
        { ...get('연결 뒤 계정 목록', ACCOUNTS), additions: inList },
        {
            ...send('계정 지우기', 'DELETE', `${ACCOUNTS}/1`),
            extraStatements: { count: 3, reason: '연결에 쓴 로그인 정보를 다른 계정이 쓰는지 확인하고 함께 지움' },
        },
        send('남의 계정 지우기', 'DELETE', `${ACCOUNTS}/5`),
        get('지운 뒤 키 목록', KEYS),
    ],
}
