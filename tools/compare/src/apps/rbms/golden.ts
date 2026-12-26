import { defineGolden } from '../../golden/types'
import { RBMS_ACCOUNT_GOLDEN } from './account-golden'
import { RBMS_AI_GOLDEN } from './ai-golden'
import { RBMS_AI_PLAY_GOLDEN } from './ai-play-golden'
import { RBMS_AI_RECORD_GOLDEN } from './ai-record-golden'
import { RBMS_AI_SHARED_GOLDEN } from './ai-shared-golden'
import { RBMS_ANALYSIS_GOLDEN } from './analysis-golden'
import { RBMS_BROWSE_GOLDEN } from './browse-golden'
import { RBMS_COURSE_GOLDEN } from './course-golden'
import { RBMS_FOLDER_GOLDEN } from './folder-golden'
import { PASSWORD_GOLDEN } from './password-golden'
import { RBMS_PLAY_GOLDEN } from './play-golden'
import { RBMS_RATING_GOLDEN } from './rating-golden'
import { RBMS_TABLE_GOLDEN } from './table-golden'
import { RBMS_TRACE_GOLDEN } from './trace-golden'
import { RBMS_TRAINING_GOLDEN } from './training-golden'
import { RBMS_TRAINING_PLAN_GOLDEN } from './training-plan-golden'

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
    PASSWORD_GOLDEN,
    ...RBMS_ACCOUNT_GOLDEN,
    ...RBMS_PLAY_GOLDEN,
    ...RBMS_TABLE_GOLDEN,
    ...RBMS_RATING_GOLDEN,
    ...RBMS_COURSE_GOLDEN,
    ...RBMS_AI_GOLDEN,
    ...RBMS_AI_SHARED_GOLDEN,
    ...RBMS_AI_RECORD_GOLDEN,
    ...RBMS_AI_PLAY_GOLDEN,
    ...RBMS_TRAINING_GOLDEN,
    ...RBMS_TRAINING_PLAN_GOLDEN,
    ...RBMS_ANALYSIS_GOLDEN,
    ...RBMS_FOLDER_GOLDEN,
    ...RBMS_TRACE_GOLDEN,
    ...RBMS_BROWSE_GOLDEN,
]
