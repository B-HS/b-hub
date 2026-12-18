import { describe, expect, test } from 'bun:test'
import { Hono } from 'hono'
import { getClientIp } from '../../lib/client-ip'

const requestClientIp = async (headers: Record<string, string>) => {
    const app = new Hono()
    app.get('/', (c) => c.text(getClientIp(c)))
    const res = await app.request('/', { headers })
    return res.text()
}

describe('getClientIp', () => {
    test('x-forwarded-for 의 첫 주소를 쓴다', async () => {
        expect(await requestClientIp({ 'x-forwarded-for': ' 203.0.113.7 , 10.0.0.1', 'x-real-ip': '198.51.100.2' })).toBe('203.0.113.7')
    })

    test('x-forwarded-for 가 없으면 x-real-ip 를 쓴다', async () => {
        expect(await requestClientIp({ 'x-real-ip': '198.51.100.2' })).toBe('198.51.100.2')
    })

    test('둘 다 없으면 unknown 이다', async () => {
        expect(await requestClientIp({})).toBe('unknown')
    })
})
