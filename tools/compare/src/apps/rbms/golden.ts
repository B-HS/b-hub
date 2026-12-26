import { defineGolden } from '../../golden/types'

const TOTAL_NOTES = 1000
/** From nothing to the highest score, with steps that fall on both sides of every grade. */
const SCORES = [0, 889, 1111, 1333, 1555, 1556, 1777, 1778, 1999, 2000]
const LAMPS = Array.from({ length: 11 }, (_, lamp) => lamp)
const LEVELS = [0, 1.5, 12, 23.5]

type Play = { value: number; clear: number; exScore: number; totalNotes: number; scratchAuto: boolean; assistGrade: number }
const createPlay = (play: Partial<Play>): Play => ({
    ...{ value: 12, clear: 4, exScore: 1700, totalNotes: TOTAL_NOTES, scratchAuto: false, assistGrade: 0 },
    ...play,
})

export const RBMS_GOLDEN = [
    defineGolden({
        name: 'play-rating',
        file: 'src/server/service/domain/rating/rating.ts',
        inputs: () => [
            ...LEVELS.flatMap((value) => LAMPS.flatMap((clear) => SCORES.map((exScore) => createPlay({ value, clear, exScore })))),
            ...[0, 1, 2, 3, 4].map((assistGrade) => createPlay({ clear: 3, scratchAuto: true, assistGrade })),
            createPlay({ exScore: 0, totalNotes: 0 }),
        ],
        call: ({ ratePlay }, { value, ...best }) => ratePlay?.(value, { ...best, md5: '', minbp: 0, updatedAt: 0 }),
    }),
]
