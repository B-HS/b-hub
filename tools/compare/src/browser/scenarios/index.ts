import type { BrowserSuite } from '../scenario'
import { bangaSuite } from './banga'
import { bblogSuite } from './bblog'
import { calendarSuite } from './calendar'
import { mailSuite } from './mail'
import { resumeSuite } from './resume'
import { rirekisyoSuite } from './rirekisyo'
import { storageSuite } from './storage'
import { weatherSuite } from './weather'

export const SUITES: BrowserSuite[] = [bblogSuite, storageSuite, calendarSuite, mailSuite, resumeSuite, rirekisyoSuite, weatherSuite, bangaSuite]
