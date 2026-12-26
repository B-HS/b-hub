import type { CompareCase, CompareSuite } from '../../../types'

type Case = CompareCase<string>

const PUBLIC_URL = 'https://rbms.example.test'
const CHART = 'ab'.repeat(32)
/** The new hub names the reason instead of writing a sentence. */
const REASON = [{ pattern: /(?<="reason":")[^"]*(?=")/g, label: 'reason' }]

const get = (name: string, path: string, actor?: string, headers?: Record<string, string>): Case => ({ name, request: { path, actor, headers } })
/** What other games read lies outside of the API in the original. */
const getFile = (name: string, path: string, headers?: Record<string, string>): Case => ({
    name,
    request: { path, headers, rust: { path: `/api/rbms${path}` } },
    // The original takes the address from the request, and the new hub from its settings.
    normalize: [{ pattern: /https?:\/\/[^/"]+(?=\/tables\/)/g, label: 'server' }],
})
/** Pages send their origin with everything that changes something. The original does not look at it. */
const store = (name: string, json: unknown, actor?: string): Case => ({
    name,
    request: { method: 'POST', path: '/api/tables', json, actor, headers: { origin: PUBLIC_URL } },
    normalize: REASON,
})
const FILES = ['insane1', 'stella-st', 'stella-sl', 'blocked'].flatMap((id) => [
    get(`${id} 의 단계`, `/api/fe/tables/${id}`),
    getFile(`${id} 의 머리`, `/tables/${id}/header.json`),
    getFile(`${id} 의 곡`, `/tables/${id}/data.json`),
    get(`${id} 의 내 기록`, `/api/fe/tables/${id}/records`, 'owner'),
])
const UNKNOWN = ['unknown', 'Insane1', '-a', 'a_b', 'a'.repeat(64), 'a'.repeat(65), '%ED%95%9C', 'a%2Fb', 'registered']

const TABLE = {
    id: 'mine',
    name: '내 표',
    url: 'https://b.example.test',
    folders: [{ name: '2', charts: [{ sha256: CHART }, { md5: 'ff', sha256: '01'.repeat(32) }, { md5: 'ee' }] }, { name: '1' }, {}],
    courses: [{ course_hash: 'course-b' }, { course_hash: 'course-a' }, { course_hash: 'nowhere', lntype: 1 }],
    extra: { zeta: 1.5, b: [1, null, { 2: 1, 1: 2 }], 한글: '값' },
}

export const tableSuite: CompareSuite<string> = {
    name: 'tables',
    cases: [
        get('표 목록', '/api/fe/tables'),
        ...FILES,
        getFile('이미 받은 곡', '/tables/insane1/data.json', { 'if-none-match': '"afdb520ce15343394848add244c47a78"' }),
        getFile('달라진 곡', '/tables/insane1/data.json', { 'if-none-match': 'W/"afdb520ce15343394848add244c47a78"' }),
        ...UNKNOWN.flatMap((id) => [get(`없는 표 ${id}`, `/api/fe/tables/${id}`), getFile(`없는 표 ${id} 의 곡`, `/tables/${id}/data.json`)]),
        get('로그인하지 않은 기록', '/api/fe/tables/insane1/records'),
        get('게임 토큰으로 본 기록', '/api/fe/tables/insane1/records', 'p1'),
        get('없는 표의 기록', '/api/fe/tables/nothing/records', 'owner'),
        get('기록이 없는 사람', '/api/fe/tables/insane1/records', 'admin'),
        get('일반 판과 자동 판이 있는 사람의 수치', '/api/auth/me', 'game'),
        get('자동 판이 많은 사람의 수치', '/api/auth/me', 'p1'),
        get('등록한 표 목록', '/api/tables'),
        get('등록한 표', '/api/tables/registered'),
        get('등록하지 않은 표', '/api/tables/insane1'),
        store('로그인하지 않은 등록', TABLE),
        store('관리자가 아닌 사람의 등록', TABLE, 'owner'),
        store('등록', TABLE, 'admin'),
        store('다시 등록', { id: 'mine', folders: [{ name: '새 폴더', charts: [{ sha256: CHART }] }], extra: { a: 1e21 } }, 'admin'),
        store('같은 곡 두 번', { id: 'mine', name: '두 번', folders: [{ charts: [{ sha256: CHART }, { sha256: CHART }] }] }, 'admin'),
        store('같은 코스 두 번', { id: 'mine', name: '코스 두 번', courses: [{ course_hash: 'course-a' }, { course_hash: 'course-a' }] }, 'admin'),
        store('다른 표의 코스', { id: 'aaa', courses: [{ course_hash: 'course-a' }] }, 'admin'),
        store('빈 id', { id: '' }, 'admin'),
        store('틀린 해시', { id: 'mine', folders: [{ charts: [{ sha256: 'AB' }] }] }, 'admin'),
        store('본문이 없는 등록', undefined, 'admin'),
        get('바뀐 표', '/api/tables/mine'),
        get('바뀐 목록', '/api/tables'),
    ],
}
