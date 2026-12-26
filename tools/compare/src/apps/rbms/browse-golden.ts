import { resolve } from 'node:path'
import { defineGolden } from '../../golden/types'

const MINUTE_MS = 60_000
const HOUR_MS = 3_600_000
const DAY_MS = 86_400_000
/** Midnight in Korea on Thursday 2026-11-05. */
const THURSDAY = Date.UTC(2026, 10, 4, 15)
const NOTES = [1, 27, 100, 999]
const LAMPS = ['NoPlay', 'Failed', 'AssistEasy', 'LightAssistEasy', 'Easy', 'Normal', 'Hard', 'ExHard', 'FullCombo', 'Perfect', 'Max']

type Days = { date: string; plays: number; play_ms: number }[]
type PlayDays = {
    kstDayStartOf: (at: number) => number
    playDaysWindowOf: (todayStart: number, days: number) => { from: number; to: number }
    summarisePlayDays: (params: { playedAts: number[]; previousPlayedAt: number | null; todayStart: number; days: number }) => {
        days: Days
        total_plays: number
        total_ms: number
    }
}
type Streaks = { currentStreakOf: (days: Days) => number; bestStreakOf: (days: Days) => number; thisWeekOf: (days: Days) => Days }
type DashboardService = { tableProgress: (params: { userId: string; tableId: string }) => Promise<unknown> }

const importOrigin = async <T>(file: string): Promise<T> => import(resolve(process.cwd(), file))

/** Runs that ended so long before the end of the day. */
const before = (end: number, ...millis: number[]) => millis.map((ago) => end - ago).toSorted((left, right) => left - right)
const daysAgo = (day: number, minutes = 0) => day * DAY_MS + 12 * HOUR_MS - minutes * MINUTE_MS

const WINDOWS = [
    { now: THURSDAY, days: 1 },
    { now: THURSDAY - 1, days: 1 },
    { now: THURSDAY + DAY_MS - 1, days: 7 },
    ...Array.from({ length: 7 }, (_, day) => ({ now: THURSDAY + day * DAY_MS + 7 * HOUR_MS, days: 30 })),
    // The ends of a year and of a February with 29 days.
    { now: Date.UTC(2026, 11, 31, 14, 59, 59, 999), days: 4 },
    { now: Date.UTC(2026, 11, 31, 15), days: 4 },
    { now: Date.UTC(2028, 1, 29, 3), days: 371 },
]
const endOfDay = (now: number) => Math.floor((now + 9 * HOUR_MS) / DAY_MS + 1) * DAY_MS - 9 * HOUR_MS
const RUNS = [
    () => [],
    (end: number) => before(end, 1, 2, DAY_MS, DAY_MS + 1),
    (end: number) =>
        before(end, ...[26, 15, 5, 0].map((minutes) => daysAgo(0, minutes)), daysAgo(1), daysAgo(1, 4), daysAgo(2), daysAgo(4), daysAgo(5)),
    (end: number) => before(end, daysAgo(0), daysAgo(0), DAY_MS - 4 * MINUTE_MS, DAY_MS + MINUTE_MS, daysAgo(3), daysAgo(3, 1), daysAgo(3, 11)),
    (end: number) =>
        before(end, ...Array.from({ length: 12 }, (_, day) => daysAgo(day + 1)), ...Array.from({ length: 14 }, (_, day) => daysAgo(day + 14))),
    (end: number) => before(end, daysAgo(2), daysAgo(3), daysAgo(200), daysAgo(201), daysAgo(202), daysAgo(370)),
]
/** How long before the window the last run ended. */
const PREVIOUS = [null, 1, 10 * MINUTE_MS, 11 * MINUTE_MS]

const PLAY_DAY_INPUTS = WINDOWS.flatMap(({ now, days }) =>
    RUNS.flatMap((createRuns) => {
        const end = endOfDay(now)
        const from = end - days * DAY_MS
        const runs = createRuns(end).filter((run) => run >= from)
        return PREVIOUS.map((ago) => ({ now, days, runs, previous: ago === null ? null : from - ago }))
    }),
)
const EDGE_INPUTS = [0, MINUTE_MS, 9 * MINUTE_MS, 10 * MINUTE_MS].flatMap((late) =>
    PREVIOUS.map((ago) => ({ now: THURSDAY, days: 1, runs: [THURSDAY + late], previous: ago === null ? null : THURSDAY - ago })),
)

const createEntry = (md5: string, level: string) => ({ md5, level, title: md5, artist: '', url: '', url_diff: '', name_diff: '' })
const LEVELS = [
    { level: '1', entries: LAMPS.map((lamp) => createEntry(lamp, '1')) },
    { level: '★2', entries: [0, 1, 2, 3, 4].map((grade) => createEntry(`grade${grade}`, '★2')) },
    { level: '3', entries: [createEntry('grade4', '3'), createEntry('unknown', '3'), createEntry('Hard', '3'), createEntry('Hard', '3')] },
    { level: '4', entries: [createEntry('other', '4')] },
]
const ALL_RECORDS = {
    ...Object.fromEntries(LAMPS.map((clear) => [clear, { clear, assist_grade: 2 }])),
    ...Object.fromEntries([0, 1, 2, 3, 4].map((assist_grade) => [`grade${assist_grade}`, { clear: 'LightAssistEasy', assist_grade }])),
}

/** What the pages count and estimate from the runs of a player. */
export const RBMS_BROWSE_GOLDEN = [
    defineGolden({
        name: 'play-days',
        file: 'src/server/service/domain/fe/player-play-days.ts',
        inputs: () => [...PLAY_DAY_INPUTS, ...EDGE_INPUTS],
        call: async (exports, { now, days, runs, previous }) => {
            const { kstDayStartOf, playDaysWindowOf, summarisePlayDays } = exports as unknown as PlayDays
            const { currentStreakOf, bestStreakOf, thisWeekOf } = await importOrigin<Streaks>('src/server/service/domain/dashboard/play-streak.ts')
            const todayStart = kstDayStartOf(now)
            const summary = summarisePlayDays({ playedAts: runs, previousPlayedAt: previous, todayStart, days })
            const week = thisWeekOf(summary.days)
            return {
                window: playDaysWindowOf(todayStart, days),
                length: summary.days.length,
                first: summary.days[0],
                played: summary.days.filter((day) => day.plays > 0),
                last: summary.days.at(-1),
                total_plays: summary.total_plays,
                total_ms: summary.total_ms,
                streak: currentStreakOf(summary.days),
                best_streak: bestStreakOf(summary.days),
                week: week.map((day) => day.date),
            }
        },
    }),
    defineGolden({
        name: 'dashboard-grades',
        file: 'src/server/service/domain/dashboard/dashboard.service.ts',
        inputs: () => [
            [],
            ...NOTES.flatMap((notes) =>
                [...new Set([0, 1, ...Array.from({ length: 28 }, (_, step) => Math.ceil((step * 2 * notes) / 27)), 2 * notes - 1])].map(
                    (exScore, index) => [{ exScore, notes, count: index + 1 }],
                ),
            ),
            [
                { exScore: 200, notes: 100, count: 4 },
                { exScore: 199, notes: 100, count: 3 },
                { exScore: 201, notes: 100, count: 2 },
                { exScore: 0, notes: 100, count: 1 },
            ],
        ],
        call: ({ countGradeGroups }, results) => countGradeGroups?.(results),
    }),
    defineGolden({
        name: 'dashboard-table',
        file: 'src/server/service/domain/dashboard/dashboard.service.ts',
        inputs: () => [
            { levels: LEVELS, records: ALL_RECORDS },
            { levels: LEVELS, records: {} },
            { levels: LEVELS.toReversed(), records: { Hard: { clear: 'Hard', assist_grade: 0 }, elsewhere: { clear: 'Max', assist_grade: 0 } } },
            { levels: [], records: ALL_RECORDS },
        ],
        call: async ({ createDashboardService }, { levels, records }) => {
            const service = createDashboardService?.({
                tableSnapshotService: {
                    getDetail: async () => ({ table: { id: 'table', name: '표', symbol: 'st' }, levels }),
                    getRecords: async () => ({ table_id: 'table', records }),
                },
            }) as DashboardService
            return service.tableProgress({ userId: 'user', tableId: 'table' })
        },
    }),
]
