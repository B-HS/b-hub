import type { BrowserSuite } from '../scenario'
import { bblogSuite } from './bblog'
import { calendarSuite } from './calendar'
import { mailSuite } from './mail'
import { storageSuite } from './storage'

export const SUITES: BrowserSuite[] = [bblogSuite, storageSuite, calendarSuite, mailSuite]
