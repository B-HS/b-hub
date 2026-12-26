import { hubApp } from './hub'
import { iidxApp } from './iidx/app'
import { lazyApp } from './lazy/app'
import { luckApp } from './luck/app'
import { rbmsApp } from './rbms/app'
import { tripApp } from './trip/app'
import type { AppName, CompareApp } from './types'

export const APPS: Record<AppName, CompareApp> = { hub: hubApp, luck: luckApp, lazy: lazyApp, iidx: iidxApp, trip: tripApp, rbms: rbmsApp }
