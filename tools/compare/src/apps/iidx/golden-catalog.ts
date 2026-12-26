import { resolve } from 'node:path'
import { defineGolden } from '../../golden/types'

const PARSER_FILE = 'src/entities/iidx-rank/catalog/catalog.parser.ts'
const TITLE_FILE = 'src/entities/iidx-rank/catalog/chart-title.ts'
const FETCHED_AT = '2026-10-05T00:00:00.000Z'
const RANKS = ['F', 'E', 'D', 'C', 'B', 'B+', 'A', 'A+', 'S', 'S+']

type SheetName = 'normal' | 'hard' | 'intro'
type Sheets = Record<SheetName, string>
type Edits = Partial<Record<SheetName, [from: string, to: string][]>>
type Parsed = { charts: { title: string; difficulty: string }[] }

/** The three sheets that Google returned are next to the results, so only the changes to them are written down. */
type CatalogInput = { name: string; edits: Edits } | { name: string; sheets: Sheets }

const readSheet = (name: SheetName) => Bun.file(resolve(process.cwd(), `tests/fixtures/iidx-rank/catalog-${name}.html`)).text()
const readSheets = async (): Promise<Sheets> => ({
    normal: await readSheet('normal'),
    hard: await readSheet('hard'),
    intro: await readSheet('intro'),
})

const applyEdits = async (edits: Edits) => {
    const sheets = await readSheets()
    const change = (name: SheetName) => (edits[name] ?? []).reduce((html, [from, to]) => html.replaceAll(from, () => to), sheets[name])
    return { normal: change('normal'), hard: change('hard'), intro: change('intro') }
}

const describeError = (error: unknown) => (error instanceof Error ? error.message : String(error))

/** Titles that show what the titles of the sheets do not: white space, marks, symbols and letters of other scripts. */
const TITLES = [
    '火影',
    'キャトられ恋はモ~モク',
    'キャトられ♥恋はモ～モク',
    '旋律のドグマ～Misérables～',
    'Timepiece phase II (CN Ver.)',
    'a\u{85}b',
    'a\u{FEFF}b',
    '\u{FEFF} a\u{3000} b ',
    'ẞtraße ŒÆ',
    'ℌ①㍿ﬁ',
    'Ｌｉｆｅ',
    'が ガ か\u{3099}',
    'I\u{307}ı',
    'ΑΣ ας',
    '\u{1F3B5}x',
    'x\u{200B}y',
    'Ⓐ ★☆♥♪',
    'é\u{302} q\u{301}',
]

type SmallSheet = {
    count?: string
    versions?: string
    /** The cells of each rank between its two names. The others are empty. */
    cells?: Partial<Record<string, string>>
    style?: string
    ranks?: string[]
    mirror?: (rank: string) => string
    row?: (cells: string) => string
}

const EMPTY_CELLS = '<td></td><td></td>'

const createSheet = ({
    count = '3譜面',
    versions = '<td>1st</td><td>2nd</td>',
    cells = { F: '<td>One<br>Two [H]</td><td>Three[L]</td>' },
    style = '.red{color:#ff0000}.black{color:#000000}',
    ranks = RANKS,
    mirror = (rank) => rank,
    row = (content) => `<tr>${content}</tr>`,
}: SmallSheet = {}) =>
    [
        `<!DOCTYPE html><html><head><style>${style}</style></head><body><table class="other waffle"><tbody>`,
        row(`<th>1</th><td>${count}</td>${versions}<td></td>`),
        ...ranks.map((rank, index) => row(`<th>${index + 2}</th><td>${rank}</td>${cells[rank] ?? EMPTY_CELLS}<td>${mirror(rank)}</td>`)),
        '</tbody></table></body></html>',
    ].join('')

const createIntro = (text: string) => `<table class="waffle"><tr><td>${text}</td></tr></table>`
const INTRO = createIntro('最終更新 2026/09/24')

/** Both sheets are the same unless the second one is given. */
const small = (name: string, normal: SmallSheet, hard = normal, intro = INTRO): CatalogInput => ({
    name,
    sheets: { normal: createSheet(normal), hard: createSheet(hard), intro },
})
const inCells = (name: string, first: string, second = '<td>Three</td>', rest: SmallSheet = {}) =>
    small(name, { cells: { F: first + second }, ...rest })
const dated = (text: string) => small(`갱신일 ${text}`, {}, {}, createIntro(text))

const CATALOG_INPUTS: CatalogInput[] = [
    { name: '원본 그대로', edits: {} },
    { name: '한쪽의 곡 수가 다르다', edits: { normal: [['666譜面', '667譜面']] } },
    { name: '양쪽의 곡 수가 다르다', edits: { normal: [['666譜面', '667譜面']], hard: [['666譜面', '667譜面']] } },
    { name: '곡 하나의 이름이 다르다', edits: { hard: [['Ancient Scapes', 'Ancient Escapes']] } },
    { name: '표의 이름이 바뀌었다', edits: { hard: [['waffle', 'pancake']] } },
    { name: '버전 이름이 다르다', edits: { hard: [['>IIDXRED<', '>IIDX RED<']] } },
    small('작은 표', {}),
    small('소문자와 전각의 랭크', {
        ranks: ['ｆ', ' e ', 'd', 'c', 'b', 'Ｂ＋', 'a', 'a＋', 's', 'ｓ+'],
        cells: { ｆ: '<td>One<br>Two</td><td>Three</td>' },
    }),
    small('전각의 곡 수', { count: '全３ 譜面' }),
    small('곡 수가 0 이다', { count: '0譜面' }),
    small('곡 수가 너무 크다', { count: '9007199254740992譜面' }),
    small('곡 수에 숫자가 없다', { count: '譜面' }),
    small('곡 수가 두 번 있다', { cells: { F: '<td>3譜面</td><td></td>' } }),
    small('곡 수 앞에 숫자 없는 칸이 있다', { count: '譜面</td><td>3譜面' }),
    small('버전이 없다', { versions: EMPTY_CELLS }),
    small('버전이 없는 열에 곡이 있다', { versions: '<td>1st</td><td>\u{FEFF}</td>' }),
    small('버전이 없는 열이 비어 있다', { count: '1譜面', versions: '<td>1st</td><td></td>', cells: { F: '<td>One</td><td> &nbsp;</td>' } }),
    small('버전이 두 열을 차지한다', { versions: '<td colspan="2">1st &amp; 2nd</td>' }),
    small('랭크가 하나 없다', { ranks: RANKS.slice(1) }),
    small('랭크의 순서가 다르다', { ranks: RANKS.toReversed() }),
    small('랭크가 두 번 있다', { ranks: [...RANKS, 'S+'] }),
    small('모르는 랭크의 행은 넘어간다', { ranks: ['?', ...RANKS] }),
    small('양쪽 랭크가 다르다', { mirror: () => 'F' }),
    small('양쪽 랭크의 글자만 다르다', { mirror: (rank) => rank.replace('+', '＋').toLowerCase() }),
    small('닫지 않은 태그', { row: (cells) => `<tr>${cells.replaceAll(/<\/t[dh]>/g, '')}` }),
    small('한쪽에만 있는 곡', { cells: { F: '<td>One<br>Two</td><td>Three</td>' } }, { cells: { F: '<td>One<br>Two</td><td>Four</td>' } }),
    small('버전이 다른 곡', { cells: { F: '<td>One<br>Two</td><td>Three</td>' } }, { cells: { F: '<td>One</td><td>Two<br>Three</td>' } }),
    small(
        '차례와 랭크가 다르다',
        { cells: { F: '<td>One<br>Two</td><td>Three</td>' } },
        { cells: { S: '<td>Two<br>One</td><td></td>', 'B+': '<td></td><td>Three</td>' } },
    ),
    inCells('같은 곡이 두 번 있다', '<td>One<br>One</td>'),
    inCells('같은 id 가 되는 곡이 있다', '<td>One~<br>Ｏｎｅ～</td>'),
    inCells('난이도가 다른 같은 곡', '<td>One<br>One [h]</td>', '<td>One [l]</td>'),
    inCells('난이도의 모양이 아닌 것', '<td>One [X]<br>Two [Ｈ]</td>'),
    inCells('난이도만 있는 줄', '<td>One<br>[H]<br>Two</td>'),
    inCells('빈 줄과 공백', '<td><br> \u{3000}One\u{A0}<br>&nbsp;<br>\u{FEFF}Two\u{85}<br></td>'),
    inCells('여러 태그에 든 줄', '<td><div>One <b>and</b><br>Tw</div>o<!-- 주석 --></td>'),
    inCells('칸 안의 표', '<td>One<br>Two<table><tr><td>?</td><td>x</td><td>x</td><td>x</td></tr></table></td>'),
    inCells('칸 안의 스크립트', '<td>One<script>two</script><br>Two</td>'),
    inCells('두 열을 차지하는 칸', '<td colspan="2">One<br>Two<br>Three</td>', ''),
    inCells('글자가 붙은 병합', '<td colspan=" +2px">One<br>Two<br>Three</td>', ''),
    inCells('빈 병합', '<td colspan="">One<br>Two</td>'),
    inCells('병합이 0 이다', '<td colspan="0">One<br>Two</td>'),
    inCells('병합이 너무 크다', '<td colspan="65">One<br>Two</td>'),
    inCells('빨간 클래스', '<td class="black red">One<br>Two</td>', '<td class="red black">Three</td>'),
    inCells('빨간 글자의 일부', '<td>O<span class="red">n</span>e<br>Two</td>'),
    inCells(
        '물려받은 색을 덮어쓴다',
        '<td class="red"><span class="black">One</span><br>Two</td>',
        '<td class="red"><span style="color:#000">Three</span></td>',
    ),
    inCells('빨간 난이도', '<td>One <span class="red">[H]</span><br>Two<span style="color:#ff0000"> [L]</span></td>'),
    inCells('빨간 공백', '<td><span class="red"> </span>One<br>T<span class="red">\u{FEFF}</span>wo</td>'),
    inCells('색의 여러 모양', '<td style="COLOR : #FF0000 !important ;">One</td>', '<td style="background-color:#ff0000">Two<br>Three</td>'),
    inCells(
        '다른 모양의 빨강',
        '<td style="font:x;color:RGB(255, 0, 0)">One</td>',
        '<td style="color:rgb(255,0,0)">Two</td><td style="color:red">Three</td>',
        {
            versions: '<td>1st</td><td>2nd</td><td>3rd</td>',
            ranks: RANKS,
            cells: {
                F: '<td style="font:x;color:RGB(255, 0, 0)">One</td><td style="color:rgb(255,0,0)">Two</td><td style="color:red">Three</td>',
                ...Object.fromEntries(RANKS.slice(1).map((rank) => [rank, '<td></td><td></td><td></td>'])),
            },
        },
    ),
    inCells('빈 색', '<td class="red" style="color: ">One</td>', '<td class="red" style="color:">Two<br>Three</td>'),
    inCells('여러 규칙', '<td class="red">One</td>', '<td class="RED">Two<br>Three</td>', {
        style: '.red{color:#ff0000}</style><style>.a .red , .b{color:#ff0000}.red{color:#000000}.RED { margin:0;color:#ff0000 }',
    }),
    dated('最終更新2026-9-4'),
    dated('最終更新 ２０２６ / １２ / ３１ 以後'),
    dated('最終更新 2026/2/29'),
    dated('最終更新 2028/2/29'),
    dated('最終更新 2026/13/1'),
    dated('最終更新 2026/0/1'),
    dated('最終更新 0000/1/1'),
    dated('最終更新 0026/1/1'),
    dated('最終更新 0099/12/31'),
    dated('最終更新 0100/1/1'),
    dated('更新 2026/1/1'),
    small('안내 표가 없다', {}, {}, '<p>最終更新 2026/09/24</p>'),
]

export const CATALOG_GOLDEN = [
    defineGolden({
        name: 'catalog',
        file: PARSER_FILE,
        inputs: () => CATALOG_INPUTS,
        call: async ({ parseCatalogSources }, input) => {
            const { normal, hard, intro } = 'sheets' in input ? input.sheets : await applyEdits(input.edits)
            try {
                return { catalog: parseCatalogSources?.(normal, hard, intro, FETCHED_AT) }
            } catch (error) {
                return { error: describeError(error) }
            }
        },
    }),
    defineGolden({
        name: 'catalog-title',
        file: TITLE_FILE,
        inputs: async () => {
            const { parseCatalogSources }: { parseCatalogSources: (...sheets: string[]) => Parsed } = await import(
                resolve(process.cwd(), PARSER_FILE)
            )
            const { normal, hard, intro } = await readSheets()
            const { charts } = parseCatalogSources(normal, hard, intro, FETCHED_AT)
            return [...charts.map(({ title, difficulty }) => ({ title, difficulty })), ...TITLES.map((title) => ({ title, difficulty: 'A' }))]
        },
        call: ({ canonicalChartId, chartMatchKey }, { title, difficulty }) => ({
            id: canonicalChartId?.(title, difficulty),
            matchKey: chartMatchKey?.(title, difficulty),
        }),
    }),
]
