import { resolve } from 'node:path'
import type { CompareCase, CompareSuite, RequestSpec } from '../../../types'

const GOLDEN_DIR = resolve(import.meta.dir, '../../../../golden/iidx')
const EXTENSION_ORIGIN = `chrome-extension://${'a'.repeat(32)}`
const COOLDOWN_MS = 10_100
const MAX_IMPORT_BYTES = 2 * 1024 * 1024
/** The songs of the sample data. */
const CHARTS = { first: `chart-${'1'.repeat(32)}`, second: `chart-${'2'.repeat(32)}`, removed: `chart-${'3'.repeat(32)}` }
const IDS = { owner: '0a000000-0000-4000-8000-000000000001', other: '0a000000-0000-4000-8000-000000000002' }

const PLAYER = { djName: '-TEST-', iidxId: '1234-5678', danRank: '十段', djPoint: 1234.56, playCountSp: 432, playCountDp: 0 }
const RADAR = { NOTES: 128.45, CHORD: 131.22, PEAK: null, CHARGE: 142, SCRATCH: 0, 'SOF-LAN': 124.1 }
const CHART = { chartId: CHARTS.first, title: '첫 곡', difficulty: 'A', level: 12, lamp: 'HARD', scoreGrade: 'AAA', exScore: 3123, missCount: 2 }
const INPUT = {
    version: 2,
    kind: 'iidx-rank-import',
    generatedAt: '2026-02-01T10:05:00.123456Z',
    gameVersion: 34,
    style: 0,
    player: PLAYER,
    notesRadar: RADAR,
    charts: [
        CHART,
        { ...CHART, chartId: `chart-${'4'.repeat(32)}`, title: 'Ｓｅｃｏｎｄ　"SONG" ★', difficulty: 'L', lamp: 'EASY', missCount: null },
        { ...CHART, chartId: CHARTS.removed, title: '사라진 곡' },
        { ...CHART, chartId: `chart-${'5'.repeat(32)}`, title: '다른 레벨', level: 11 },
        { ...CHART, lamp: 'EX_HARD', scoreGrade: null, exScore: 3200 },
        { ...CHART, chartId: CHARTS.removed, title: '사라진 곡의 새 이름', difficulty: 'H' },
    ],
}

type Extra = Partial<RequestSpec<string>>
const get = (name: string, path: string, actor?: string): CompareCase<string> => ({ name, request: { path, actor } })
const importing = (name: string, changes: object = {}, extra: Extra = {}): CompareCase<string> => ({
    name,
    request: { method: 'POST', path: '/api/import/records', json: { ...INPUT, ...changes }, actor: 'owner', ...extra },
})
const importingText = (name: string, body: string, contentType = 'application/json'): CompareCase<string> => ({
    name,
    request: { method: 'POST', path: '/api/import/records', body, headers: { 'content-type': contentType }, actor: 'owner' },
})
/** Waits until the same user may import again. */
const importingLater = (name: string, changes: object = {}, extra: Extra = {}): CompareCase<string> => ({
    name,
    request: () => {
        Bun.sleepSync(COOLDOWN_MS)
        return { method: 'POST', path: '/api/import/records', json: { ...INPUT, ...changes }, actor: 'owner', ...extra }
    },
})
const saving = (name: string, json: unknown, extra: Extra = {}): CompareCase<string> => ({
    name,
    request: { method: 'PATCH', path: '/api/records', json, actor: 'owner', ...extra },
})
const savingFirst = (name: string, changes: object, extra: Extra = {}) => saving(name, { chartId: CHARTS.first, lamp: 'CLEAR', ...changes }, extra)
const refreshing = (name: string, extra: Extra = {}): CompareCase<string> => ({
    name,
    request: { method: 'POST', path: '/api/cache/refresh', actor: 'owner', ...extra },
})
const syncing = (name: string, extra: Extra = {}): CompareCase<string> => ({
    name,
    request: { method: 'POST', path: '/api/catalog/sync', actor: 'admin', ...extra },
})

export const importSuite: CompareSuite<string> = {
    name: 'import',
    cases: [
        get('가져오기 전의 상태', '/api/import/status', 'owner'),
        get('비로그인의 상태', '/api/import/status'),
        importing('비로그인', {}, { actor: undefined }),
        importing('끝난 로그인', {}, { actor: 'expired' }),
        importing('다른 출처', {}, { headers: { origin: 'https://evil.example.test' } }),
        importing('모르는 확장', {}, { headers: { origin: `chrome-extension://${'b'.repeat(32)}` } }),
        importing('출처가 null', {}, { headers: { origin: 'null' } }),
        importing('다른 계정의 화면', {}, { headers: { 'x-viewer-id': IDS.other } }),
        importing('계정 번호가 비었다', {}, { headers: { 'x-viewer-id': '' } }),
        importing('비로그인과 다른 출처', {}, { actor: undefined, headers: { origin: 'https://evil.example.test' } }),
        importingText('JSON 이 아닌 형식', JSON.stringify(INPUT), 'text/plain'),
        importingText('깨진 본문', '{"version":'),
        importingText('빈 본문', ''),
        importingText('배열', '[]'),
        importingText('null', 'null'),
        importingText('BOM 이 있는 틀린 본문', '\u{feff}{}'),
        importing('상한을 넘는 본문', { memo: 'a'.repeat(MAX_IMPORT_BYTES) }),
        importing('상한 안의 틀린 본문', { memo: 'a'.repeat(MAX_IMPORT_BYTES - 5_000) }),
        importing('옛 버전', { version: 1 }),
        importing('DP', { style: 1 }),
        importing('DP 이면서 틀린 값', { style: 1, gameVersion: 0 }),
        importing('가져오기'),
        importing('바로 다시 가져오기'),
        importing('바로 다시 가져온 틀린 본문', { version: 1 }),
        get('가져온 기록', '/api/records', 'owner'),
        get('가져온 뒤의 상태', '/api/import/status', 'owner'),
        importing(
            '확장이 넘긴 화면',
            { player: null, notesRadar: null },
            { actor: 'other', headers: { 'x-import-channel': 'extension', 'x-viewer-id': IDS.other } },
        ),
        get('플레이어를 모르는 상태', '/api/import/status', 'other'),
        importing('확장이 직접', { charts: [] }, { actor: 'admin', headers: { origin: EXTENSION_ORIGIN } }),
        get('곡이 없는 가져오기의 상태', '/api/import/status', 'admin'),
        savingFirst('가져온 기록에 메모만', { lamp: 'EX_HARD', memo: '메모만' }),
        importingLater('메모를 고친 뒤의 같은 파일', { player: { ...PLAYER, djName: null }, notesRadar: null }),
        get('앞의 플레이어가 남은 상태', '/api/import/status', 'owner'),
        importingLater('앞날의 파일', {
            generatedAt: '9999-12-31T23:59:59Z',
            charts: [
                { ...CHART, lamp: 'FULL_COMBO', scoreGrade: null, exScore: null, missCount: 0 },
                { ...CHART, chartId: CHARTS.second, lamp: 'NO_PLAY' },
            ],
        }),
        get('마지막 기록', '/api/records', 'owner'),
    ],
}

export const recordRuleSuite: CompareSuite<string> = {
    name: 'record-rules',
    cases: [
        savingFirst('메모만 바꾸기', { scoreGrade: 'AA', memo: '새 메모' }),
        savingFirst('아무것도 바꾸지 않기', {}),
        savingFirst('램프 바꾸기', { lamp: 'HARD' }),
        savingFirst('랭크 지우기', { lamp: 'HARD', scoreGrade: null }),
        savingFirst('메모 지우기', { lamp: 'HARD', memo: '' }),
        savingFirst('NO_PLAY 로 되돌리기', { lamp: 'NO_PLAY' }),
        savingFirst('모르는 칸', { lamp: 'EASY', exScore: 1, missCount: 2, source: 'eamusement', updatedAt: 'x' }),
        saving('없던 기록의 NO_PLAY', { chartId: CHARTS.second, lamp: 'NO_PLAY' }),
        saving('없던 기록의 메모', { chartId: CHARTS.second, lamp: 'NO_PLAY', memo: ' 앞뒤의 빈칸 ' }),
        savingFirst('500자의 메모', { memo: '가'.repeat(500) }),
        savingFirst('501자의 메모', { memo: '가'.repeat(501) }),
        savingFirst('그림 글자 500개의 메모', { memo: '😀'.repeat(500) }),
        savingFirst('그림 글자 501개의 메모', { memo: '😀'.repeat(501) }),
        savingFirst('null 인 메모', { memo: null }),
        savingFirst('빈 랭크', { scoreGrade: '' }),
        savingFirst('숫자인 램프', { lamp: 1 }),
        saving('곡이 없다', { lamp: 'HARD' }),
        saving('목록에서 빠진 곡', { chartId: CHARTS.removed, lamp: 'HARD' }),
        saving('틀린 곡 번호', { chartId: 'chart-1', lamp: 'HARD' }),
        savingFirst('기본 상한을 넘는 본문', { more: 'a'.repeat(4096) }),
        savingFirst('비로그인의 저장', {}, { actor: undefined }),
        savingFirst('확장의 저장', {}, { headers: { origin: EXTENSION_ORIGIN } }),
        savingFirst('다른 계정의 화면의 저장', {}, { headers: { 'x-viewer-id': IDS.other } }),
        savingFirst('같은 계정의 화면의 저장', {}, { headers: { 'x-viewer-id': IDS.owner } }),
        refreshing('다시 읽기'),
        refreshing('비로그인의 다시 읽기', { actor: undefined }),
        refreshing('다른 출처의 다시 읽기', { headers: { origin: 'https://evil.example.test' } }),
        refreshing('다른 계정의 화면의 다시 읽기', { headers: { 'x-viewer-id': IDS.other } }),
        get('남의 기록이 섞이지 않는다', '/api/records', 'other'),
    ],
}

const createSheet = async (gid: string, name: string) => ({
    match: new RegExp(`/pubhtml/sheet\\?headers=false&gid=${gid}$`),
    headers: { 'content-type': 'text/html; charset=utf-8' },
    body: await Bun.file(resolve(GOLDEN_DIR, `catalog-${name}.html`)).text(),
})

export const catalogSyncSuite: CompareSuite<string> = {
    name: 'catalog-sync',
    upstream: [await createSheet('1873149697', 'normal'), await createSheet('0', 'hard'), await createSheet('1525735813', 'intro')],
    cases: [
        syncing('비로그인의 갱신', { actor: undefined }),
        syncing('회원의 갱신', { actor: 'owner' }),
        syncing('다른 출처의 갱신', { headers: { origin: 'https://evil.example.test' } }),
        syncing('다른 계정의 화면의 갱신', { headers: { 'x-viewer-id': IDS.owner } }),
        syncing('관리자의 갱신'),
        syncing('바로 다시 갱신'),
        saving('목록에서 빠진 앞의 곡', { chartId: CHARTS.first, lamp: 'HARD' }),
        get('빠진 곡의 기록', '/api/records', 'owner'),
        importing('새 목록으로 가져오기', {
            charts: [
                { ...CHART, chartId: `chart-${'9'.repeat(32)}`, title: '旋律のドグマ~Miserables~' },
                { ...CHART, chartId: `chart-${'8'.repeat(32)}`, title: 'Timepiece phase II (CN Ver.)' },
                { ...CHART, chartId: `chart-${'7'.repeat(32)}`, title: '火影' },
                { ...CHART, chartId: `chart-${'6'.repeat(32)}`, title: 'クロスゲート' },
            ],
        }),
    ],
}
