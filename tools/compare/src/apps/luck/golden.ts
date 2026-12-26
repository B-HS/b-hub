import { defineGolden } from '../../golden/types'

const SCHEDULE_FILE = 'src/shared/luck/lib/episode-schedule.ts'

export const LUCK_GOLDEN = [
    defineGolden({
        name: 'latest-episode',
        file: SCHEDULE_FILE,
        // A result counts from 22:00 in Seoul on a Saturday.
        inputs: () => [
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
]
