import { describe, expect, test } from 'bun:test'
import { readValue } from './apps/create-app'
import { RBMS_IDENTIFIERS } from './apps/rbms/identifiers'
import { BETTER_AUTH_VALUES, UUID_PATTERN, createIdentifierPattern } from './apps/requests'
import { createIdentifierLabels, findSharedIdentifiers } from './identifiers'
import { normalizeText } from './normalize'

const PATTERN = createIdentifierPattern(UUID_PATTERN)
const createId = (digit: string) => `${digit.repeat(8)}-0000-4000-8000-${digit.repeat(12)}`
const [A, B, C] = [createId('a'), createId('b'), createId('c')]
const [X, Y, Z] = [createId('9'), createId('8'), createId('7')]

describe('id 에 번호를 매겨 견주기', () => {
    test('나온 순서가 같으면 같은 글이 된다', () => {
        const [left, right] = [createIdentifierLabels(PATTERN, new Set()), createIdentifierLabels(PATTERN, new Set())]
        expect(left.labelText(`${A} ${B} ${A}`)).toBe('<id 1> <id 2> <id 1>')
        expect(right.labelText(`${X} ${Y} ${X}`)).toBe('<id 1> <id 2> <id 1>')
    })

    test('둘을 바꿔 쓰면 다른 글이 된다', () => {
        const [left, right] = [createIdentifierLabels(PATTERN, new Set()), createIdentifierLabels(PATTERN, new Set())]
        left.labelText(`${A} ${B}`)
        right.labelText(`${X} ${Y}`)
        expect(left.labelText(A)).not.toBe(right.labelText(Y))
    })

    test('시드에 있는 id 와 보낸 id 는 그대로 둔다', () => {
        const labels = createIdentifierLabels(PATTERN, findSharedIdentifiers([`{"id":"${A}"}`, B], [A, X], PATTERN))
        labels.keep([C])
        expect(labels.labelText(`${A} ${B} ${C}`)).toBe(`${A} <id 1> ${C}`)
    })

    test('이미 번호를 준 id 는 다시 보내도 번호가 남는다', () => {
        const labels = createIdentifierLabels(PATTERN, new Set())
        labels.labelText(A)
        labels.keep([A])
        expect(labels.labelText(A)).toBe('<id 1>')
    })

    test('더 긴 값의 일부는 id 로 보지 않는다', () => {
        expect(createIdentifierLabels(PATTERN, new Set()).labelText(`x${A}`)).toBe(`x${A}`)
    })

    test('행은 DB 가 준 순서와 관계없이 같은 번호를 받는다', () => {
        const label = (rows: string[], children: string[]) =>
            createIdentifierLabels(PATTERN, new Set()).labelRows(
                new Map([
                    ['child', children],
                    ['parent', rows],
                ]),
            )
        const left = label([`첫째 ${A}`, `둘째 ${B}`], [`${C} of ${B}`])
        const right = label([`둘째 ${X}`, `첫째 ${Y}`], [`${Z} of ${X}`])
        expect(new Map([...left].map(([table, rows]) => [table, rows.toSorted()]))).toEqual(
            new Map([...right].map(([table, rows]) => [table, rows.toSorted()])),
        )
        expect(left.get('parent')?.toSorted()).toEqual(['둘째 <id 2>', '첫째 <id 3>'])
    })
})

describe('rbms 의 id', () => {
    const label = (text: string) => createIdentifierLabels(RBMS_IDENTIFIERS, new Set()).labelText(text)

    test('게임도 계산하는 해시는 그대로 견준다', () => {
        const [md5, sha256] = ['0a'.repeat(16), '0b'.repeat(32)]
        const row = JSON.stringify({ course_hash: sha256, data_sha256: sha256, newDanHashes: [sha256], md5, input_hash: sha256 })
        expect(label(row)).toBe(row)
        expect(label(`"${md5}"`)).toBe(`"${md5}"`)
    })

    test('서버가 만든 값에는 번호를 매긴다', () => {
        expect(label(`{"token_hash":"${'0b'.repeat(32)}"}`)).toBe('{"token_hash":"<id 1>"}')
        expect(label(`{"account_id":"${'0a'.repeat(16)}"}`)).toBe('{"account_id":"<id 1>"}')
        expect(label(`"cs_${'0a'.repeat(15)}" "${'aB3'.repeat(10)}xy"`)).toBe('"<id 1>" "<id 2>"')
    })
})

describe('실행할 때마다 달라지는 값', () => {
    test('쿠키 서명의 조각이 id 처럼 보여도 뒤의 번호가 밀리지 않는다', () => {
        const pattern = createIdentifierPattern(UUID_PATTERN, '[A-Za-z0-9]{32}')
        const label = (signature: string, id: string) => {
            const text = `session_token=${'t'.repeat(32)}.${signature}; Path=/ ${id}`
            return createIdentifierLabels(pattern, new Set()).labelText(normalizeText(text, BETTER_AUTH_VALUES))
        }
        expect(label(`${'s'.repeat(32)}%2Fabcdefg%3D`, A)).toBe(label(`ab%2B${'s'.repeat(37)}%3D`, X))
    })

    test('글자로 읽힌 밀리초도 시각으로 본다', () => {
        const time = '2026-12-26T00:00:00.000Z'
        for (const value of [Date.parse(time), String(Date.parse(time))]) expect(readValue('last_used_at', value)).toBe(time)
        for (const [column, value] of [
            ['last_used_at', '123'],
            ['last_used_at', null],
            ['score', 1_798_259_529_193],
        ] as const)
            expect(readValue(column, value)).toBe(value)
    })
})
