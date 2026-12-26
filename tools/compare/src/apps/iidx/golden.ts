import { CATALOG_GOLDEN } from './golden-catalog'
import { COMMUNITY_GOLDEN } from './golden-community'
import { IMPORT_GOLDEN } from './golden-import'
import { createRichTextGolden } from '../../golden/rich-text'
import { defineGolden } from '../../golden/types'

const TITLE_FILE = 'src/entities/iidx-rank/catalog/chart-title.ts'

/** Titles that show one rule each: forms of a letter, kinds of tilde and space, marks, and symbols. */
const TITLES = [
    'Plain Title',
    '  spaces\u{3000}and\u{A0}more  ',
    'ＦＵＬＬ　ＷＩＤＴＨ',
    'ﾊﾝｶｸ ﾀﾞｸﾃﾝ',
    'か\u{3099} と が',
    'wave〜～∼~',
    'Übertreffen café',
    'cafe\u{301}',
    '☆star★ ♪',
    'Æther ÆTHER ß',
    '①②③ ㍿',
    '火影',
    '焱影',
    '한글 제목',
    'İstanbul ı',
    '',
]

export const IIDX_GOLDEN = [
    createRichTextGolden({
        file: 'src/entities/iidx-rank/board/board-rich-text-policy.ts',
        name: 'BOARD_RICH_TEXT_POLICY',
        image: '/api/files/board/3f2b8c1e-5a47-4d9e-9b3a-1c2d3e4f5a6b.png',
    }),
    defineGolden({
        name: 'chart-id',
        file: TITLE_FILE,
        inputs: () => TITLES.flatMap((title) => ['H', 'A', 'L'].map((difficulty) => ({ title, difficulty }))),
        call: ({ canonicalChartId }, { title, difficulty }) => canonicalChartId?.(title, difficulty),
    }),
    defineGolden({
        name: 'chart-match-key',
        file: TITLE_FILE,
        inputs: () => TITLES,
        call: ({ chartMatchKey }, title) => chartMatchKey?.(title, 'A'),
    }),
    ...CATALOG_GOLDEN,
    ...IMPORT_GOLDEN,
    ...COMMUNITY_GOLDEN,
]
