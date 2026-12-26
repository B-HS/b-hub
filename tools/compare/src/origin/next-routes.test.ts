import { describe, expect, test } from 'bun:test'
import { createRoutes, findRoute } from './next-routes'

const ROUTES = createRoutes([
    'api/[[...rest]]/route.ts',
    'api/files/[...key]/route.ts',
    'api/trips/[tripId]/route.ts',
    'api/trips/favorites/route.ts',
    '(site)/api/health/route.ts',
])
const find = (pathname: string) => {
    const found = findRoute(ROUTES, pathname)
    return found && [found.route.file, found.parameters]
}

describe('Next.js 의 주소 찾기', () => {
    test('고정된 이름이 매개변수보다 먼저다', () => {
        expect(find('/api/trips/favorites')).toEqual(['api/trips/favorites/route.ts', {}])
        expect(find('/api/trips/1')).toEqual(['api/trips/[tripId]/route.ts', { tripId: '1' }])
    })

    test('묶음 폴더는 주소에 없다', () => {
        expect(find('/api/health')).toEqual(['(site)/api/health/route.ts', {}])
    })

    test('나머지 조각을 배열로 받는다', () => {
        expect(find('/api/files/a/b')).toEqual(['api/files/[...key]/route.ts', { key: ['a', 'b'] }])
        expect(find('/api/unknown/path')).toEqual(['api/[[...rest]]/route.ts', { rest: ['unknown', 'path'] }])
        expect(find('/api')).toEqual(['api/[[...rest]]/route.ts', {}])
        expect(find('/other')).toBeUndefined()
    })

    test('매개변수의 퍼센트 문자를 푼다', () => {
        expect(find('/api/trips/a%20b%2Fc')).toEqual(['api/trips/[tripId]/route.ts', { tripId: 'a b/c' }])
        expect(find('/api/files/a%2Fb/%ED%95%9C')).toEqual(['api/files/[...key]/route.ts', { key: ['a/b', '한'] }])
        expect(() => find('/api/trips/%zz')).toThrow(URIError)
    })
})
