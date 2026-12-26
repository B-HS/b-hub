import type { CapturedResponse, CompareCase, CompareSuite, RequestSpec, Saved } from '../../../types'

const FOLDERS = '/api/fe/me/folders'
const OWN = 'uf_a0000000000000000000000000000a'
const FOREIGN = 'uf_b0000000000000000000000000000b'
const FUTURE = 'uf_c0000000000000000000000000000c'
const UNKNOWN = 'uf_dddddddddddddddddddddddddddddd'
const PLAYED = '3c'.repeat(16)
const TRAINING = '1a'.repeat(16)
/** The first chart of the table that comes with both servers. */
const LISTED = '0077fe17f69a9db8922c16ac00df960f'
const WRITE_LIMIT_BYTES = 512 * 1024
const NORMALIZERS = [
    { pattern: /(?<="updated_at":)1[789]\d{11}/g, label: 'now' },
    // The original takes it from the request, and the new hub from its settings.
    { pattern: /https?:[/][/][^/"]+(?=[/]api[/]training[/])/g, label: 'site' },
]
const LOCK = { count: 1, reason: '한도와 순서가 동시에 와도 맞게 계정의 행을 잠근다' }
const FIRST_REQUEST = { count: 1, reason: '앱의 스위치를 읽는다' }

type Case = CompareCase<string>
type Request = RequestSpec<string> | ((saved: Saved) => RequestSpec<string>)

const describe = (name: string, request: Request, more: Partial<Case> = {}): Case => ({ name, request, normalize: NORMALIZERS, ...more })
const get = (name: string, path: string, actor: string | undefined = 'owner') => describe(name, { path, actor })
const send = (name: string, method: string, path: string, json: unknown, more: Partial<Case> = {}, actor = 'owner') =>
    describe(name, { method, path, json, actor }, more)
const sendText = (name: string, method: string, path: string, body: string) =>
    describe(name, { method, path, body, actor: 'owner', headers: { 'content-type': 'application/json' } })
const saveTime = ({ body }: CapturedResponse) => ({ time: String((JSON.parse(body) as { data: { updated_at: number } }).data.updated_at) })
const saveAs =
    (name: string) =>
    ({ body }: CapturedResponse) => ({ [name]: (JSON.parse(body) as { data: { id: string } }).data.id })

const itemsOf = (folder: string) => FOLDERS + '/' + folder + '/items'
const md5Of = (number: number) => number.toString(16).padStart(32, '0')
const itemsFrom = (first: number, count: number) => Array.from({ length: count }, (_, index) => ({ md5: md5Of(first + index), title: 't' }))

const editCases: Case[] = [
    { ...get('있던 폴더의 목록', FOLDERS), extraStatements: FIRST_REQUEST },
    get('훈련곡이 있는 폴더', FOLDERS + '/' + OWN),
    get('남의 폴더', FOLDERS + '/' + FOREIGN),
    get('없는 폴더', FOLDERS + '/' + UNKNOWN),
    get('틀린 id', FOLDERS + '/x'),
    get('대문자 id', FOLDERS + '/' + OWN.toUpperCase()),
    get('비로그인 목록', FOLDERS, ''),
    get('게임 토큰으로 목록', FOLDERS, 'p1'),
    send('만들기', 'POST', FOLDERS, { name: ' 새 폴더 ', description: '메모' }, { extraStatements: LOCK, save: saveAs('made') }),
    send('둘째 만들기', 'POST', FOLDERS, { name: 'b' }, { extraStatements: LOCK, save: saveAs('second') }),
    send('같은 이름', 'POST', FOLDERS, { name: 'B' }),
    ...[{}, { name: '' }, { name: 'a\nb' }, { name: 1 }, { name: 'a', description: null }, { name: 'a'.repeat(65) }].map((json) =>
        send('틀린 이름 ' + JSON.stringify(json).slice(0, 40), 'POST', FOLDERS, json),
    ),
    sendText('깨진 본문', 'POST', FOLDERS, '{'),
    sendText('빈 본문', 'POST', FOLDERS, ''),
    sendText('너무 큰 본문', 'POST', FOLDERS, JSON.stringify({ name: 'x'.repeat(WRITE_LIMIT_BYTES) })),
    send('이름 바꾸기', 'PATCH', FOLDERS + '/' + OWN, { name: '바꾼 이름' }, { extraStatements: LOCK }),
    send('설명 비우기', 'PATCH', FOLDERS + '/' + OWN, { description: '' }, { extraStatements: LOCK }),
    send('있는 이름으로', 'PATCH', FOLDERS + '/' + OWN, { name: 'b' }),
    send('바꿀 것 없이', 'PATCH', FOLDERS + '/' + OWN, {}),
    send('남의 폴더 이름', 'PATCH', FOLDERS + '/' + FOREIGN, { name: 'c' }),
    describe('순서 바꾸기', ({ made = '', second = '' }) => ({
        ...{ method: 'PUT', path: FOLDERS + '/order', actor: 'owner' },
        json: { folder_ids: [second, OWN, made] },
    })),
    send('빠진 순서', 'PUT', FOLDERS + '/order', { folder_ids: [OWN] }),
    send('겹친 순서', 'PUT', FOLDERS + '/order', { folder_ids: [OWN, OWN, OWN] }),
    send('틀린 순서', 'PUT', FOLDERS + '/order', { folder_ids: ['x'] }),
    describe('지우기', ({ second = '' }) => ({ method: 'DELETE', path: FOLDERS + '/' + second, actor: 'owner' }), { extraStatements: LOCK }),
    describe('지운 폴더 지우기', ({ second = '' }) => ({ method: 'DELETE', path: FOLDERS + '/' + second, actor: 'owner' })),
    send('남의 폴더 지우기', 'DELETE', FOLDERS + '/' + FOREIGN, undefined),
    get('마지막 목록', FOLDERS),
]

const itemCases: Case[] = [
    {
        ...send('곡 넣기', 'POST', itemsOf(OWN), {
            items: [
                { md5: PLAYED.toUpperCase(), title: '보낸 제목', artist: '보낸 작곡가', note: ' 메모 ' },
                { md5: LISTED, title: '보낸 제목' },
                { md5: 'd'.repeat(32), sha256: 'D'.repeat(64), title: ' a\nb ', artist: 'x'.repeat(300) },
                { md5: 'd'.repeat(32) },
                { md5: TRAINING },
            ],
        }),
        extraStatements: FIRST_REQUEST,
        save: saveTime,
    },
    get('넣은 뒤의 폴더', FOLDERS + '/' + OWN),
    send('이미 든 곡', 'POST', itemsOf(OWN), { items: [{ md5: PLAYED }] }, { extraStatements: LOCK }),
    get('곡이 든 폴더', FOLDERS + '/containing/' + PLAYED.toUpperCase()),
    get('아무 데도 없는 곡', FOLDERS + '/containing/' + 'e'.repeat(32)),
    get('틀린 곡', FOLDERS + '/containing/x'),
    ...[{}, { items: [] }, { items: [{}] }, { items: [[PLAYED]] }, { items: [{ md5: PLAYED, note: 'a\tb' }] }, { items: itemsFrom(0, 501) }].map(
        (json) => send('틀린 곡 ' + JSON.stringify(json).slice(0, 50), 'POST', itemsOf(OWN), json),
    ),
    send('남의 폴더에 넣기', 'POST', itemsOf(FOREIGN), { items: [{ md5: PLAYED }] }),
    send('없는 폴더에 넣기', 'POST', itemsOf(UNKNOWN), { items: [{ md5: PLAYED }] }),
    send('곡 빼기', 'POST', itemsOf(OWN) + '/remove', { md5s: ['D'.repeat(32), 'd'.repeat(32), 'e'.repeat(32)] }),
    send('없는 곡 빼기', 'POST', itemsOf(OWN) + '/remove', { md5s: ['e'.repeat(32)] }),
    send('곡 없이 빼기', 'POST', itemsOf(OWN) + '/remove', { md5s: [] }),
    send('남의 폴더에서 빼기', 'POST', itemsOf(FOREIGN) + '/remove', { md5s: [TRAINING] }),
    describe('늦은 저장', ({ time }) => ({
        ...{ method: 'PUT', path: itemsOf(OWN), actor: 'owner' },
        json: { items: [], base_updated_at: Number(time) },
    })),
    {
        ...send('통째로 저장', 'PUT', itemsOf(OWN), {
            items: [
                { md5: LISTED, note: '새 메모', title: '다른 제목' },
                { md5: 'f'.repeat(32), title: '새 곡' },
                { md5: 'F'.repeat(32) },
                { md5: PLAYED },
            ],
            name: '저장한 이름',
            description: '저장한 설명',
        }),
        save: saveTime,
    },
    describe('맞는 시각으로 저장', ({ time }) => ({
        ...{ method: 'PUT', path: itemsOf(OWN), actor: 'owner' },
        json: { items: [{ md5: PLAYED }], base_updated_at: Number(time) },
    })),
    get('저장한 뒤의 폴더', FOLDERS + '/' + OWN),
    send('비우기', 'PUT', itemsOf(OWN), { items: [] }),
    send('가득 채우기', 'PUT', itemsOf(OWN), { items: itemsFrom(0, 2000) }),
    send('가득 찬 폴더에 넣기', 'POST', itemsOf(OWN), { items: itemsFrom(1999, 2) }),
    send('가득 찬 폴더에 이미 든 곡', 'POST', itemsOf(OWN), { items: itemsFrom(0, 500) }, { extraStatements: LOCK }),
    send('너무 많은 곡', 'PUT', itemsOf(OWN), { items: itemsFrom(0, 2001) }),
    send('틀린 시각', 'PUT', itemsOf(OWN), { items: [], base_updated_at: -1 }),
    send('빈 이름으로 저장', 'PUT', itemsOf(OWN), { items: [], name: ' ' }),
    send('남의 폴더에 저장', 'PUT', itemsOf(FOREIGN), { items: [] }),
]

const inGame = (player: string, folder = '') => '/api/players/' + player + '/folders' + folder
const gameCases: Case[] = [
    { ...get('게임의 목록', inGame('p1'), 'p1'), extraStatements: FIRST_REQUEST },
    get('게임의 폴더', inGame('p1', '/' + FUTURE), 'p1'),
    get('세션으로 읽는 게임의 목록', inGame('owner')),
    get('훈련곡이 있는 게임의 폴더', inGame('owner', '/' + OWN)),
    get('비로그인', inGame('p1'), ''),
    get('남의 목록', inGame('p2'), 'p1'),
    get('대문자로 쓴 자기 이름', inGame('P1'), 'p1'),
    get('남의 폴더 id', inGame('p1', '/' + OWN), 'p1'),
    get('없는 폴더', inGame('p1', '/' + UNKNOWN), 'p1'),
    get('틀린 폴더', inGame('p1', '/x'), 'p1'),
    get('기록이 없는 사람의 수치 폴더', inGame('p1', '/rating_counted'), 'p1'),
    get('기록이 있는 사람의 목록', inGame('p2'), 'p2'),
    get('셈에 드는 곡의 폴더', inGame('p2', '/rating_counted'), 'p2'),
    get('수치를 올릴 곡의 폴더', inGame('p2', '/rating_candidates'), 'p2'),
    get('모르는 수치 폴더', inGame('p1', '/rating_other'), 'p1'),
]

const quotaCases: Case[] = [
    { ...send('첫 폴더', 'POST', FOLDERS, { name: '0' }), extraStatements: { count: 2, reason: FIRST_REQUEST.reason + ', ' + LOCK.reason } },
    ...Array.from({ length: 48 }, (_, index) => send('폴더 ' + (index + 2), 'POST', FOLDERS, { name: String(index + 1) }, { extraStatements: LOCK })),
    send('쉰한 번째 폴더', 'POST', FOLDERS, { name: 'over' }),
    ...Array.from({ length: 11 }, (_, index) => send('한도까지 쓰기 ' + index, 'POST', FOLDERS, {})),
    get('쓰기와 따로 세는 읽기', FOLDERS),
]

export const RBMS_FOLDER_SUITES: CompareSuite<string>[] = [
    { name: 'folders', cases: editCases },
    { name: 'folder-items', cases: itemCases },
    { name: 'folders-in-game', cases: gameCases },
    { name: 'folder-quota', cases: quotaCases },
]
