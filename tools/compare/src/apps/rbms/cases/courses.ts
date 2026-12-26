import type { CompareCase, CompareSuite } from '../../../types'

const FIRST_DAN = 'ae8ddca1ddec7737a393eddbd3862d2be2e42bb7184365fbc4664efe280ed0d1'
const FIRST_DAN_CHARTS = [
    { md5: 'ae11930223a8f24e91633f1a7864e1eb', sha256: '' },
    { md5: 'cb661ee05c67990012bfd12703ba656c', sha256: '' },
    { md5: '328dbf235f3b6cb2791e71bfb62951f8', sha256: '' },
    { md5: '7c6ca04aa14d07b2c081f4dd35432844', sha256: '' },
]
const OPEN_COURSE = 'compare-played'
const PLAYED_AT = Date.UTC(2026, 0, 10)
const TRUSTED_BUILD = 'a'.repeat(64)
const REFUSED_BUILD = 'b'.repeat(64)
const COURSE_LIMIT_BYTES = 256 * 1024
const DISPLAY_LIMIT_BYTES = 1024

const JUDGE = {
    ...{ pgreat: 600, great: 100, good: 10, bad: 5, poor: 3, miss: 2, fast: 400, slow: 300, combobreak: 8 },
    ...{ epg: 400, lpg: 200, egr: 60, lgr: 40, avgjudge: 1200, empty_poor: 2 },
}
const CLASS_STAGE = { gauge: 'Class', random: 'Off', lntype: 0 }
const SCRATCH_AUTO = { clear: 'LightAssistEasy', scratch_auto: true, assist: ['AUTO_SCRATCH'] }

const createPlay = (player: string, minute: number, change: Record<string, unknown> = {}) => ({
    api_version: 1,
    course_hash: OPEN_COURSE,
    player: { id: player },
    lntype: 0,
    clear: 'Hard',
    ex_score: 1300,
    max_ex_score: 1500,
    judge: JUDGE,
    max_combo: 400,
    gauge_value: 42.5,
    minbp: 12,
    charts: [{ md5: 'c'.repeat(32), sha256: 'd'.repeat(64) }],
    trophy: 'goldmedal',
    played_at: PLAYED_AT + minute * 60_000,
    extra: {},
    ...change,
})

/** A run that earns the first dan of a system. */
const createDanPlay = (player: string, minute: number, change: Record<string, unknown> = {}) =>
    createPlay(player, minute, {
        course_hash: FIRST_DAN,
        clear: 'Normal',
        charts: FIRST_DAN_CHARTS,
        gauge: 'Class',
        course_gauge: 'LR2',
        stages: FIRST_DAN_CHARTS.map(() => CLASS_STAGE),
        ...change,
    })

const get = (name: string, path: string, actor?: string): CompareCase<string> => ({ name, request: { path, actor } })
const submit = (name: string, json: unknown, actor?: string): CompareCase<string> => ({
    name,
    request: { method: 'POST', path: '/api/courses', json, actor },
})
const refuse = (name: string, change: Record<string, unknown>, actor = 'p1') => submit(name, createPlay('p1', 90, change), actor)
const sendText = (name: string, method: string, path: string, body: string, actor: string): CompareCase<string> => ({
    name,
    request: { method, path, body, actor, headers: { 'content-type': 'application/json' } },
})
const show = (name: string, json: unknown, actor?: string): CompareCase<string> => ({
    name,
    request: { method: 'PUT', path: '/api/fe/me/dans/display', json, actor },
})

const ranking = (query = '', course = OPEN_COURSE) => `/api/courses/${course}/ranking${query}`

const readCases: CompareCase<string>[] = [
    // The first request of a server also reads which applications are switched on.
    { ...get('묶음에 든 코스', `/api/courses/${FIRST_DAN}`), extraStatements: { count: 1, reason: '앱의 스위치를 읽는다' } },
    get('곡을 sha256 으로만 아는 코스', '/api/courses/compare-stella-0'),
    get('가져온 코스', '/api/courses/compare-loose'),
    get('조건이 없는 코스', '/api/courses/compare-training'),
    get('대소문자가 다른 코스', '/api/courses/COMPARE-LOOSE'),
    get('없는 코스', '/api/courses/nothing'),
    get('코스 목록', '/api/fe/courses'),
    get('목록의 코스', `/api/fe/courses/${FIRST_DAN}/catalog`),
    get('목록의 SHA-256 코스', '/api/fe/courses/compare-stella-0/catalog'),
    get('조건과 트로피가 있는 코스', '/api/fe/courses/compare-stella-hcn/catalog'),
    get('단위가 없는 코스', '/api/fe/courses/compare-training/catalog'),
    get('모르는 체계의 단위', '/api/fe/courses/compare-unknown-dan/catalog'),
    get('내려간 코스', '/api/fe/courses/compare-stella-old/catalog'),
    get('모르는 출처의 코스', '/api/fe/courses/compare-newer/catalog'),
    get('대소문자가 다른 목록의 코스', '/api/fe/courses/Compare-Training/catalog'),
    get('목록에 없는 코스', '/api/fe/courses/compare-loose/catalog'),
]

const submitCases: CompareCase<string>[] = [
    submit('토큰 없는 판', createPlay('p1', 0)),
    submit('웹의 로그인으로 낸 판', createPlay('owner', 0), 'owner'),
    submit('첫 판', createPlay('p1', 0), 'p1'),
    submit('같은 판', createPlay('p1', 0), 'p1'),
    submit('값이 다른 같은 판', createPlay('p1', 0, { clear: 'Max', rule: 'LR2', assist: ['CUSTOM_JUDGE'] }), 'p1'),
    submit('더 낮은 판', createPlay('p1', 1, { clear: 'Normal' }), 'p1'),
    submit('같은 점수의 판', createPlay('p1', 2), 'p1'),
    submit('더 좋은 판', createPlay('p1', 3, { minbp: 11 }), 'p1'),
    submit('서버가 점수를 세는 판', createPlay('p2', 4, { ex_score: 0, minbp: 0 }), 'p2'),
    submit('SCRATCH AUTO 판', createPlay('p2', 5, { ...SCRATCH_AUTO, gauge: 'ExClass', course_gauge: 'IIDX' }), 'p2'),
    submit('게이지를 모르는 SCRATCH AUTO 판', createPlay('p3', 6, SCRATCH_AUTO), 'p3'),
    submit('높은 게이지의 SCRATCH AUTO 판', createPlay('p3', 7, { ...SCRATCH_AUTO, ex_score: 0, gauge: 'ExHardClass' }), 'p3'),
    submit('일반보다 좋은 SCRATCH AUTO 판', createPlay('p1', 8, { scratch_auto: true, clear: 'ExHard' }), 'p1'),
    submit('일반과 같은 SCRATCH AUTO 판', createPlay('p2', 9, { scratch_auto: true, minbp: 10 }), 'p2'),
    submit('동점', createPlay('p4', 10, { minbp: 11 }), 'p4'),
    submit('실패한 판', createPlay('p5', 11, { clear: 'Failed', trophy: null }), 'p5'),
    submit('도움을 받은 판', createPlay('p5', 12, { assist: ['CUSTOM_JUDGE'], extra: { note: 'kept', ranked_without_assist: 'sent' } }), 'p5'),
    submit('다른 규칙의 판', createPlay('p6', 13, { rule: 'LR2' }), 'p6'),
    submit(
        '믿는 빌드의 판',
        createPlay('p6', 14, { client_build_sha256: TRUSTED_BUILD, client_platform: 'macos', extra: { a: { b: [1, 2.5] } } }),
        'p6',
    ),
    submit('막은 빌드의 판', createPlay('p6', 15, { client_build_sha256: REFUSED_BUILD, assist: ['CUSTOM_JUDGE'] }), 'p6'),
    submit('게임이 보내지 않는 필드', createPlay('p7', 16, { unknown: true, client_platform: 'x'.repeat(40), rule: 'BEATORAJA' }), 'p7'),
    refuse('모르는 규격', { api_version: 2 }),
    refuse('남의 판', { player: { id: 'p2' } }),
    refuse('대소문자가 다른 사람', { player: { id: 'P1' } }),
    refuse('미래의 판', { played_at: Date.UTC(2100, 0, 1) }),
    refuse('맞지 않는 점수', { ex_score: 1299 }),
    refuse('노트보다 많은 판정', { max_ex_score: 1425 }),
    refuse('맞지 않는 BP', { minbp: 9 }),
    refuse('넘치는 판정', { judge: { ...JUDGE, epg: 0, lpg: 0, pgreat: 2_147_483_647 }, ex_score: 0, max_ex_score: 2_147_483_647 }),
    refuse('모르는 램프', { clear: 'Unknown' }),
    refuse('빠진 판정', { judge: undefined }),
    refuse('너무 많은 곡', { charts: Array(65).fill({ md5: '', sha256: '' }) }),
    refuse('틀린 해시', { charts: [{ md5: 'XYZ' }] }),
    refuse('목록인 extra', { extra: [] }),
    refuse('목록으로 적은 사람', { player: ['p1'] }),
    refuse('목록으로 적은 판정', { judge: Array(23).fill(0), ex_score: 0, minbp: 0 }),
    refuse('목록으로 적은 곡', { charts: [['', '']] }),
    refuse('목록으로 적은 스테이지', { stages: [['Class', 'Off', 0]] }),
    sendText('깨진 본문', 'POST', '/api/courses', '{', 'p1'),
    sendText('빈 본문', 'POST', '/api/courses', '', 'p1'),
    sendText('너무 큰 본문', 'POST', '/api/courses', JSON.stringify({ text: 'x'.repeat(COURSE_LIMIT_BYTES) }), 'p1'),
    get('순위', ranking()),
    get('SCRATCH AUTO 를 넣은 순위', ranking('?include_scratch_auto=true')),
    get('라이벌의 순위', ranking('?rival_of=p1')),
    get('라이벌의 SCRATCH AUTO 순위', ranking('?rival_of=p1&include_scratch_auto=TRUE')),
    get('라이벌이 없는 사람의 순위', ranking('?rival_of=p4')),
    get('모르는 사람의 라이벌', ranking('?rival_of=nobody')),
    get('빈 라이벌', ranking('?rival_of=')),
    get('순위의 둘째 쪽', ranking('?limit=2&page=2')),
    get('순위의 먼 쪽', ranking('?limit=2&page=200')),
    get('롱노트 종류를 고른 순위', ranking('?lnmode=1&limit=1e1')),
    get('같은 이름이 둘인 쿼리', ranking('?limit=0&limit=1')),
    get('모르는 코스의 순위', ranking('', 'nothing')),
    ...[
        'limit=0',
        'limit=501',
        'limit=',
        'limit=a',
        'limit=1.5',
        'page=0',
        'page=-1',
        'lnmode=3',
        'include_scratch_auto=1',
        'include_scratch_auto=',
    ].map((query) => get(`순위의 틀린 쿼리 ${query}`, ranking(`?${query}`))),
]

const danCases: CompareCase<string>[] = [
    submit('단위를 얻는 판', createDanPlay('p1', 0), 'p1'),
    submit('단위를 얻은 판을 다시', createDanPlay('p1', 0), 'p1'),
    submit('나중에 다시 얻는 판', createDanPlay('p1', 1, { course_gauge: 'IIDX' }), 'p1'),
    submit('도움을 받아 얻는 판', createDanPlay('p1', 2, { clear: 'AssistEasy', assist: ['CUSTOM_JUDGE'] }), 'p1'),
    submit('SCRATCH AUTO 로 얻는 판', createDanPlay('p2', 3, SCRATCH_AUTO), 'p2'),
    submit('RANDOM 으로 친 판', createDanPlay('p3', 4, { stages: FIRST_DAN_CHARTS.map(() => ({ ...CLASS_STAGE, random: 'Random' })) }), 'p3'),
    submit('실패한 단위 판', createDanPlay('p3', 5, { clear: 'Failed', gauge_value: 0 }), 'p3'),
    submit('옛 게임의 단위 판', createDanPlay('p3', 6, { gauge: undefined, course_gauge: undefined, stages: undefined }), 'p3'),
    submit('막은 빌드의 단위 판', createDanPlay('p3', 7, { client_build_sha256: REFUSED_BUILD, assist: ['CUSTOM_JUDGE'] }), 'p3'),
    submit('모르는 체계의 단위 판', createDanPlay('p3', 8, { course_hash: 'compare-unknown-dan' }), 'p3'),
    get('내 단위 비로그인', '/api/fe/me/dans'),
    get('게임 토큰으로 내 단위', '/api/fe/me/dans', 'p1'),
    get('내 단위', '/api/fe/me/dans', 'owner'),
    get('단위가 없는 사람', '/api/fe/me/dans', 'admin'),
    {
        name: '보이는 단위 비로그인',
        request: {
            ...{ method: 'PUT', path: '/api/fe/me/dans/display', json: { system: 'stella', mode: 'auto' } },
            rustHeaders: { origin: 'https://rbms.example.test' },
        },
    },
    show('숨기기', { system: 'genoside2018_sp', mode: 'hidden' }, 'owner'),
    show('다시 숨기기', { system: 'genoside2018_sp', mode: 'hidden', label: 5, assisted: 'x' }, 'owner'),
    show('하나 고르기', { system: 'genoside2018_sp', mode: 'label', label: '二段' }, 'owner'),
    show('A 단위 고르기', { system: 'genoside2018_sp', mode: 'label', label: '二段', assisted: true }, 'owner'),
    show('없는 A 단위', { system: 'genoside2018_sp', mode: 'label', label: '初段', assisted: true }, 'owner'),
    show('없는 단위', { system: 'genoside2018_sp', mode: 'label', label: '皆伝' }, 'owner'),
    show('대소문자가 다른 단위', { system: 'stella', mode: 'label', label: 'ST0', assisted: true }, 'owner'),
    show('자동으로 되돌리기', { system: 'genoside2018_sp', mode: 'auto' }, 'owner'),
    show('자동을 또 자동으로', { system: 'genoside2018_sp', mode: 'auto' }, 'owner'),
    show('단위 없이 숨기기', { system: 'stella', mode: 'hidden' }, 'admin'),
    ...[
        {},
        { system: 'stella' },
        { system: 'newer_system', mode: 'auto' },
        { system: 'stella', mode: 'everyone' },
        { system: 'stella', mode: 'label' },
        { system: 'stella', mode: 'label', label: '' },
        { system: 'stella', mode: 'label', label: 'x'.repeat(65) },
        { system: 'stella', mode: 'label', label: 'st0', assisted: null },
    ].map((json) => show(`틀린 선택 ${JSON.stringify(json).slice(0, 60)}`, json, 'owner')),
    sendText('너무 큰 선택', 'PUT', '/api/fe/me/dans/display', JSON.stringify({ text: 'x'.repeat(DISPLAY_LIMIT_BYTES) }), 'owner'),
]

export const RBMS_COURSE_SUITES: CompareSuite<string>[] = [
    { name: 'courses', cases: readCases },
    { name: 'course-runs', cases: submitCases },
    { name: 'dans', cases: danCases },
]
