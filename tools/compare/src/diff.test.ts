import { describe, expect, test } from 'bun:test'
import {
    compareActionResponses,
    compareNumberForms,
    compareResponses,
    compareTables,
    findChangedRows,
    isHubHeader,
    isKeptPrivate,
    isKnown,
    isOwnOrigin,
    isPersonal,
} from './diff'
import { normalizeText } from './normalize'
import type { CapturedResponse } from './types'

const createResponse = (overrides: Partial<CapturedResponse> = {}): CapturedResponse => ({
    status: 200,
    headers: [['content-type', 'application/json']],
    body: '{"a":1,"b":{"c":[1,2]}}',
    isBinary: false,
    ...overrides,
})

const findFields = (origin: CapturedResponse, rust: CapturedResponse, method?: string) =>
    compareResponses(origin, rust, [], method).map(({ field }) => field)

describe('성공 응답 비교', () => {
    test('키 순서와 charset 표기는 차이가 아니다', () => {
        const rust = createResponse({ headers: [['content-type', 'application/json; charset=utf-8']], body: '{"b":{"c":[1,2]},"a":1}' })
        expect(findFields(createResponse(), rust)).toEqual([])
    })

    test('값, 누락, 길이 차이를 경로로 알려준다', () => {
        expect(findFields(createResponse(), createResponse({ body: '{"a":"1","b":{"c":[1]}}' }))).toEqual(['body.a', 'body.b.c[1]'])
    })

    test('null 과 누락을 구분한다', () => {
        expect(findFields(createResponse({ body: '{"a":null}' }), createResponse({ body: '{}' }))).toEqual(['body.a'])
    })

    test('여러 set-cookie 를 모두 비교한다', () => {
        const origin = createResponse({
            headers: [
                ['content-type', 'application/json'],
                ['set-cookie', 'a=1'],
                ['set-cookie', 'b=2'],
            ],
        })
        expect(findFields(origin, createResponse())).toEqual(['header set-cookie'])
    })

    test('바이너리 본문은 그대로 비교한다', () => {
        expect(findFields(createResponse({ isBinary: true, body: 'aa' }), createResponse({ isBinary: true, body: 'bb' }))).toEqual(['body'])
    })
})

describe('실패 응답 비교', () => {
    const envelope = createResponse({ status: 404, body: '{"success":false,"error":{"code":"NOT_FOUND","message":"없음"}}' })

    test('상태 코드가 다르면 상태만 보고한다', () => {
        expect(findFields(envelope, createResponse({ status: 405 }))).toEqual(['status'])
    })

    test('오류 코드와 메시지를 비교한다', () => {
        expect(findFields(envelope, createResponse({ status: 404, body: '{"error":{"code":"OTHER","message":"없음"}}' }))).toEqual(['error.code'])
    })

    test('입력 오류의 문구는 원본이 문구의 이름을 줄 때만 비교한다', () => {
        const refuse = (message: string, code = 'VALIDATION_ERROR') =>
            createResponse({ status: 400, body: JSON.stringify({ success: false, error: { code, message } }) })
        expect(findFields(refuse('error.idempotencyKeyConflict'), refuse('error.confirmationRequired'))).toEqual(['error.message'])
        expect(findFields(refuse('error.invalidPagination'), refuse('error.invalidPagination'))).toEqual([])
        expect(findFields(refuse('Invalid input: expected string'), refuse('error.invalidInput'))).toEqual([])
        expect(findFields(refuse('Invalid input: expected string'), refuse('error.invalidInput', 'OTHER'))).toEqual(['error.code'])
    })

    test('원본이 봉투가 아니면 Rust 가 봉투를 쓰는지만 본다', () => {
        const plainText = createResponse({ status: 404, headers: [['content-type', 'text/plain']], body: '404 Not Found' })
        expect(findFields(plainText, envelope)).toEqual([])
        expect(findFields(plainText, createResponse({ status: 404, body: 'Not Found' }))).toEqual(['오류 봉투'])
    })
})

describe('일부러 다르게 한 머리글', () => {
    const PUBLIC = 'public, max-age=0, must-revalidate'
    const withHeader = (name: string, value: string) =>
        createResponse({
            headers: [
                ['content-type', 'application/json'],
                [name, value],
            ],
        })
    const findFirst = (name: string, origin: string, rust: string) => {
        const [difference] = compareResponses(withHeader(name, origin), withHeader(name, rust))
        if (!difference) throw new Error('차이가 없습니다')
        return difference
    }

    test('개인의 응답만 저장하지 않게 하는 것을 허용한다', () => {
        expect(isKeptPrivate(findFirst('cache-control', PUBLIC, 'private, no-store'))).toBe(true)
        expect(isKeptPrivate(findFirst('cache-control', 'public, max-age=3600', 'private, no-store'))).toBe(false)
        expect(isKeptPrivate(findFirst('cache-control', PUBLIC, 'no-store'))).toBe(false)
        const answer = createResponse()
        expect(isPersonal({ path: '/api/calendar/groups', actor: 'user' }, answer)).toBe(true)
        expect(isPersonal({ path: '/api/calendar/groups', headers: { cookie: 'a=1' } }, answer)).toBe(true)
        expect(isPersonal({ path: '/api/calendar/admin/events?page=1' }, answer)).toBe(true)
        expect(isPersonal({ path: '/api/auth/sign-in/social' }, withHeader('set-cookie', 'a=1'))).toBe(true)
        expect(isPersonal({ path: '/api/blog/posts' }, answer)).toBe(false)
    })

    test('Rust 에만 보낸 출처를 허용한다', () => {
        const difference = findFirst('access-control-allow-origin', 'https://blog.gumyo.net', 'https://gumyo.net')
        expect(isOwnOrigin({ path: '/', rustHeaders: { origin: 'https://gumyo.net' } }, difference)).toBe(true)
        expect(isOwnOrigin({ path: '/' }, difference)).toBe(false)
    })
})

test('preflight 는 204 와 200 을 같게 본다', () => {
    const origin = createResponse({ status: 204, headers: [], body: '' })
    const rust = createResponse({ headers: [], body: '' })
    expect(findFields(origin, rust, 'OPTIONS')).toEqual([])
    expect(findFields(origin, rust, 'DELETE')).toEqual(['status'])
})

test('현재에 가까운 밀리초 UTC 시각만 치환한다', () => {
    const now = Date.parse('2026-12-22T12:00:00.000Z')
    expect(normalizeText('2026-12-22T12:00:01.123Z 2026-01-01T00:00:00.000Z', [], now)).toBe('<now> 2026-01-01T00:00:00.000Z')
    expect(normalizeText('2026-12-22T12:00:01.123456Z', [], now)).toBe('2026-12-22T12:00:01.123456Z')
})

test('요청 하나가 바꾼 행만 비교한다', () => {
    const before = new Map([['tags', ['1', '2']]])
    const changes = findChangedRows(before, new Map([['tags', ['2', '3']]]))
    expect(changes.get('tags')).toEqual(['삭제 1', '추가 3'])
    expect(compareTables(changes, findChangedRows(before, before)).map(({ field }) => field)).toEqual(['table tags'])
})

describe('Server Action 과 주소의 비교', () => {
    const findDifferent = (origin: Partial<CapturedResponse>, rust: Partial<CapturedResponse>) =>
        compareActionResponses(createResponse(origin), createResponse(rust)).map(({ field }) => field)
    const refused = '{"success":false,"error":{"code":"NOT_FOUND","message":"없음","status":404}}'

    test('성공은 상태의 숫자를 보지 않고 값을 본다', () => {
        expect(findDifferent({ body: '{"success":true,"data":{"id":1}}' }, { status: 201, body: '{"success":true,"data":{"id":1}}' })).toEqual([])
        expect(findDifferent({ body: '{"success":true,"data":{"id":1}}' }, { body: '{"success":true,"data":{"id":2}}' })).toEqual(['body.data.id'])
    })

    test('실패는 답에 든 상태와 코드를 본다', () => {
        expect(findDifferent({ body: refused }, { status: 404, body: refused })).toEqual([])
        expect(findDifferent({ body: refused }, { status: 403, body: refused })).toEqual(['status'])
        expect(findDifferent({ body: refused }, { status: 404, body: refused.replace('NOT_FOUND', 'OTHER') })).toEqual(['error.code'])
        expect(findDifferent({ body: refused }, {})).toEqual(['status'])
        expect(findDifferent({}, { status: 500, body: refused })).toEqual(['status'])
    })

    test('로그인 화면으로 보내는 것은 401 과 같다', () => {
        const unauthorized = { status: 401, body: '{"success":false,"error":{"code":"UNAUTHORIZED","message":"로그인"}}' }
        expect(findDifferent({ status: 307, body: '' }, unauthorized)).toEqual([])
    })
})

test('정수에 붙은 소수점을 찾는다', () => {
    const find = (origin: string, rust: string) => compareNumberForms(origin, rust).map(({ field }) => field)
    expect(find('{"a":[1,2.5]}', '{"a":[1.0,2.5]}')).toEqual(['body.a[0] 숫자 모양'])
    expect(find('{"a":1,"b":"1.0"}', '{"a":1,"b":"1.0"}')).toEqual([])
    expect(find('글', '글')).toEqual([])
})

describe('hub 가 모든 앱에 붙이는 머리글', () => {
    const findUnintended = (rust: [string, string][]) => {
        const origin = createResponse({
            headers: [
                ['content-type', 'application/json'],
                ['x-frame-options', 'SAMEORIGIN'],
            ],
        })
        const answer = createResponse({ headers: [['content-type', 'application/json'], ...rust] })
        return compareResponses(origin, answer).flatMap((difference) => (isHubHeader(difference) ? [] : [difference.field]))
    }

    test('정해진 값이면 차이가 아니다', () => {
        expect(
            findUnintended([
                ['x-frame-options', 'DENY'],
                ['x-content-type-options', 'nosniff'],
                ['strict-transport-security', 'max-age=31536000; includeSubDomains'],
            ]),
        ).toEqual([])
    })

    test('다른 값이거나 빠졌으면 차이다', () => {
        expect(findUnintended([['strict-transport-security', 'max-age=1']])).toEqual(['header strict-transport-security', 'header x-frame-options'])
    })
})

test('미리 적은 차이는 양쪽의 값이 모두 맞을 때만 차이가 아니다', () => {
    const known = [{ field: 'header cache-control', origin: 'private, no-store', rust: 'no-cache' }]
    const find = (rust: string, origin = 'private, no-store') => {
        const [left, right] = [origin, rust].map((value) => createResponse({ headers: [['cache-control', value]] }))
        return left && right ? compareResponses(left, right).filter((difference) => !isKnown(known, difference)).length : undefined
    }
    expect(find('no-cache')).toBe(0)
    expect(find('public')).toBe(1)
    expect(find('no-cache', 'no-store')).toBe(1)
})
