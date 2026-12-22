import { describe, expect, test } from 'bun:test'
import { compareResponses, compareTables } from './diff'
import { normalizeText } from './normalize'
import type { CapturedResponse } from './types'

const createResponse = (overrides: Partial<CapturedResponse> = {}): CapturedResponse => ({
    status: 200,
    headers: [['content-type', 'application/json']],
    body: '{"a":1,"b":2}',
    isBinary: false,
    ...overrides,
})

describe('compareResponses', () => {
    test('같은 응답은 차이가 없다', () => {
        expect(compareResponses(createResponse(), createResponse())).toEqual([])
    })

    test('상태 코드, 헤더 누락, 키 순서 차이를 각각 찾는다', () => {
        const rust = createResponse({ status: 405, headers: [], body: '{"b":2,"a":1}' })
        expect(compareResponses(createResponse(), rust).map(({ field }) => field)).toEqual(['status', 'header content-type', 'body'])
    })

    test('여러 set-cookie 의 순서와 개수를 비교한다', () => {
        const origin = createResponse({
            headers: [
                ['set-cookie', 'a=1'],
                ['set-cookie', 'b=2'],
            ],
        })
        const rust = createResponse({ headers: [['set-cookie', 'a=1']] })
        expect(compareResponses(origin, rust)).toHaveLength(1)
    })

    test('바이너리 본문은 정규화하지 않는다', () => {
        const origin = createResponse({ isBinary: true, body: 'aa' })
        const rust = createResponse({ isBinary: true, body: 'bb' })
        expect(compareResponses(origin, rust, [{ pattern: /aa|bb/g, label: 'x' }])).toHaveLength(1)
    })
})

describe('normalizeText', () => {
    const now = Date.parse('2026-12-22T12:00:00.000Z')

    test('현재에 가까운 시각만 치환한다', () => {
        const text = '{"now":"2026-12-22T12:00:01.123Z","seed":"2026-01-01T00:00:00.000Z","ms":1797940801123}'
        expect(normalizeText(text, [], now)).toBe('{"now":"<now>","seed":"2026-01-01T00:00:00.000Z","ms":<now-ms>}')
    })

    test('시각 형식이 다르면 치환하지 않아 차이로 남는다', () => {
        expect(normalizeText('2026-12-22T12:00:01+00:00', [], now)).toBe('2026-12-22T12:00:01+00:00')
    })
})

describe('compareTables', () => {
    test('행이 다른 테이블만 보고한다', () => {
        const origin = new Map([
            ['posts', ['{"id":1}']],
            ['tags', ['{"id":1}']],
        ])
        const rust = new Map([
            ['posts', ['{"id":1}']],
            ['tags', []],
        ])
        expect(compareTables(origin, rust).map(({ field }) => field)).toEqual(['table tags'])
    })
})
