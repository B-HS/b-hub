import { describe, expect, test } from 'bun:test'
import { resolve } from 'node:path'
import { createIdentifierLabels } from '../../identifiers'
import { normalizeText } from '../../normalize'
import { createIdentifierPattern } from '../requests'
import { rbmsApp } from './app'
import { RBMS_AI_RECORD_SUITES, RBMS_AI_SECRET_VALUES, UNCLEARED } from './cases/ai-record'

const WEEK = Date.UTC(2026, 11, 14)
const WEEK_MS = 7 * 86_400_000
const OWNER = 'rbms-user-owner'

const readSeed = async (name: string) => Bun.file(resolve(import.meta.dir, name)).text()

const readValue = (value: string) => {
    if (value === 'NULL') return null
    return value.startsWith("'") ? value.slice(1, -1).replaceAll("''", "'") : value
}

/** Reads the rows of a table, one of which is in each line. */
const readRows = (sql: string, table: string) => {
    const lines = sql.split('\n')
    const start = lines.findIndex((line) => line.startsWith(`INSERT INTO ${table} (`))
    const names = lines[start]?.match(/\((.+)\) VALUES$/)?.[1]?.split(', ') ?? []
    const rows = lines.slice(start + 1, lines.findIndex((line, index) => index > start && line.endsWith(';')) + 1)
    return rows.map((row) => {
        const cells = row.match(/SHA2\([^)]*\)|'(?:[^']|'')*'|[^\s,();]+/g) ?? []
        return Object.fromEntries(names.map((name, index) => [name, readValue(cells[index] ?? '')]))
    })
}

describe('기록으로 만드는 AI 기능의 자료', () => {
    test('점수의 값이 골고루 섞여 있다', async () => {
        const scores = readRows(await readSeed('ai-record-seed.sql'), 'score')
        const count = (column: string) => new Set(scores.map((row) => row[column])).size
        expect(['auto_offset', 'scratch_auto', 'autoplay', 'clear', 'gauge', 'random', 'extra'].map(count)).toEqual([2, 2, 2, 8, 9, 5, 8])
    })

    test('이번 주와 지난주 모두 타이밍을 잴 수 있는 점수가 있다', async () => {
        const scores = readRows(await readSeed('ai-record-seed.sql'), 'score')
        const timed = scores.filter(({ user_id, autoplay, auto_offset, extra }) => {
            const { mean_offset_us: offset, rule_version: version } = JSON.parse(extra ?? '{}')
            return user_id === OWNER && autoplay === '0' && auto_offset === '0' && typeof offset === 'number' && version >= 4
        })
        for (const start of [WEEK, WEEK - WEEK_MS]) {
            const inWeek = timed.filter(({ played_at }) => Number(played_at) >= start && Number(played_at) < start + WEEK_MS)
            expect(inWeek.length).toBeGreaterThan(1)
        }
    })

    test('두 주에 노트별 판이 다섯 곡보다 많다', async () => {
        const runs = readRows(await readSeed('ai-record-seed.sql'), 'play_trace').filter(({ user_id }) => user_id === OWNER)
        for (const start of [WEEK, WEEK - WEEK_MS]) {
            const inWeek = runs.filter(({ played_at }) => Number(played_at) >= start && Number(played_at) < start + WEEK_MS)
            expect(new Set(inWeek.map(({ chart_md5 }) => chart_md5)).size).toBeGreaterThan(5)
        }
    })

    test('AI 의 답이 고르는 곡은 깬 적이 없다', async () => {
        const scores = readRows(await readSeed('ai-record-seed.sql'), 'score')
        const chosen = scores.filter(({ user_id, chart_sha256 }) => user_id === OWNER && UNCLEARED.some((md5) => chart_sha256?.includes(md5)))
        expect(chosen.length).toBeGreaterThan(0)
        expect(new Set(chosen.map(({ clear }) => clear))).toEqual(new Set(['1']))
    })

    test('원본과 hub 의 자료가 같다', async () => {
        const [origin, hub] = await Promise.all([readSeed('ai-record-seed.sql'), readSeed('ai-record-hub-seed.sql')])
        const [, ...statements] = hub.split('\n')
        const renamed = statements
            .join('\n')
            .replaceAll('account_id', 'user_id')
            .replaceAll(/\b(INTO|FROM|JOIN) rbms_/g, '$1 ')
        expect(renamed).toBe(origin.split('\n').slice(1).join('\n'))
    })
})

describe('저장된 키', () => {
    const FRAGMENT = 'Ab3'.repeat(11).slice(0, 32)
    const write = (secret: string, id: string) => `{"ciphertext":"${secret}","iv":"${secret}","id":"${id}"}`
    const label = (text: string) =>
        createIdentifierLabels(createIdentifierPattern('[A-Za-z0-9]{32}', 'aig_[0-9a-f]{30}'), new Set()).labelText(
            normalizeText(text, [RBMS_AI_SECRET_VALUES]),
        )

    test('암호문의 조각이 id 처럼 보여도 번호가 밀리지 않는다', () => {
        const [first = '', second = ''] = ['a', 'b'].map((digit) => `aig_${digit.repeat(30)}`)
        expect(label(write(`x/${FRAGMENT}+`, first))).toBe(label(write('AAAA', second)))
    })

    test('이 묶음을 돌리는 앱은 암호문을 먼저 지운다', () => {
        const names = new Set(RBMS_AI_RECORD_SUITES.map(({ name }) => name))
        const isUsed = rbmsApp.suites.some(({ name }) => names.has(name))
        expect(!isUsed || rbmsApp.normalize?.includes(RBMS_AI_SECRET_VALUES)).toBe(true)
    })
})
