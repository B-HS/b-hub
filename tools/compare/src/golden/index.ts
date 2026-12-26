import { IIDX_GOLDEN } from '../apps/iidx/golden'
import { LAZY_GOLDEN } from '../apps/lazy/golden'
import { LUCK_GOLDEN } from '../apps/luck/golden'
import { RBMS_GOLDEN } from '../apps/rbms/golden'
import { SHARED_GOLDEN } from '../apps/shared/golden'
import { TRIP_GOLDEN } from '../apps/trip/golden'
import type { GoldenFunction } from './types'

export const GOLDEN_FUNCTIONS: Record<string, GoldenFunction[]> = {
    iidx: IIDX_GOLDEN,
    lazy: LAZY_GOLDEN,
    luck: LUCK_GOLDEN,
    rbms: RBMS_GOLDEN,
    shared: SHARED_GOLDEN,
    trip: TRIP_GOLDEN,
}
