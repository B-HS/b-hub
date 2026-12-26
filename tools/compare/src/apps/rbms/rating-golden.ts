import { defineGolden } from '../../golden/types'

type Chart = [md5: string, level: string, title: string]
type Best = [
    account: string,
    md5: string,
    clear: number,
    assistGrade: number,
    exScore: number,
    totalNotes: number,
    minbp: number,
    scratchAuto: boolean,
    updatedAt: number,
]
type Scenario = { tables: { id: string; symbol: string; fetchedAt: number; charts: Chart[] }[]; bests: Best[] }
type Folder = { id: string }
type RatingService = {
    listPoints: () => Promise<Map<string, unknown>>
    getByUserId: (account: string) => Promise<unknown>
    listFolders: (account: string) => Promise<Folder[]>
    getFolder: (params: { userId: string; folderId: string }) => Promise<unknown>
}

const TABLES = [
    { id: 'insane1', symbol: '★', levels: 26, fetchedAt: 0 },
    { id: 'stella-st', symbol: 'st', levels: 13, fetchedAt: 1_790_000_000_000 },
    { id: 'stella-sl', symbol: 'sl', levels: 13, fetchedAt: 1_780_000_000_000 },
    { id: 'blocked', symbol: '', levels: 13, fetchedAt: 0 },
]
const PLAYED_AT = 1_785_000_000_000

const createRandom = (seed: number) => {
    let state = seed
    return (limit: number) => {
        state = (Math.imul(state, 1_664_525) + 1_013_904_223) >>> 0
        return Math.floor((state / 2 ** 32) * limit)
    }
}
const createMd5 = (seed: number) => (Math.imul(seed, 2_654_435_761) >>> 0).toString(16).padStart(8, '0').repeat(4)

/** Charts are in several tables now and then, and players have results with and without an automatic turntable. */
const createScenario = (seed: number, chartCount: number, bestCount: number, skill: number): Scenario => {
    const random = createRandom(seed)
    const tables = TABLES.map(({ levels, ...table }, index) => ({
        ...table,
        charts: Array.from({ length: chartCount }, (_, chart): Chart => {
            const level = index === 0 ? random(levels) + 1 : random(levels)
            return [
                createMd5(chart + index * Math.ceil(chartCount * 0.8)),
                index === 0 && level === levels ? '???' : String(level),
                `곡 ${index}-${chart}`,
            ]
        }),
    }))
    const md5s = [...new Set(tables.flatMap(({ charts }) => charts.map(([md5]) => md5)))]
    const bests = ['a', 'b'].flatMap((account) =>
        [false, true].flatMap((scratchAuto) =>
            md5s
                .filter(() => random(md5s.length) < bestCount)
                .map((md5): Best => {
                    const totalNotes = 200 + random(2800)
                    const clear = scratchAuto ? [1, 3, 3, 3, 8][random(5)]! : random(11)
                    const exScore = Math.min(totalNotes * 2, Math.floor(totalNotes * 2 * (skill + random(100) / 250)))
                    const minbp = random(4) === 0 ? 0 : random(Math.ceil(totalNotes / 8))
                    return [
                        account,
                        md5,
                        clear,
                        clear === 3 && scratchAuto ? random(5) : 0,
                        exScore,
                        totalNotes,
                        minbp,
                        scratchAuto,
                        PLAYED_AT + random(10_000_000),
                    ]
                }),
        ),
    )
    return { tables, bests }
}

const EQUAL: Scenario = {
    tables: [{ id: 'insane1', symbol: '★', fetchedAt: 0, charts: Array.from({ length: 40 }, (_, index) => [createMd5(index), '12', `곡 ${index}`]) }],
    bests: Array.from({ length: 35 }, (_, index) => ['a', createMd5(index), 4, 0, 1555, 1000, index, false, PLAYED_AT]),
}

const readService = async (create: ((deps: unknown) => unknown) | undefined, { tables, bests }: Scenario) => {
    const loaded = tables.map(({ id, symbol, fetchedAt, charts }) => [
        id,
        {
            ...{ id, header: { symbol }, attribution: fetchedAt === 0 ? null : { fetchedAt } },
            entries: charts.map(([md5, level, title]) => ({ md5, level, title, artist: '작곡가' })),
        },
    ])
    const rows = bests.map(([userId, md5, clear, assistGrade, exScore, totalNotes, minbp, scratchAuto, updatedAt]) => ({
        ...{ userId, md5, clear, assistGrade, exScore, totalNotes, minbp, scratchAuto, updatedAt },
    }))
    const service = create?.({
        loadTables: async () => new Map(loaded as [string, unknown][]),
        db: { listBests: async ({ userIds }: { userIds?: string[] }) => rows.filter(({ userId }) => !userIds || userIds.includes(userId)) },
    }) as RatingService
    const accounts = ['a', 'b']
    return {
        points: Object.fromEntries(await service.listPoints()),
        ratings: await Promise.all(accounts.map(async (account) => service.getByUserId(account))),
        folders: await Promise.all(
            accounts.map(async (account) =>
                Promise.all((await service.listFolders(account)).map(async ({ id }) => service.getFolder({ userId: account, folderId: id }))),
            ),
        ),
    }
}

/** What the results of players are worth, from single plays up to the folders that the game shows. */
export const RBMS_RATING_GOLDEN = [
    defineGolden({
        name: 'player-rating',
        file: 'src/server/service/domain/rating/rating.service.ts',
        inputs: () => [
            { tables: [], bests: [] },
            EQUAL,
            createScenario(1, 12, 8, 0.6),
            createScenario(2, 40, 60, 0.5),
            createScenario(3, 45, 70, 0.65),
            createScenario(4, 30, 25, 0.35),
        ],
        call: async ({ createRatingService }, scenario) => readService(createRatingService, scenario),
    }),
]
