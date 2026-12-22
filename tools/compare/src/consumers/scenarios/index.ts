import { bblogScenario } from './bblog'
import { calendarScenario } from './calendar'
import { mailScenario } from './mail'
import { storageScenario } from './storage'
import type { Scenario } from './types'

export const SCENARIOS: Record<string, Scenario> = {
    bblog: bblogScenario,
    storage: storageScenario,
    calendar: calendarScenario,
    mail: mailScenario,
}
