import type { CompareCase, CompareSuite } from '../../../types'

type Case = CompareCase<string>

const get = (name: string, path: string, actor?: string): Case => ({ name, request: { path: `/api/fe/${path}`, actor } })

/** The original fails at an address that is no text. */
const unreadable = (path: string): Case => ({
    ...get(`읽을 수 없는 ${path}`, path),
    intended: { status: 404, reason: '그런 곡과 사람은 없다' },
})

/** The first chart of the table that comes with the server, at its first level. */
const LISTED = '0108ff92119d48e0ca0e2eae1f3dffbf'
/** What the new hub adds, because the page of the original looks it up itself. */
const ADDITIONS = ['body.data.tables']

const SEARCHES = [
    ...[
        '',
        '?sort=title',
        '?sort=level',
        '?sort=notes',
        '?sort=recent',
        '?sort=',
        '?sort=other',
        '?limit=2&page=2',
        '?limit=100&page=9007199254740991',
    ],
    ...['?q=', '?q=alpha', '?q=100%25', '?q=_', '?q=%5C', '?q=trance', '?q=born', '?q=%EC%9E%91%EA%B3%A1%EA%B0%80', '?q=%F0%9F%98%80', '?q=nothing'],
    ...[
        '?mode=BEAT_7K',
        '?mode=beat_7k',
        '?mode=',
        '?mode=12345678901234567',
        '?level=12',
        '?level=0',
        '?level=',
        '?level=-1',
        '?level=1.5',
        '?level=12.0',
    ],
    ...['?q=a&mode=BEAT_7K&level=12&sort=notes', '?page=0', '?page=1.5', '?limit=0', '?limit=101', '?limit=x', '?limit=1&limit=3', '?unknown=1'],
    ...[`?q=${'a'.repeat(255)}`, `?q=${'a'.repeat(256)}`],
    // An emoji counts once.
    ...[255, 256].map((count) => `?q=${'%F0%9F%98%80'.repeat(count)}`),
    ...[16, 17].map((count) => `?mode=${'%F0%9F%98%80'.repeat(count)}`),
]
const HASHES = [LISTED, LISTED.repeat(2), '1'.repeat(32), '1'.repeat(64), '3'.repeat(64), '0'.repeat(32), '0'.repeat(64), 'x', 'A'.repeat(32)]
const BOARDS = [
    ...['', '?sort=cleared', '?sort=played', '?sort=plays', '?sort=rating', '?sort=rank_points', '?sort=total_plays', '?sort=', '?sort=x'],
    ...[
        '?limit=2&page=2',
        '?sort=rating&limit=3',
        '?sort=rating&limit=3&page=2',
        '?page=9007199254740991',
        '?limit=101',
        '?page=0',
        '?include_scratch_auto=1',
    ],
    ...['cleared', 'played', 'plays', 'rating'].map((sort) => `?sort=${sort}&include_scratch_auto=true`),
]
const PLAYERS = ['owner', 'OWNER', 'p1', 'p2', 'p4', 'p7', 'nobody']

const publicSuite: CompareSuite<string> = {
    name: 'browse',
    cases: [
        // The first request of a server also reads which applications are switched on.
        { ...get('요약', 'stats/summary'), extraStatements: { count: 1, reason: '앱의 스위치를 읽는다' } },
        ...SEARCHES.map((query) => get(`검색${query}`, `charts/search${query}`)),
        ...HASHES.flatMap((hash) =>
            ['', '?include_scratch_auto=true', '?include_scratch_auto=yes'].map((query) => ({
                ...get(`곡 ${hash}${query}`, `charts/${hash}/leaderboard${query}`),
                additions: ADDITIONS,
            })),
        ),
        ...['', '?limit=3', '?limit=100', '?limit=101', '?limit=0', '?limit='].map((query) => get(`활동${query}`, `activity/recent${query}`)),
        ...BOARDS.map((query) => get(`순위표${query}`, `leaderboards/players${query}`)),
        ...['charts/%FF/leaderboard', 'players/%FF/recent', 'players/%FF/stats', 'players/%FF/rating', 'players/%FF/play-days'].map(unreadable),
        ...PLAYERS.flatMap((player) =>
            ['recent', 'recent?limit=2&page=2', 'recent?limit=0', 'stats', 'rating', 'play-days'].map((part) =>
                get(`${player} ${part}`, `players/${player}/${part}`),
            ),
        ),
    ],
}

const PARTS = [
    ...['overview', 'calendar', 'calendar?days=1', 'calendar?days=371', 'calendar?days=0', 'calendar?days=372', 'calendar?days=', 'courses'],
    ...['rivals', 'rivals?limit=1', 'rivals?limit=20', 'rivals?limit=21', 'replays', 'replays?limit=2', 'replays?limit=0'],
    ...['insane1', 'blocked', 'stella-st', 'unknown', 'INSANE1', 'a'.repeat(65)].map((table) => `tables/${table}/progress`),
]

const dashboardSuite: CompareSuite<string> = {
    name: 'dashboard',
    cases: [
        // The first request of a server also reads which applications are switched on.
        { ...get('비로그인 요약', 'me/dashboard/overview'), extraStatements: { count: 1, reason: '앱의 스위치를 읽는다' } },
        ...PARTS.slice(1).map((part) => get(`비로그인 ${part}`, `me/dashboard/${part}`)),
        ...PARTS.map((part) => get(`게임의 토큰 ${part}`, `me/dashboard/${part}`, 'p1')),
        ...['owner', 'admin'].flatMap((player) => PARTS.map((part) => get(`${player} ${part}`, `me/dashboard/${part}`, player))),
    ],
}

/** What the pages show to everybody, and to players about themselves. */
export const RBMS_BROWSE_SUITES: CompareSuite<string>[] = [publicSuite, dashboardSuite]
