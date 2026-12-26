import { CRON_SECRET as HUB_CRON_SECRET } from '../../../config'
import { PLATFORM_CACHE_CONTROL } from '../../../platform'
import { JOB_STATEMENTS, type CapturedResponse, type CompareCase, type CompareSuite, type UpstreamFixture } from '../../../types'

/** The secret with which the original is told to copy the tables. */
export const CRON_SECRET = 'compare-only-rbms-cron-secret-000000'
const PLAYED_AT = Date.UTC(2026, 0, 10)
const MINUTE_MS = 60 * 1000

const md5Of = (number: number) => number.toString(16).padStart(32, '0')
/** The id that the game gives a course whose charts are only known by these hashes. */
const courseHashOf = (name: string, md5: string[]) => new Bun.CryptoHasher('sha256').update([name, ...md5, ''].join('\n')).digest('hex')
const createCourse = (name: string, first: number, more: Record<string, unknown> = {}) => ({ name, md5: [md5Of(first), md5Of(first + 1)], ...more })
const FIRST_COURSE = 'Stella Skill Simulator 4th st0'
const COURSES = [
    [
        createCourse(FIRST_COURSE, 1, { constraint: ['grade_mirror'], trophy: [{ name: 'gold', missrate: 1.5, scorerate: 90 }] }),
        createCourse('Stella Skill Simulator 4th st1', 3, { constraint: ['grade', 'ln'] }),
    ],
    createCourse('연습 코스', 5),
    { name: '읽지 못하는 코스', md5: ['짧다'] },
]
const createHeader = (name: string, symbol: string, course?: unknown) => ({ name, symbol, data_url: 'score.json', ...(course ? { course } : {}) })
const createEntries = (count: number) =>
    Array.from({ length: count }, (_, index) => ({
        ...{ md5: md5Of(index + 1), sha256: '', title: `곡 ${index + 1}`, artist: `작곡가 ${index % 7}` },
        ...{ level: String(index % 13), url: `https://example.test/${index}`, url_diff: '' },
    }))

const publish = (path: string, content: unknown, status = 200): UpstreamFixture => ({
    match: new RegExp(`stellabms\\.xyz/${path}`),
    status,
    body: JSON.stringify(content),
})

/** The new hub answers in the envelope of its jobs. */
const readJobAnswer = ({ body, ...response }: CapturedResponse): CapturedResponse => ({
    ...response,
    body: JSON.stringify({ success: true, data: JSON.parse(body).data?.result }),
})

/** The jobs belong to no application, so they have the header that the hub adds where nothing else is said. */
const JOB_CACHE_CONTROL = {
    field: 'header cache-control',
    origin: 'private, no-store',
    rust: PLATFORM_CACHE_CONTROL,
    reason: 'hub 의 기본 머리글이다. POST 의 답이라 저장되지 않는다',
}

/** Both sides could agree on giving nobody a dan, so the original has to have given as many as the runs before it earn. */
const requireAwarded = (expected: number | null) => (response: CapturedResponse) => {
    const awarded: unknown = JSON.parse(response.body).data?.tables?.[0]?.awarded
    if (awarded !== expected) throw new Error(`원본이 준 단위가 ${expected}개가 아닙니다: ${awarded}`)
    return {}
}

const refresh = (name: string, awarded: number | null = null): CompareCase<string> => ({
    name,
    save: requireAwarded(awarded),
    request: {
        path: '/api/cron/tables',
        headers: { authorization: `Bearer ${CRON_SECRET}` },
        rust: { method: 'POST', path: '/api/jobs/rbms/refresh-tables', headers: { authorization: `Bearer ${HUB_CRON_SECRET}` } },
    },
    readHubAnswer: readJobAnswer,
    additions: ['header access-control-allow-credentials'],
    knownDifferences: [JOB_CACHE_CONTROL],
    // The last two compare the courses once more when they are stored.
    extraStatements: { count: JOB_STATEMENTS.count + 2, reason: JOB_STATEMENTS.reason },
})

const JUDGE = { pgreat: 600, great: 100, good: 10, bad: 5, poor: 3, miss: 2, fast: 400, slow: 300, combobreak: 8 }
const STAGE = { gauge: 'Class', random: 'Off', lntype: 0 }
/** A run on a course that the server does not know yet. It earns the dan of the course unless something else is said. */
const play = (name: string, player: string, minute: number, change: Record<string, unknown> = {}, actor = player): CompareCase<string> => ({
    name,
    request: {
        method: 'POST',
        path: '/api/courses',
        actor,
        json: {
            ...{ course_hash: courseHashOf(FIRST_COURSE, [md5Of(1), md5Of(2)]), player: { id: player }, clear: 'Normal', judge: JUDGE },
            ...{ ex_score: 1300, max_ex_score: 2000, gauge_value: 12.5, gauge: 'Class', course_gauge: 'LR2' },
            ...{ played_at: PLAYED_AT + minute * MINUTE_MS, assist: [], charts: [{ md5: md5Of(1) }, { md5: md5Of(2) }], stages: [STAGE, STAGE] },
            ...change,
        },
    },
})
/** Only the second and the fourth of these earn something. The owner has the assisted dan of this level from another course. */
const FIRST_RUNS = [
    play('실패한 판', 'p1', 0, { clear: 'Failed', gauge_value: 0 }),
    play('단위를 얻는 판', 'p1', 1),
    play('같은 단위를 다시 얻는 판', 'p1', 2, { clear: 'Hard' }),
    play('도움을 받은 판', 'p2', 3, { assist: ['BPM_GUIDE'] }),
    play('RANDOM 으로 친 판', 'p3', 4, { stages: [STAGE, { ...STAGE, random: 'Random' }] }),
    play('다른 코스에서 이미 얻은 단위의 판', 'owner', 5, { assist: ['BPM_GUIDE'] }, 'game'),
]

const readCatalog: CompareCase<string> = { name: '코스 목록', request: { path: '/api/fe/courses' } }

/** What the daily copy of the tables of another site does. The game reads its answers from the database, so that is what counts. */
export const RBMS_REFRESH_SUITES: CompareSuite<string>[] = [
    {
        name: 'table-refresh',
        upstream: [
            publish('st/header.json', createHeader('Stella', 'st', COURSES)),
            publish('st/score.json', createEntries(600)),
            publish('sl/header.json', createHeader('Satellite', 'sl')),
            publish('sl/score.json', {}, 503),
        ],
        cases: [...FIRST_RUNS, refresh('처음 받는 표', 2), readCatalog, refresh('그대로인 표')],
    },
    {
        name: 'table-refresh-refused',
        upstream: [
            publish('st/header.json', createHeader('Stella', 'st')),
            publish('st/score.json', createEntries(499)),
            publish('sl/header.json', createHeader('Other', 'sl')),
        ],
        cases: [refresh('받아들이지 않는 표'), readCatalog],
    },
]
